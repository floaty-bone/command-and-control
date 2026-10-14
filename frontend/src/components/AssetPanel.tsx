import { KIND_LABEL, type Asset } from '../data/assets'
import { HEALTH_DOT, HEALTH_LABEL, healthOf } from '../data/health'
import type { MenuTarget } from '../lib/menus'
import './AssetPanel.css'

interface Props {
  assets: Asset[]
  selectedId: string | null
  onSelect: (id: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
}

export default function AssetPanel({ assets, selectedId, onSelect, onMenu }: Props) {
  return (
    <div className="sidebar__list">
      {assets.map((a) => {
        const health = healthOf(a)
        return (
        <button
          key={a.id}
          className={`row${a.id === selectedId ? ' row--selected' : ''}`}
          onClick={() => onSelect(a.id)}
          onContextMenu={(e) => onMenu(e, { type: 'asset', id: a.id })}
        >
          <span className={`dot dot--${HEALTH_DOT[health]}`} />
          <span className="row__main">
            <span className="row__name">{a.callsign}</span>
            <span className="row__meta">
              {KIND_LABEL[a.kind]} · {HEALTH_LABEL[health]}
            </span>
          </span>
          {/* A speed we aren't being told is worse than none, so an offline asset shows a dash. */}
          <span className="mono row__value">{health === 'offline' ? '—' : `${Math.round(a.speed)} kn`}</span>
        </button>
        )
      })}
    </div>
  )
}
