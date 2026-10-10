import { KIND_LABEL, STATUS_LABEL, type Asset } from '../data/assets'
import './AssetPanel.css'

interface Props {
  assets: Asset[]
  selectedId: string | null
  onSelect: (id: string) => void
}

export default function AssetPanel({ assets, selectedId, onSelect }: Props) {
  return (
    <aside className="sidebar">
      <div className="sidebar__head">
        <h2 className="section-label">Assets</h2>
        <span className="sidebar__count">{assets.length}</span>
      </div>
      <div className="sidebar__list">
        {assets.map((a) => (
          <button
            key={a.id}
            className={`row${a.id === selectedId ? ' row--selected' : ''}`}
            onClick={() => onSelect(a.id)}
          >
            <span className={`dot dot--${a.status}`} />
            <span className="row__main">
              <span className="row__name">{a.callsign}</span>
              <span className="row__meta">
                {KIND_LABEL[a.kind]} · {STATUS_LABEL[a.status]}
              </span>
            </span>
            <span className="mono row__value">{Math.round(a.speed)} kn</span>
          </button>
        ))}
      </div>
    </aside>
  )
}
