import { isActive, worstLevel, type Alert } from '../data/alerts'
import type { Asset } from '../data/assets'
import type { Track } from '../data/tracks'
import { contains, ZONE_KIND_LABEL, type Zone } from '../data/zones'
import type { MenuTarget } from '../lib/menus'
import ZoneGlyph from './ZoneGlyph'

interface Props {
  zones: Zone[]
  /** For what's inside each zone. */
  assets: Asset[]
  tracks: Track[]
  /** For which zones are alerting. */
  alerts: Alert[]
  selectedId: string | null
  onSelect: (id: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
  /** Whether a zone is being drawn on the map right now. */
  drawing: boolean
  onNewZone: () => void
  onCancelDraw: () => void
}

export default function ZonePanel(props: Props) {
  const { drawing, onNewZone, onCancelDraw } = props
  return (
    <>
      {props.zones.length ? <ZoneList {...props} /> : <p className="sidebar__empty">No zones yet.</p>}
      {/* Where a new zone starts, and where it's abandoned: the same place, like New Task / Cancel. */}
      <div className="sidebar__footer">
        {drawing ? (
          <button className="btn" onClick={onCancelDraw}>
            Cancel Drawing
          </button>
        ) : (
          <button className="btn btn--primary" onClick={onNewZone}>
            New Zone
          </button>
        )}
      </div>
    </>
  )
}

function ZoneList({ zones, assets, tracks, alerts, selectedId, onSelect, onMenu }: Props) {
  return (
    <div className="sidebar__list">
      {zones.map((z) => {
        const inside =
          assets.filter((a) => contains(z, a.lat, a.lon)).length + tracks.filter((t) => contains(z, t.lat, t.lon)).length
        const level = worstLevel(alerts.filter((a) => a.zoneId === z.id && isActive(a)))
        return (
          <button
            key={z.id}
            className={`row${z.id === selectedId ? ' row--selected' : ''}`}
            onClick={() => onSelect(z.id)}
            onContextMenu={(e) => onMenu(e, { type: 'zone', id: z.id })}
          >
            <ZoneGlyph kind={z.kind} level={level} />
            <span className="row__main">
              <span className="row__name">{z.name}</span>
              <span className="row__meta">{ZONE_KIND_LABEL[z.kind]}</span>
            </span>
            {/* How much is in it right now: the one number that changes. */}
            <span className="mono row__value" title={`${inside} inside`}>
              {inside}
            </span>
          </button>
        )
      })}
    </div>
  )
}
