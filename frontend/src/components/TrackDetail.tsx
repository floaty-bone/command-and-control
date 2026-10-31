import type { Asset } from '../data/assets'
import { isAirborne, PLATFORM_LABEL } from '../data/contacts'
import { CLASSIFY_OPTIONS, DISPOSITION_LABEL, type Disposition } from '../data/disposition'
import FrameIcon from './FrameIcon'
import Stills from './Stills'
import { canEngage, canInvestigate } from '../data/tasks'
import { metresBetween } from '../data/geo'
import { ago, decidedText, distanceText, FLAG_LABEL, isHeld, mergeCandidates, MAX_QUALITY, TRACK_FLAGS, type Track, type TrackFlag } from '../data/tracks'
import { DISPOSITION_VAR } from '../lib/tokens'
import './DetailPanel.css'

interface Props {
  track: Track
  /** For the callsigns of the assets holding it. */
  assets: Asset[]
  /** Simulation clock, for first/last-seen ages. */
  time: number
  /** How far back its trail on the map reaches, "Unavailable" with no gateway; null until known. */
  trail: string | null
  onClassify: (disposition: Disposition) => void
  onFlag: (flag: TrackFlag, on: boolean) => void
  /** Every track on screen, for the ones near enough to merge with. */
  tracks: Track[]
  /** Say this other track is the same thing as this one. */
  onMerge: (otherId: string) => void
  /** Take a merged track back out of this one. */
  onSplit: (memberId: string) => void
  /** The track this one is probably the same as, if any, and taking that suggestion. */
  suggested: Track | null
  onAcceptSuggestion: () => void
  /** Send this asset to investigate or engage the track. */
  onOrder: (type: 'investigate' | 'engage', assetId: string) => void
}

