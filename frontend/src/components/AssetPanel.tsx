import { kindLabel, type Asset } from '../data/assets'
import { HEALTH_DOT, HEALTH_LABEL, HEALTH_RANK, healthOf } from '../data/health'
import { membersOf, teamHealth, teamHealthText, type Team } from '../data/teams'
import type { MenuTarget } from '../lib/menus'
import { byText } from '../lib/byText'
import DataTable, { type Column } from './DataTable'
import { PowerBar } from './Telemetry'

interface Props {
  assets: Asset[]
  /** Teams to list, each over its members among `assets`. */
  teams: Team[]
  selectedId: string | null
  onSelect: (id: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
}

/** A line in the list: a team, with its members under it, or an asset. */
type Row = { team: Team; members: Asset[] } | { asset: Asset }

const healthOfRow = (r: Row) => ('team' in r ? teamHealth(r.members) : healthOf(r.asset))
const nameOf = (r: Row) => ('team' in r ? r.team.name : r.asset.callsign)

const columns: Column<Row>[] = [
  { label: '', width: '6px', cell: (r) => <span className={`dot dot--${HEALTH_DOT[healthOfRow(r)]}`} /> },
  { label: 'Callsign', width: '84px', primary: true, cell: (r) => <span>{nameOf(r)}</span>, sort: (a, b) => byText(nameOf(a), nameOf(b)) },
  {
    label: 'Kind',
    width: 'minmax(0, 1fr)',
    cell: (r) => <span>{'team' in r ? `Team · ${r.members.length}` : kindLabel(r.asset)}</span>,
    sort: (a, b) => byText('team' in a ? 'Team' : kindLabel(a.asset), 'team' in b ? 'Team' : kindLabel(b.asset)),
  },
  {
    label: 'Health',
    width: 'minmax(0, 1fr)',
    // A team says what is wrong and with how many, so it reads without opening it.
    cell: (r) => <span>{'team' in r ? teamHealthText(r.members) : HEALTH_LABEL[healthOf(r.asset)]}</span>,
    sort: (a, b) => HEALTH_RANK[healthOfRow(a)] - HEALTH_RANK[healthOfRow(b)],
  },
  {
    // Charge or fuel, whichever it runs on: the mark's shape says which.
    label: 'Power',
    width: '62px',
    align: 'right',
    numeric: true,
    // Someone else's asset, such as a TAK user, has no battery we know of. The bar is read at a glance
    // down the column; the figure after it, right-aligned, is for when the exact number matters. A team's
    // power is each member's, under it.
    cell: (r) =>
      'team' in r || r.asset.source ? (
        '—'
      ) : (
        <>
          <PowerBar source={r.asset.power} pct={r.asset.battery} stale={healthOf(r.asset) === 'offline'} />
          <span className="batt-pct">{Math.round(r.asset.battery)}%</span>
        </>
      ),
    sort: (a, b) => ('asset' in a ? a.asset.battery : -1) - ('asset' in b ? b.asset.battery : -1),
  },
  {
    label: 'Speed',
    width: '40px',
    align: 'right',
    numeric: true,
    // A speed we aren't being told is worse than none, so an offline asset shows a dash.
    cell: (r) => ('team' in r || healthOf(r.asset) === 'offline' ? '—' : `${Math.round(r.asset.speed)} kn`),
    sort: (a, b) => ('asset' in a ? a.asset.speed : -1) - ('asset' in b ? b.asset.speed : -1),
  },
]

/** Teams first, each over its members, then the assets in no team. */
export default function AssetPanel({ assets, teams, selectedId, onSelect, onMenu }: Props) {
  const teamed = new Set(teams.flatMap((t) => t.memberIds))
  const rows: Row[] = [
    ...teams.map((team) => ({ team, members: membersOf(team, assets) })),
    ...assets.filter((a) => !teamed.has(a.id)).map((asset) => ({ asset })),
  ]
  const idOf = (r: Row) => ('team' in r ? r.team.id : r.asset.id)
  return (
    <DataTable
      id="assets"
      columns={columns}
      groups={[{ key: 'all', label: '', rows }]}
      rowKey={idOf}
      childrenOf={(r) => ('team' in r ? r.members.map((asset) => ({ asset })) : null)}
      isSelected={(r) => idOf(r) === selectedId}
      rowClass={(r) => healthOfRow(r) === 'offline' && 'row--stale'}
      onSelect={(r) => onSelect(idOf(r))}
      onMenu={(e, r) => onMenu(e, { type: 'team' in r ? 'team' : 'asset', id: idOf(r) })}
    />
  )
}
