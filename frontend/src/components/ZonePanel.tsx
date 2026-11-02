import { isActive, worstLevel, type Alert } from '../data/alerts'
import type { Asset } from '../data/assets'
import type { Track } from '../data/tracks'
import { contains, ZONE_KIND_LABEL, ZONE_NAME_MAX, type Zone } from '../data/zones'
import type { MenuTarget } from '../lib/menus'
import { byText } from '../lib/byText'
import DataTable, { type Column } from './DataTable'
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
  /** The zone being renamed in its row, and where its new name goes (null: kept as it was). */
  renaming: string | null
  onRenamed: (id: string, name: string | null) => void
}

/** The zones. A new one is started from the + in the panel header (Sidebar). */
export default function ZonePanel({ zones, assets, tracks, alerts, selectedId, onSelect, onMenu, renaming, onRenamed }: Props) {
  if (!zones.length) {
    return <p className="sidebar__empty">No zones yet.</p>
  }
  const inside = (z: Zone) =>
    assets.filter((a) => contains(z, a.lat, a.lon)).length + tracks.filter((t) => contains(z, t.lat, t.lon)).length
  const columns: Column<Zone>[] = [
    {
      label: '',
      width: '12px',
      cell: (z) => <ZoneGlyph kind={z.kind} level={worstLevel(alerts.filter((a) => a.zoneId === z.id && isActive(a)))} />,
    },
    { label: 'Zone', width: 'minmax(0, 1.4fr)', primary: true, cell: (z) => <span>{z.name}</span>, sort: (a, b) => byText(a.name, b.name) },
    {
      label: 'Kind',
      width: 'minmax(0, 1fr)',
      cell: (z) => <span>{ZONE_KIND_LABEL[z.kind]}</span>,
      sort: (a, b) => byText(ZONE_KIND_LABEL[a.kind], ZONE_KIND_LABEL[b.kind]),
    },
    // How much is in it right now: the one number that changes.
    { label: 'Inside', width: '40px', align: 'right', numeric: true, cell: inside, sort: (a, b) => inside(a) - inside(b) },
  ]
  return (
    <DataTable
      id="zones"
      columns={columns}
      groups={[{ key: 'all', label: '', rows: zones }]}
      rowKey={(z) => z.id}
      isSelected={(z) => z.id === selectedId}
      onSelect={(z) => onSelect(z.id)}
      onMenu={(e, z) => onMenu(e, { type: 'zone', id: z.id })}
      rename={{ key: renaming, nameOf: (z) => z.name, max: ZONE_NAME_MAX, done: (z, name) => onRenamed(z.id, name) }}
    />
  )
}