/** The right panel for a selected track: what the fleet knows about it, and nothing it doesn't. */
export default function TrackDetail({ track: t, assets, time, trail, onClassify, onFlag, tracks, onMerge, onSplit, suggested, onAcceptSuggestion, onOrder }: Props) {
  // The suggestion has its own button above; it isn't offered twice.
  const nearby = mergeCandidates(t, tracks).filter((c) => c.track.id !== suggested?.id)
  // The assets that could go and look, nearest first.
  const nearest = (can: typeof canInvestigate) =>
    assets
      .filter((a) => can(a, t))
      .map((a) => ({ a, m: metresBetween(a.lat, a.lon, t.lat, t.lon) }))
      .sort((x, y) => x.m - y.m)
  const sections = [
    { type: 'investigate' as const, label: 'Investigate', capable: nearest(canInvestigate) },
    // Nothing is offered against a track believed to be ours.
    { type: 'engage' as const, label: 'Engage', capable: nearest(canEngage) },
  ].filter((s) => s.capable.length)
  const holders = t.trackedBy.map((id) => assets.find((a) => a.id === id)?.callsign ?? id)
  const rows: [string, string][] = [
    ['Disposition', DISPOSITION_LABEL[t.disposition]],
    // Who decided it and when, Lattice-override style. Sensing never classifies, so it was an
    // operator, or it hasn't happened.
    ['Classified', t.decisions.disposition ? decidedText(t.decisions.disposition, time) : 'Not yet'],
    // A flag that's on says who raised it; one that's off has nothing to account for.
    ...TRACK_FLAGS.flatMap((f): [string, string][] => {
      const d = t.decisions[f]
      return t[f] && d ? [[FLAG_LABEL[f], decidedText(d, time)]] : []
    }),
    ['Platform', PLATFORM_LABEL[t.platform]],
    ['Position', `${t.lat.toFixed(5)}°, ${t.lon.toFixed(5)}°`],
  ]
  // A ground contact's altitude is just the terrain under it, which the map already shows.
  if (isAirborne(t.platform)) rows.push(['Altitude', `${Math.round(t.alt)} m`])
  rows.push(
    ['Heading', `${Math.round(t.heading)}°`],
    ['Speed', `${Math.round(t.speed)} kn`],
    ['First seen', ago(time, t.firstSeen)],
    ['Last seen', ago(time, t.lastSeen)],
    ['Sensor hits', String(t.hits)],
    ['Quality', `${t.quality} / ${MAX_QUALITY}`],
    t.source ? ['Source', t.source] : ['Tracked by', isHeld(t) ? holders.join(', ') : 'Lost'],
  )
  if (trail) rows.push(['Trail', trail])
  return (
    <aside className="inspector">
      <div className="inspector__head">
        <span className="dot" style={{ background: DISPOSITION_VAR[t.disposition] }} />
        <div className="inspector__title">
          <h2 className="inspector__name">{t.name}</h2>
          <p className="inspector__sub">
            {PLATFORM_LABEL[t.platform]} · {DISPOSITION_LABEL[t.disposition]}
          </p>
        </div>
      </div>
      {!!t.media?.length && <Stills stills={t.media} time={time} />}
      <dl className="inspector__rows">
        {rows.map(([k, v]) => (
          <div key={k} className="inspector__row">
            <dt>{k}</dt>
            <dd className="mono">{v}</dd>
          </div>
        ))}
      </dl>
      <div className="inspector__actions inspector__actions--stacked">
        {suggested && (
          <div className="suggestion">
            <span className="suggestion__text">
              Probably the same as <strong>{suggested.name}</strong>
              <span className="mono suggestion__meta">
                {distanceText(metresBetween(t.lat, t.lon, suggested.lat, suggested.lon))} apart
              </span>
            </span>
            <button className="btn btn--primary" onClick={onAcceptSuggestion}>
              Merge
            </button>
          </div>
        )}
        <span className="section-label">Classify</span>
        <div className="segmented segmented--fill" role="group" aria-label="Classify track">
          {CLASSIFY_OPTIONS.map((d) => (
            <button
              key={d}
              className="btn"
              aria-label={DISPOSITION_LABEL[d]}
              title={DISPOSITION_LABEL[d]}
              aria-pressed={t.disposition === d}
              onClick={() => onClassify(d)}
            >
              <FrameIcon disposition={d} />
            </button>
          ))}
        </div>
        <div className="flag-toggles" role="group" aria-label="Flag track">
          {TRACK_FLAGS.map((f) => (
            <button
              key={f}
              className={`btn flag-toggle flag-toggle--${f}`}
              aria-pressed={t[f]}
              onClick={() => onFlag(f, !t[f])}
            >
              {FLAG_LABEL[f]}
            </button>
          ))}
        </div>
        {!!t.members?.length && (
          <div className="inspector__order-section">
            <span className="section-label">Includes</span>
            <div className="order-menu">
              {t.members.map((m) => (
                <div key={m.id} className="order-menu__item member-row">
                  {m.name}
                  {m.merged && <span className="mono order-menu__meta">{decidedText(m.merged, time)}</span>}
                  <button className="btn btn--quiet member-row__split" onClick={() => onSplit(m.id)}>
                    Split
                  </button>
                </div>
              ))}
            </div>
          </div>
        )}
        {nearby.length > 0 && (
          <div className="inspector__order-section">
            <span className="section-label">Merge with</span>
            <div className="order-menu">
              {nearby.map(({ track: o, m }) => (
                <button key={o.id} className="order-menu__item" onClick={() => onMerge(o.id)}>
                  {o.name}
                  <span className="mono order-menu__meta">{distanceText(m)}</span>
                </button>
              ))}
            </div>
          </div>
        )}
        {sections.map((s) => (
          <div key={s.type} className="inspector__order-section">
            <span className="section-label">{s.label}</span>
            <div className="order-menu">
              {s.capable.map(({ a, m }) => (
                <button key={a.id} className="order-menu__item" onClick={() => onOrder(s.type, a.id)}>
                  {a.callsign}
                  <span className="mono order-menu__meta">{(m / 1000).toFixed(1)} km</span>
                </button>
              ))}
            </div>
          </div>
        ))}
      </div>
    </aside>
  )
}
