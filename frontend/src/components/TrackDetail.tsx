import Identity from './Identity'
import NatoIcon from './NatoIcon'
import { trackSidc } from '../data/symbology'
import { emergencyOf, friendlyReply, suggestionOf } from '../data/identity'
import type { Asset } from '../data/assets'
import { isAirborne, PLATFORM_LABEL } from '../data/contacts'
import { CLASSIFY_OPTIONS, DISPOSITION_LABEL, type Disposition } from '../data/disposition'
import FrameIcon from './FrameIcon'
import Stills from './Stills'
import type { Candidate } from '../gen/c2/v1alpha/api_pb'
import BidMeta, { BidHead } from './BidMeta'
import { bidTitle } from '../data/bids'
import { metresBetween } from '../data/geo'
import { ago, decidedText, distanceText, FLAG_LABEL, isHeld, mergeCandidates, MAX_QUALITY, TRACK_FLAGS, uncertaintyAt, type Track, type TrackFlag } from '../data/tracks'
import { ellipseText, plusMinus } from '../data/uncertainty'
import { frequencyText, type Signal } from '../data/signals'
import type { Viewshed } from '../gen/c2/v1alpha/api_pb'
import { DISPOSITION_COLOR, hex } from '../lib/tokens'
import { Flip, InspectorHead, NumberField, Prop, RowButton, Section, Tool, TrashIcon } from './Inspector'
import { useState } from 'react'
import './FlagMark.css'

interface Props {
  /** The map draws NATO symbols: the header shows the track's; otherwise its frame, as the map draws it. */
  natoSymbols?: boolean
  track: Track
  /** For the callsigns of the assets holding it. */
  assets: Asset[]
  /** Simulation clock, for first/last-seen ages. */
  time: number
  /** How far back its trail on the map reaches, "Unavailable" with no gateway; null until known. */
  trail: string | null
  /** `iff` when applied from what IFF suggests, so the record says so. */
  onClassify: (disposition: Disposition, reason?: 'iff') => void
  onFlag: (flag: TrackFlag, on: boolean) => void
  /** Say how far it reaches, in metres; 0 clears it. */
  onThreatRange: (metres: number) => void
  /** Say how high it reaches, metres above the sea or (`agl`) the ground; 0 clears it (unlimited). */
  onThreatCeiling: (metres: number, agl: boolean) => void
  /** Say whether it sees by line of sight, so terrain hides from it. */
  onLineOfSight: (on: boolean) => void
  /** Say how high its antenna is above its ground, metres; 0 clears it (10 m). */
  onThreatAntenna: (metres: number) => void
  /** Where the ground hides from it, from the node's terrain, and whose heading and height that is worked out for. */
  viewshed: Viewshed | null
  maskedFor: { callsign: string; altM: number } | null
  /** The signal it was made from, if an operator made it from one. */
  fromSignal: Signal | null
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
  /** The assets the node says could investigate it, and engage it, nearest first. */
  capable: { investigate: Candidate[]; engage: Candidate[] }
  /** Delete it, asked where the tool is; null for a sensor's track, which its sensor would only bring back. */
  onDelete: ((x: number, y: number) => void) | null
}

