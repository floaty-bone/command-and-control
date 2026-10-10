import { KIND_LABEL, STATUS_LABEL, type Asset } from '../data/assets'
import './DetailPanel.css'

export default function DetailPanel({ asset }: { asset: Asset | null }) {
  if (!asset) {
    return (
      <aside className="inspector">
        <p className="inspector__empty">No Selection</p>
      </aside>
    )
  }
  const rows: [string, string][] = [
    ['Position', `${asset.lat.toFixed(4)}, ${asset.lon.toFixed(4)}`],
    ['GPS', `${asset.lat.toFixed(6)}°, ${asset.lon.toFixed(6)}°`],
    ['Altitude', `${Math.round(asset.alt)} m`],
    ['Heading', `${Math.round(asset.heading)}°`],
    ['Speed', `${Math.round(asset.speed)} kn`],
    ['Battery', `${asset.battery}%`],
    ['Task', asset.task],
  ]
  return (
    <aside className="inspector">
      <div className="inspector__head">
        <span className={`dot dot--${asset.status}`} />
        <div>
          <h2 className="inspector__name">{asset.callsign}</h2>
          <p className="inspector__sub">
            {KIND_LABEL[asset.kind]} · {STATUS_LABEL[asset.status]}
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
      <div className="inspector__actions">
        <button className="btn btn--primary">Send Command</button>
      </div>
    </aside>
  )
}
