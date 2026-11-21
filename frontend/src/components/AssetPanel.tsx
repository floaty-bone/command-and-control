import { useMemo } from 'react'
import { kindLabel, type Asset } from '../data/assets'
import { HEALTH_DOT, HEALTH_LABEL, HEALTH_RANK, healthOf } from '../data/health'
import { membersOf, TEAM_NAME_MAX, teamHealth, teamHealthText, teamOf, type Team } from '../data/teams'
import type { MenuTarget } from '../lib/menus'
import { byText } from '../lib/byText'
import type { AgentPresence } from '../gen/c2/v1alpha/api_pb'
import Star from './Star'
import { IconCheck } from './icons'
import { emergencyOf } from '../data/identity'
import DataTable, { type Column } from './DataTable'
import { PowerBar } from './Telemetry'
import { dataMark, type HeldData } from '../data/onboard'

interface Props {
  assets: Asset[]
  /** Teams to list, each over its members among `assets`. */
  teams: Team[]
  selectedId: string | null
  onSelect: (id: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
  /** Puts the asset in the team, out of any other; null takes it out of its team. */
  onSetTeam: (assetId: string, teamId: string | null) => void
  /** The team being renamed in its row, and where its new name goes (null: kept as it was). */
  renaming: string | null
  onRenamed: (id: string, name: string | null) => void
  /** The agents in reach, by node: an asset whose node has one is marked (NODE_AGENT_PLAN step 2). */
  agents: Map<string, AgentPresence>
  /** Stars or unstars one (IDENTITY_PLAN step 4). */
  onStar: (id: string, on: boolean) => void
  /** What each node holds, by node: an asset's Data column reads its own node's (MESH_DATA_PLAN.md step 1). */
  held: Map<string, HeldData>
}

/** A line in the list: a team, with its members under it, or an asset. */
type Row = { team: Team; members: Asset[] } | { asset: Asset }

const healthOfRow = (r: Row) => ('team' in r ? teamHealth(r.members) : healthOf(r.asset))
const nameOf = (r: Row) => ('team' in r ? r.team.name : r.asset.callsign)

/** A prompt, as on the rail: its node runs an agent. Lit while that agent has a job. */
function AgentMark({ agent }: { agent: AgentPresence }) {
  const busy = agent.doing !== '' && agent.doing !== 'Idle'
  return (
    <svg className={`agent-mark${busy ? ' agent-mark--busy' : ''}`} viewBox="0 0 15 15" aria-label="Has an agent">
      <title>{`Agent: ${agent.model} · ${agent.doing || 'Idle'}`}</title>
      <path d="M1.5 3.5 5.5 7.5 1.5 11.5" />
      <rect x="8" y="10" width="6" height="3" style={{ fill: 'currentColor', stroke: 'none' }} />
    </svg>
  )
}

const dataOf = (held: Map<string, HeldData>, r: Row) => ('asset' in r && r.asset.node ? dataMark(held.get(r.asset.node)) : null)
/** Short or failed first when sorted, then held. */
const DATA_RANK = (d: ReturnType<typeof dataOf>) => (!d ? 3 : d.text === '!' ? 0 : d.text === '✓' ? 2 : d.text === '—' ? 3 : 1)

const columnsFor = (agents: Map<string, AgentPresence>, onStar: (id: string, on: boolean) => void, held: Map<string, HeldData>): Column<Row>[] => [
  // An asset in an emergency is red whatever its components say (IDENTITY_PLAN step 4).
  { label: '', width: '6px', cell: (r) => <span className={`dot dot--${'asset' in r && emergencyOf(r.asset) ? HEALTH_DOT.fail : HEALTH_DOT[healthOfRow(r)]}`} /> },
  { label: '', width: '10px', cell: (r) => ('asset' in r ? <Star on={!!r.asset.flags?.starred} onToggle={(on) => onStar(r.asset.id, on)} /> : null) },
  {
    label: 'Callsign',
    width: '84px',
    primary: true,
    cell: (r) => {
      const agent = 'asset' in r && r.asset.node ? agents.get(r.asset.node) : undefined
      return (
        <span>
          {'asset' in r ? <span className="code">{nameOf(r)}</span> : nameOf(r)}
          {agent?.up && <AgentMark agent={agent} />}
        </span>
      )
    },
    sort: (a, b) => byText(nameOf(a), nameOf(b)),
  },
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
    cell: (r) =>
      'asset' in r && emergencyOf(r.asset) ? (
        <span className="table__warning">Emergency</span>
      ) : (
        <span>{'team' in r ? teamHealthText(r.members) : HEALTH_LABEL[healthOf(r.asset)]}</span>
      ),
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
  {
    // Its critical data over its area, as its own node holds it (MESH_DATA_PLAN.md step 1).
    label: 'Data',
    width: '34px',
    align: 'right',
    cell: (r) => {
      const d = dataOf(held, r)
      if (!d) return '—'
      return (
        <span className={d.warn ? 'table__warn' : 'table__quiet'} title={d.title}>
          {d.text === '✓' ? <IconCheck /> : d.text}
        </span>
      )
    },
    sort: (a, b) => DATA_RANK(dataOf(held, a)) - DATA_RANK(dataOf(held, b)),
  },
]

/**
 * Teams first, each over its members, then the assets in no team. An asset is dragged onto a team, or
 * onto any of its members, to put it in that team; onto the assets in no team, or the space under the
 * list, to take it out. A right-click under the list makes a team.
 */
export default function AssetPanel({ assets, teams, selectedId, onSelect, onMenu, onSetTeam, renaming, onRenamed, agents, onStar, held }: Props) {
  const columns = useMemo(() => columnsFor(agents, onStar, held), [agents, onStar, held])
  const teamed = new Set(teams.flatMap((t) => t.memberIds))
  const rows: Row[] = [
    ...teams.map((team) => ({ team, members: membersOf(team, assets) })),
    ...assets.filter((a) => !teamed.has(a.id)).map((asset) => ({ asset })),
  ]
  const idOf = (r: Row) => ('team' in r ? r.team.id : r.asset.id)
  // The team a row stands in: its own, a member's, or '' for an asset in none.
  const teamIdOf = (r: Row) => ('team' in r ? r.team.id : (teamOf(teams, r.asset.id)?.id ?? ''))
  return (
    <DataTable
      id="assets"
      columns={columns}
      groups={[{ key: 'all', label: '', rows }]}
      rowKey={idOf}
      childrenOf={(r) => ('team' in r ? r.members.map((asset) => ({ asset })) : null)}
      isSelected={(r) => idOf(r) === selectedId}
      rowClass={(r) => [healthOfRow(r) === 'offline' && 'row--stale', 'asset' in r && r.asset.flags?.exercise && 'row--exercise'].filter(Boolean).join(' ')}
      onSelect={(r) => onSelect(idOf(r))}
      onMenu={(e, r) => onMenu(e, { type: 'team' in r ? 'team' : 'asset', id: idOf(r) })}
      onMenuEmpty={(e) => onMenu(e, { type: 'assets', id: '' })}
      rename={{ key: renaming, nameOf, max: TEAM_NAME_MAX, done: (r, name) => onRenamed(idOf(r), name) }}
      drag={{
        canDrag: (r) => 'asset' in r,
        target: (d, over) => {
          const to = over ? teamIdOf(over) : ''
          return to === teamIdOf(d) ? null : to
        },
        drop: (d, to) => 'asset' in d && onSetTeam(d.asset.id, to || null),
      }}
    />
  )
}
