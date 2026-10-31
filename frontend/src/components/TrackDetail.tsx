import type { Asset } from '../data/assets'
import { isAirborne, PLATFORM_LABEL } from '../data/contacts'
import { CLASSIFY_OPTIONS, DISPOSITION_LABEL, type Disposition } from '../data/disposition'
import FrameIcon from './FrameIcon'
import Stills from './Stills'
import { canEngage, canInvestigate } from '../data/tasks'
import { metresBetween } from '../data/geo'
import { ago, decidedText, distanceText, FLAG_LABEL, isHeld, mergeCandidates, MAX_QUALITY, TRACK_FLAGS, type Track, type TrackFlag } from '../data/tracks'
import { DISPOSITION_VAR } from '../lib/tokens'
import { InspectorHead, Prop, RowButton, Section } from './Inspector'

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
  // The suggestion has its own strip above; it isn't offered twice.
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

  return (
    <aside className="inspector">
      <InspectorHead
        icon={<span className="dot" style={{ background: DISPOSITION_VAR[t.disposition] }} />}
        name={t.name}
        sub={`${PLATFORM_LABEL[t.platform]} · ${DISPOSITION_LABEL[t.disposition]}`}
      />
      {/* The one thing the app thinks the operator should look at, above everything else. */}
      {suggested && (
        <div className="inspector__strip inspector__strip--hint">
          <span className="inspector__strip-text">
            Probably <strong>{suggested.name}</strong> · {distanceText(metresBetween(t.lat, t.lon, suggested.lat, suggested.lon))} apart
          </span>
          <RowButton primary onClick={onAcceptSuggestion}>
            Merge
          </RowButton>
        </div>
      )}
      {!!t.media?.length && <Stills stills={t.media} time={time} />}

      <Section title="Classification">
        <Prop label="Disposition">
          <span className="segmented" role="group" aria-label="Classify track">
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
          </span>
        </Prop>
        {/* Who decided it and when, Lattice-override style. Sensing never classifies, so it was an
            operator, or it hasn't happened. */}
        <Prop label="Classified" tone={t.decisions.disposition ? undefined : 'quiet'}>
          {t.decisions.disposition ? decidedText(t.decisions.disposition, time) : 'Not yet'}
        </Prop>
        <Prop label="Flags">
          {TRACK_FLAGS.map((f) => (
            <button
              key={f}
              className={`btn prop-button flag-toggle flag-toggle--${f}`}
              aria-pressed={t[f]}
              title={FLAG_LABEL[f]}
              onClick={() => onFlag(f, !t[f])}
            >
              {FLAG_LABEL[f]}
            </button>
          ))}
        </Prop>
        {/* A flag that's on says who raised it; one that's off has nothing to account for. */}
        {TRACK_FLAGS.map((f) => {
          const d = t.decisions[f]
          return t[f] && d ? (
            <Prop key={f} label={FLAG_LABEL[f]}>
              {decidedText(d, time)}
            </Prop>
          ) : null
        })}
      </Section>

      <Section title="Kinematics">
        <Prop label="Platform">{PLATFORM_LABEL[t.platform]}</Prop>
        <Prop label="Position">{`${t.lat.toFixed(5)}°, ${t.lon.toFixed(5)}°`}</Prop>
        {/* A ground contact's altitude is just the terrain under it, which the map already shows. */}
        {isAirborne(t.platform) && <Prop label="Altitude">{Math.round(t.alt)} m</Prop>}
        <Prop label="Heading">{Math.round(t.heading)}°</Prop>
        <Prop label="Speed">{Math.round(t.speed)} kn</Prop>
      </Section>

      <Section title="Tracking">
        <Prop label="First seen">{ago(time, t.firstSeen)}</Prop>
        <Prop label="Last seen">{ago(time, t.lastSeen)}</Prop>
        <Prop label="Sensor hits">{t.hits}</Prop>
        <Prop label="Quality">
          {t.quality} / {MAX_QUALITY}
        </Prop>
        {t.source ? (
          <Prop label="Source">{t.source}</Prop>
        ) : (
          <Prop label="Tracked by" tone={isHeld(t) ? undefined : 'warn'}>
            {isHeld(t) ? holders.join(', ') : 'Lost'}
          </Prop>
        )}
        {trail && (
          <Prop label="Trail" tone={trail === 'Unavailable' ? 'quiet' : undefined}>
            {trail}
          </Prop>
        )}
      </Section>

      {!!t.members?.length && (
        <Section title="Includes">
          {t.members.map((m) => (
            <Prop key={m.id} label={m.name}>
              {m.merged && <span className="prop-text prop-meta">{decidedText(m.merged, time)}</span>}
              <RowButton onClick={() => onSplit(m.id)} title={`Split ${m.name} back out`}>
                Split
              </RowButton>
            </Prop>
          ))}
        </Section>
      )}

      {nearby.length > 0 && (
        <Section title="Merge with">
          {nearby.map(({ track: o, m }) => (
            <button key={o.id} className="prop-pick" title={`Merge ${o.name} into ${t.name}`} onClick={() => onMerge(o.id)}>
              {o.name}
              <span className="prop-meta">{distanceText(m)}</span>
            </button>
          ))}
        </Section>
      )}

      {sections.map((s) => (
        <Section key={s.type} title={s.label}>
          {s.capable.map(({ a, m }) => (
            <button key={a.id} className="prop-pick" title={`${s.label} with ${a.callsign}`} onClick={() => onOrder(s.type, a.id)}>
              {a.callsign}
              <span className="prop-meta">{(m / 1000).toFixed(1)} km</span>
            </button>
          ))}
        </Section>
      ))}
    </aside>
  )
}
