import type { Asset } from '../data/assets'
import { isAirborne, PLATFORM_LABEL } from '../data/contacts'
import { DISPOSITION_LABEL } from '../data/disposition'
import { ago, isHeld, type Track } from '../data/tracks'
import { DISPOSITION_VAR } from '../lib/tokens'
import './DetailPanel.css'

interface Props {
  track: Track
  /** For the callsigns of the assets holding it. */
  assets: Asset[]
  /** Simulation clock, for first/last-seen ages. */
  time: number
}

/** The right panel for a selected track: what the fleet knows about it, and nothing it doesn't. */
export default function TrackDetail({ track: t, assets, time }: Props) {
  const holders = t.trackedBy.map((id) => assets.find((a) => a.id === id)?.callsign ?? id)
  const rows: [string, string][] = [
    ['Disposition', DISPOSITION_LABEL[t.disposition]],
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
    ['Tracked by', isHeld(t) ? holders.join(', ') : 'Lost'],
  )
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
      <dl className="inspector__rows">
        {rows.map(([k, v]) => (
          <div key={k} className="inspector__row">
            <dt>{k}</dt>
            <dd className="mono">{v}</dd>
          </div>
        ))}
      </dl>
    </aside>
  )
}