/** The right panel for a selected track: what the fleet knows about it, and nothing it doesn't. */
export default function TrackDetail({ natoSymbols, track: t, assets, time, trail, onClassify, onFlag, onThreatRange, onThreatCeiling, onLineOfSight, onThreatAntenna, viewshed, maskedFor, fromSignal, tracks, onMerge, onSplit, suggested, onAcceptSuggestion, onOrder, capable, onDelete }: Props) {
  // The suggestion has its own strip above; it isn't offered twice.
  const nearby = mergeCandidates(t, tracks).filter((c) => c.track.id !== suggested?.id)
  // The assets that could go and look, nearest first, as the node judges it: nothing is offered
  // against a track believed to be ours.
  const sections = [
    { type: 'investigate' as const, label: 'Investigate', capable: capable.investigate },
    { type: 'engage' as const, label: 'Engage', capable: capable.engage },
  ].filter((s) => s.capable.length)
  const iffSuggests = suggestionOf(t, time)
  const holders = t.trackedBy.map((id) => assets.find((a) => a.id === id)?.callsign ?? id)
  const uncertain = uncertaintyAt(t, time)
  // What a ceiling is measured from: the track's own once it has one, or what was flipped to before one is typed.
  const [ceilingRef, setCeilingRef] = useState<'agl' | 'msl'>('msl')
  const ceilingFrom = t.threatCeilingM ? (t.threatCeilingRef ?? 'msl') : ceilingRef

  return (
    <aside className="inspector">
      <InspectorHead
        icon={natoSymbols ? <NatoIcon sidc={trackSidc(t)} color={hex(DISPOSITION_COLOR[t.disposition])} /> : <FrameIcon disposition={t.disposition} />}
        code
        name={t.name}
        sub={`${PLATFORM_LABEL[t.platform]} · ${DISPOSITION_LABEL[t.disposition]}${t.flags?.exercise ? ' · Exercise' : ''}${t.flags?.simulated ? ' · Sim' : ''}`}
      >
        {onDelete && (
          <Tool
            label="Delete track (Del)"
            danger
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect()
              onDelete(r.right - 220, r.bottom + 4)
            }}
          >
            <TrashIcon />
          </Tool>
        )}
      </InspectorHead>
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
        {/* The map's own symbols as a tool strip: the one it is in its colour and framed, the others grey. */}
        <Prop label="Disposition">
          <span className="disp-strip" role="radiogroup" aria-label="Classify track">
            {CLASSIFY_OPTIONS.map((d) => (
              <button
                key={d}
                className="disp-strip__item"
                role="radio"
                aria-label={DISPOSITION_LABEL[d]}
                title={DISPOSITION_LABEL[d]}
                aria-checked={t.disposition === d}
                onClick={() => onClassify(d)}
              >
                <FrameIcon disposition={d} muted={t.disposition !== d} />
              </button>
            ))}
          </span>
        </Prop>
        {/* What the track's IFF reply points to, when that is not what it is called: one quiet line, applied in
            one click and recorded as the operator's decision (IDENTITY_PLAN step 3). */}
        {iffSuggests && (
          <Prop label="IFF suggests">
            {DISPOSITION_LABEL[iffSuggests]}
            <RowButton onClick={() => onClassify(iffSuggests, 'iff')}>Apply</RowButton>
          </Prop>
        )}
        {/* Who decided it and when, Lattice-override style. Sensing never classifies, so it was an
            operator, or it hasn't happened. */}
        <Prop label="Classified" tone={t.decisions.disposition ? undefined : 'quiet'}>
          {t.decisions.disposition ? decidedText(t.decisions.disposition, time) : 'Not yet'}
        </Prop>
        {/* An on/off property as a checkbox. One that's on shows the mark it puts in the tables, and
            says who raised it; one that's off has nothing to account for. */}
        {TRACK_FLAGS.map((f) => {
          const d = t.decisions[f]
          return (
            <Prop key={f} label={FLAG_LABEL[f]}>
              <label className="check">
                <input type="checkbox" aria-label={FLAG_LABEL[f]} checked={t[f]} onChange={(e) => onFlag(f, e.target.checked)} />
                {t[f] && (f === 'threat' ? <span className="flag-mark flag-mark--threat" /> : <span className="flag-mark flag-mark--hvt">★</span>)}
                {t[f] && d && <span className="prop-meta">{decidedText(d, time)}</span>}
              </label>
            </Prop>
          )
        })}
        {/* How far a threat reaches, typed in km: a ring round it on every screen. Empty clears it. */}
        {t.threat && (
          <Prop label="Range">
            <NumberField label="Threat range in km" value={t.threatRangeM || undefined} onSet={(m) => onThreatRange(m ?? 0)} scale={1000} digits={1} max={1000} />
            <span className="prop-meta">km</span>
          </Prop>
        )}
        {/* How high it reaches (empty is unlimited) and whether terrain hides from it: what route planning keeps
            clear of. Offered once it has a range. */}
        {t.threat && !!t.threatRangeM && (
          <>
            <Prop label="Ceiling">
              <NumberField label={`Threat ceiling in m ${ceilingFrom.toUpperCase()}`} value={t.threatCeilingM || undefined} onSet={(m) => onThreatCeiling(m ?? 0, ceilingFrom === 'agl')} max={30000} width="6ch" />
              <span className="prop-meta">m</span>
              <Flip
                label="Ceiling from"
                value={ceilingFrom}
                options={['agl', 'msl']}
                onChange={(ref) => (t.threatCeilingM ? onThreatCeiling(t.threatCeilingM, ref === 'agl') : setCeilingRef(ref))}
              />
              {!t.threatCeilingM && <span className="prop-meta">unlimited</span>}
            </Prop>
            <Prop label="Line of sight">
              <label className="check" title="It sees by line of sight (a radar, an emitter, an optical sensor): terrain hides from it">
                <input type="checkbox" aria-label="Line of sight" checked={!!t.lineOfSight} onChange={(e) => onLineOfSight(e.target.checked)} />
                {t.lineOfSight && t.decisions.lineOfSight && <span className="prop-meta">{decidedText(t.decisions.lineOfSight, time)}</span>}
              </label>
            </Prop>
            {/* Where terrain masking is worked out from, and what it hides (ROUTE_PLANNING_PLAN step 3.2): the
                deepest cover toward the asset it is worked out for, whose planned height the map outlines. */}
            {t.lineOfSight && (
              <>
                <Prop label="Antenna">
                  <NumberField label="Antenna height in m above its ground" value={t.threatAntennaM || undefined} onSet={(m) => onThreatAntenna(m ?? 0)} max={500} width="6ch" placeholder="10" />
                  <span className="prop-meta">m AGL</span>
                </Prop>
                {/* One line, the node's sentence in its hover: how low to fly, and where the crest is. */}
                {viewshed && (
                  <Prop label={viewshed.belowAglM ? 'Hidden below' : 'Masked'} tone={viewshed.belowAglM ? undefined : 'quiet'}>
                    <span className="prop-text" title={maskTitle(viewshed.masked, maskedFor)}>
                      {viewshed.belowAglM ? `${groupedM(viewshed.belowAglM)} m AGL` : viewshed.masked}
                    </span>
                    {!!viewshed.belowAglM && <span className="prop-meta">{`${crestText(viewshed.crestM)} ${compass(viewshed.bearingDeg)}`}</span>}
                  </Prop>
                )}
              </>
            )}
          </>
        )}
      </Section>

      <Section title="Kinematics">
        <Prop label="Platform">{PLATFORM_LABEL[t.platform]}</Prop>
        <Prop label="Position" mono>{`${t.lat.toFixed(5)}°, ${t.lon.toFixed(5)}°`}</Prop>
        {uncertain && (
          <Prop label="Error">
            <span title={ellipseText(uncertain)}>{plusMinus(uncertain)}</span>
          </Prop>
        )}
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
        {fromSignal && (
          <Prop label="From">
            <span className="prop-text">{`${fromSignal.name} · ${frequencyText(fromSignal.freqMHz)}`}</span>
          </Prop>
        )}
        {t.source ? (
          <Prop label="Source">{t.source}</Prop>
        ) : (
          <Prop label="Tracked by" mono={isHeld(t)} tone={isHeld(t) ? undefined : 'warn'}>
            {isHeld(t) ? holders.join(', ') : 'Lost'}
          </Prop>
        )}
        {trail && (
          <Prop label="Trail" tone={trail === 'Unavailable' ? 'quiet' : undefined}>
            {trail}
          </Prop>
        )}
      </Section>

      <Identity transponder={t.transponder} altIds={t.altIds} emergency={emergencyOf(t)} time={time} nameOf={(id) => assets.find((a) => a.id === id)?.callsign ?? id} />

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
          <BidHead list={s.capable} />
          {s.capable.map((c) => (
            <button key={c.assetId} className="prop-pick" title={`${s.label} with ${c.callsign}${bidTitle(c)}`} onClick={() => onOrder(s.type, c.assetId)}>
              {c.callsign}
              {/* For Engage, what it would fire: the cheap come first, and a one-way attack says so. */}
              <BidMeta c={c} lead={c.munition} />
            </button>
          ))}
        </Section>
      ))}
      {/* A friend's reply refuses Engage outright, whatever the track is called: say so where Engage would be. */}
      {!capable.engage.length && t.disposition !== 'friendly' && t.disposition !== 'assumedFriendly' && friendlyReply(t.transponder, time) && (
        <Section title="Engage">
          <Prop label="Refused" tone="warn">
            IFF: friend
          </Prop>
        </Section>
      )}
    </aside>
  )
}

/** The Masked line's hover: the node's sentence, and whose heading and height it is worked out for. */
function maskTitle(masked: string, m: { callsign: string; altM: number } | null): string {
  return m ? `${masked}, toward ${m.callsign}. The outline on the map is what it sees at ${m.callsign}’s planned ${Math.round(m.altM).toLocaleString('en-GB')} m MSL.` : masked
}

/** Hidden below, as the node rounds it: to 10 m, past 1,000 m to 50. */
const groupedM = (m: number) => (m < 1000 ? Math.floor(m / 10) * 10 : Math.floor(m / 50) * 50).toLocaleString('en-GB')
const crestText = (m: number) => (m < 10_000 ? `${(m / 1000).toFixed(1)} km` : `${Math.round(m / 1000)} km`)
const compass = (deg: number) => ['N', 'NE', 'E', 'SE', 'S', 'SW', 'W', 'NW'][Math.floor((((deg % 360) + 360) % 360 + 22.5) / 45) % 8]

/** A threat's range in km, set on Enter or leaving the field; Esc puts it back. Nonsense is ignored. */
