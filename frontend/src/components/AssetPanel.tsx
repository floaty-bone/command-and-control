import { kindLabel, type Asset } from '../data/assets'
import { HEALTH_DOT, HEALTH_LABEL, HEALTH_RANK, healthOf } from '../data/health'
import type { MenuTarget } from '../lib/menus'
import { byText } from '../lib/byText'
import DataTable, { type Column } from './DataTable'
import { PowerBar } from './Telemetry'

interface Props {
  assets: Asset[]
  selectedId: string | null
  onSelect: (id: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
}

const columns: Column<Asset>[] = [
  { label: '', width: '6px', cell: (a) => <span className={`dot dot--${HEALTH_DOT[healthOf(a)]}`} /> },
  { label: 'Callsign', width: '74px', primary: true, cell: (a) => <span>{a.callsign}</span>, sort: (a, b) => byText(a.callsign, b.callsign) },
  { label: 'Kind', width: 'minmax(0, 1fr)', cell: (a) => <span>{kindLabel(a)}</span>, sort: (a, b) => byText(kindLabel(a), kindLabel(b)) },
  {
    label: 'Health',
    width: 'minmax(0, 1fr)',
    cell: (a) => <span>{HEALTH_LABEL[healthOf(a)]}</span>,
    sort: (a, b) => HEALTH_RANK[healthOf(a)] - HEALTH_RANK[healthOf(b)],
  },
  {
    // Charge or fuel, whichever it runs on: the mark's shape says which.
    label: 'Power',
    width: '62px',
    align: 'right',
    numeric: true,
    // Someone else's asset, such as a TAK user, has no battery we know of. The bar is read at a glance
    // down the column; the figure after it, right-aligned, is for when the exact number matters.
    cell: (a) =>
      a.source ? (
        '—'
      ) : (
        <>
          <PowerBar source={a.power} pct={a.battery} stale={healthOf(a) === 'offline'} />
          <span className="batt-pct">{Math.round(a.battery)}%</span>
        </>
      ),
    sort: (a, b) => a.battery - b.battery,
  },
  {
    label: 'Speed',
    width: '40px',
    align: 'right',
    numeric: true,
    // A speed we aren't being told is worse than none, so an offline asset shows a dash.
    cell: (a) => (healthOf(a) === 'offline' ? '—' : `${Math.round(a.speed)} kn`),
    sort: (a, b) => a.speed - b.speed,
  },
]

export default function AssetPanel({ assets, selectedId, onSelect, onMenu }: Props) {
  return (
    <DataTable
      id="assets"
      columns={columns}
      groups={[{ key: 'all', label: '', rows: assets }]}
      rowKey={(a) => a.id}
      isSelected={(a) => a.id === selectedId}
      rowClass={(a) => healthOf(a) === 'offline' && 'row--stale'}
      onSelect={(a) => onSelect(a.id)}
      onMenu={(e, a) => onMenu(e, { type: 'asset', id: a.id })}
    />
  )
}
