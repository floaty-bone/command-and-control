import type { Asset } from '../data/assets'
import { frequencyText, isSignalStale, type Signal } from '../data/signals'
import { ago, type Track } from '../data/tracks'
import { ellipseText, plusMinus } from '../data/uncertainty'
import { DISPOSITION_VAR } from '../lib/tokens'
import { InspectorHead, Prop, RowButton, Section } from './Inspector'

interface Props {
  signal: Signal
  /** For the callsigns of the assets hearing it. */
  assets: Asset[]
  /** The track made from it, while it exists. */
  track: Track | null
  time: number
  onSelect: (id: string) => void
  /** Make a track at its fix. */
  onMakeTrack: () => void
  /** Points at one asset's bearing (null: none), for the map to draw that line once the signal is located. */
  onShowBearing: (assetId: string | null) => void
}

/** A fix whose ellipse is this much longer than wide comes from bearings crossing shallowly. */
const POOR = 5

/** The right panel for a selected signal: what it is heard on, how strongly, and each bearing taken on it. */
export default function SignalDetail({ signal: s, assets, track, time, onSelect, onMakeTrack, onShowBearing }: Props) {
  const callsign = (id: string) => assets.find((a) => a.id === id)?.callsign ?? id
  const strongest = [...s.lines].sort((a, b) => b.rssiDbm - a.rssiDbm)[0]
  return (
    <aside className="inspector">
      <InspectorHead
        icon={<span className="dot" style={{ background: DISPOSITION_VAR.unknown }} />}
        code
        name={s.name}
        sub={`Signal · ${frequencyText(s.freqMHz)}${isSignalStale(s, time) ? ' · Unheard' : ''}`}
      />
      <Section title="Signal">
        <Prop label="Frequency">{frequencyText(s.freqMHz)}</Prop>
        <Prop label="Strength">
          {`${Math.round(s.rssiDbm)} dBm`}
          {strongest && <span className="prop-meta">{callsign(strongest.assetId)}</span>}
        </Prop>
        {s.fixed && s.lat !== undefined && s.lon !== undefined && (
          <Prop label="Position" mono>{`${s.lat.toFixed(5)}°, ${s.lon.toFixed(5)}°`}</Prop>
        )}
        {s.fixed && s.uncertainty && (
          <Prop label="Error" tone={s.uncertainty.semiMajorM > POOR * s.uncertainty.semiMinorM ? 'warn' : undefined}>
            <span title={ellipseText(s.uncertainty)}>{plusMinus(s.uncertainty)}</span>
            {s.uncertainty.semiMajorM > POOR * s.uncertainty.semiMinorM && <span className="prop-meta">Poor geometry</span>}
          </Prop>
        )}
        {/* Located, it can become a track, once; after, the link to it. */}
        {track ? (
          <Prop label="Track">
            <button className="prop-link" onClick={() => onSelect(track.id)}>
              {track.name}
            </button>
          </Prop>
        ) : (
          s.fixed && (
            <Prop label="Track" tone="quiet">
              <span className="prop-text">None</span>
              <RowButton onClick={onMakeTrack} title="Make a track at its fix">
                Make track
              </RowButton>
            </Prop>
          )
        )}
        <Prop label="First heard">{ago(time, s.firstHeard)}</Prop>
        <Prop label="Last heard">{ago(time, s.lastHeard)}</Prop>
      </Section>
      {/* The newest bearing from each asset hearing it: who, which way, how sure, how long ago. Pointing at one
          draws its line on the map. */}
      {s.lines.length > 0 && (
        <Section title="Bearings">
          <div onMouseLeave={() => onShowBearing(null)}>
          {[...s.lines].reverse().filter((l, i, all) => all.findIndex((m) => m.assetId === l.assetId) === i).map((l) => (
            <div key={l.assetId} onMouseEnter={() => onShowBearing(l.assetId)}>
            <Prop label={ago(time, l.at)}>
              <button className="prop-link" onClick={() => onSelect(l.assetId)}>
                {callsign(l.assetId)}
              </button>
              <span className="prop-meta mono">{`${String(Math.round(l.bearingDeg) % 360).padStart(3, '0')}° ±${Math.round(l.sigmaDeg)}°`}</span>
            </Prop>
            </div>
          ))}
          </div>
        </Section>
      )}
    </aside>
  )
}
