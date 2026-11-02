import type { Asset } from '../data/assets'
import { frequencyText, isSignalStale, type Signal } from '../data/signals'
import { ago } from '../data/tracks'
import { ellipseText, plusMinus } from '../data/uncertainty'
import { DISPOSITION_VAR } from '../lib/tokens'
import { InspectorHead, Prop, Section } from './Inspector'

interface Props {
  signal: Signal
  /** For the callsigns of the assets hearing it. */
  assets: Asset[]
  time: number
  onSelect: (id: string) => void
}

/** The right panel for a selected signal: what it is heard on, how strongly, and each bearing taken on it. */
export default function SignalDetail({ signal: s, assets, time, onSelect }: Props) {
  const callsign = (id: string) => assets.find((a) => a.id === id)?.callsign ?? id
  const strongest = [...s.lines].sort((a, b) => b.rssiDbm - a.rssiDbm)[0]
  return (
    <aside className="inspector">
      <InspectorHead
        icon={<span className="dot" style={{ background: DISPOSITION_VAR.unknown }} />}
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
          <Prop label="Position">{`${s.lat.toFixed(5)}°, ${s.lon.toFixed(5)}°`}</Prop>
        )}
        {s.fixed && s.uncertainty && (
          <Prop label="Error">
            <span title={ellipseText(s.uncertainty)}>{plusMinus(s.uncertainty)}</span>
          </Prop>
        )}
        <Prop label="First heard">{ago(time, s.firstHeard)}</Prop>
        <Prop label="Last heard">{ago(time, s.lastHeard)}</Prop>
      </Section>
      {/* The newest bearing from each asset hearing it: who, which way, how sure, how long ago. */}
      {s.lines.length > 0 && (
        <Section title="Bearings">
          {[...s.lines].reverse().filter((l, i, all) => all.findIndex((m) => m.assetId === l.assetId) === i).map((l) => (
            <Prop key={`${l.assetId}-${l.at}`} label={ago(time, l.at)}>
              <button className="prop-link" onClick={() => onSelect(l.assetId)}>
                {callsign(l.assetId)}
              </button>
              <span className="prop-meta mono">{`${String(Math.round(l.bearingDeg) % 360).padStart(3, '0')}° ±${Math.round(l.sigmaDeg)}°`}</span>
            </Prop>
          ))}
        </Section>
      )}
    </aside>
  )
}
