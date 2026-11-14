import { isActive, needsAttention, type Alert } from '../data/alerts'
import type { Asset } from '../data/assets'
import { assetMatches, taskMatches, trackMatches, words, zoneMatches } from '../data/search'
import { isActive as isTaskActive, type Task } from '../data/tasks'
import { teamOf, type Team } from '../data/teams'
import type { TeamOrder } from '../data/teamOrders'
import type { Track } from '../data/tracks'
import { frequencyText, type Signal } from '../data/signals'
import type { Point } from '../data/points'
import type { Zone } from '../data/zones'
import type { MenuTarget } from '../lib/menus'
import type { RailTab } from './IconRail'
import { clearPicked, usePicked } from '../lib/pickStore'
import { agentLabel, modesFor, shownMode, type AgentState } from '../lib/useAgent'
import AgentPanel from './AgentPanel'
import Select from './Select'
import AlertPanel from './AlertPanel'
import AssetPanel from './AssetPanel'
import TaskPanel from './TaskPanel'
import TrackPanel from './TrackPanel'
import ZonePanel from './ZonePanel'
import PresetPanel from './PresetPanel'
import type { RouteTable, SavedPreset } from '../data/route'
import type { HeldData } from '../data/onboard'
import './Sidebar.css'

interface Props {
  tab: RailTab
  assets: Asset[]
  tasks: Task[]
  tracks: Track[]
  /** Emitters heard: under the tracks, in the same list. */
  signals: Signal[]
  /** Marked points, under the signals; and those an order is investigating. */
  points: Point[]
  investigating: Set<string>
  /** For each track, the one it is probably the same as. */
  suggestions: Map<string, Track>
  zones: Zone[]
  teams: Team[]
  alerts: Alert[]
  /** Simulation clock, for track ages. */
  time: number
  selectedId: string | null
  onSelect: (id: string) => void
  /** Delete what Ctrl- and Shift-click picked together; the app asks once and says what goes. */
  onDeleteMany: (keys: string[]) => void
  onAcknowledge: (alertId: string) => void
  onAcknowledgeAll: () => void
  drawing: boolean
  onNewZone: () => void
  onCancelDraw: () => void
  onNewTeam: () => void
  /** Puts an asset in a team, or out of its team with null. */
  onSetTeam: (assetId: string, teamId: string | null) => void
  /** The team or zone being renamed in its row, and where its new name goes (null: kept as it was). */
  renaming: string | null
  onRenamed: (id: string, name: string | null) => void
  /** Stop an asset's live order. */
  onStop: (assetId: string) => void
  onCancelTask: (taskId: string) => void
  /** Orders given to teams, read from their shares. */
  teamOrders: TeamOrder[]
  /** Right-click on a row. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
  /** Stars or unstars an asset or track (IDENTITY_PLAN step 4). */
  onStar: (id: string, on: boolean) => void
  /** What each node holds, by node: the assets' Data column (MESH_DATA_PLAN.md step 1). */
  held: Map<string, HeldData>
  /** What's typed in the open tab's search field. */
  query: string
  onQuery: (query: string) => void
  agent: AgentState
  /** Changes when the agent's prompt should take the keyboard. */
  agentFocus: number
  /** A proposal pointed at in the agent's panel, and one to bring into view on the map. */
  onPointProposal: (proposalId: string | null) => void
  onFrameProposal: (proposalId: string) => void
  /** The rail's Settings: the planner's table and the saved route presets (ROUTE_PLANNING_PLAN step 5.1). */
  routeTable: RouteTable | null
  presets: SavedPreset[]
}

/** The tabs whose lists are things in the world, and so can be searched. */
const SEARCHABLE: RailTab[] = ['assets', 'tracks', 'zones', 'tasks']

const Magnifier = () => (
  <svg className="sidebar__search-icon" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
    <circle cx="5" cy="5" r="3.9" fill="none" stroke="currentColor" strokeWidth="1.3" />
    <path d="M8 8l3 3" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
  </svg>
)

const TITLE: Record<RailTab, string> = { assets: 'Assets', tracks: 'Tracks', zones: 'Zones', alerts: 'Alerts', tasks: 'Tasks', agent: 'Agent', settings: 'Settings' }

/** The left panel: a track list, driven by the icon rail rather than its own tabs. */
export default function Sidebar({
  tab,
  assets,
  tasks,
  tracks,
  signals,
  points,
  investigating,
  suggestions,
  zones,
  teams,
  alerts,
  time,
  selectedId,
  onSelect,
  onDeleteMany,
  onAcknowledge,
  onAcknowledgeAll,
  drawing,
  onNewZone,
  onCancelDraw,
  onNewTeam,
  onSetTeam,
  renaming,
  onRenamed,
  onStop,
  onCancelTask,
  teamOrders,
  onMenu,
  onStar,
  held,
  query,
  onQuery,
  agent,
  agentFocus,
  onPointProposal,
  onFrameProposal,
  routeTable,
  presets,
}: Props) {
  const terms = words(query)
  const shown = {
    assets: assets.filter((a) => assetMatches(a, terms, zones, teamOf(teams, a.id)?.name)),
    tracks: tracks.filter((t) => trackMatches(t, terms, zones)),
    zones: zones.filter((z) => zoneMatches(z, terms)),
    tasks: tasks.filter((t) => taskMatches(t, terms, assets)),
  }
  // A team is listed while any of its members is.
  const shownTeams = teams.filter((t) => t.memberIds.some((id) => shown.assets.some((a) => a.id === id)) || (!terms.length && !t.memberIds.length))
  const searchable = SEARCHABLE.includes(tab)
  const picked = usePicked()
  const filtering = searchable && terms.length > 0
  const total = searchable ? { assets, tracks, zones, tasks }[tab as keyof typeof shown].length : 0
  const found = searchable ? shown[tab as keyof typeof shown].length : 0
  // Alerts and tasks count what's going on now; finished ones below are history, not a number to act on.
  const count = {
    assets: assets.length,
    tracks: tracks.length,
    zones: zones.length,
    alerts: alerts.filter(isActive).length,
    tasks: tasks.filter(isTaskActive).length,
    agent: 0,
    settings: 0,
  }[tab]
  const unacknowledged = alerts.some(needsAttention)
  // Every name the agent might say, for the links in what it says.
  const names = new Map<string, string>([
    ...assets.map((a) => [a.callsign, a.id] as const),
    ...tracks.map((t) => [t.name, t.id] as const),
    ...zones.map((z) => [z.name, z.id] as const),
    ...teams.map((t) => [t.name, t.id] as const),
  ])
  const limitOptions = {
    assets: assets.filter((a) => !a.source).map((a) => ({ id: a.id, name: a.callsign })),
    teams: teams.map((t) => ({ id: t.id, name: t.name })),
    zones: zones.map((z) => ({ id: z.id, name: z.name })),
  }

  const agentsByNode = new Map(agent.agents.map((a) => [a.nodeId, a]))

  return (
    <aside className="sidebar">
      <div className="sidebar__head">
        <span className="section-label">{TITLE[tab]}</span>
        {tab === 'alerts' && unacknowledged ? (
          <button className="btn btn--quiet sidebar__action" onClick={onAcknowledgeAll}>
            Ack all
          </button>
        ) : (
          <span className="sidebar__tools">
            {/* Filtered, the count says how much is hidden, so nothing goes missing without a trace. The
                agent's panel says which model serves the node instead. */}
            {/* With more than one agent in reach, which one the panel talks to: its own node's first. */}
            {tab === 'agent' && agent.agents.length > 1 ? (
              <Select
                className="agent-pick"
                title="The agent you talk to"
                value={agent.target}
                options={agent.agents.map((a) => ({ value: a.nodeId, label: agentLabel(a) }))}
                onChange={agent.setTarget}
              />
            ) : tab === 'agent' ? (
              <span className="sidebar__count" title={agent.presence?.up ? agent.presence.qualification : undefined}>
                {agent.presence?.up ? agent.presence.model : 'None'}
              </span>
            ) : tab === 'settings' ? null : (
              <span className="sidebar__count">{filtering ? `${found} of ${total}` : count}</span>
            )}
            {/* What its model is qualified for bounds the modes: one that only looks has none, one that
                proposes only Ask each, which is said rather than offered. */}
            {tab === 'agent' && agent.presence?.up && modesFor(agent.presence).length < 2 && (
              <span className="sidebar__count" title={agent.presence.qualification}>
                {modesFor(agent.presence)[0]?.label ?? 'Looks only'}
              </span>
            )}
            {tab === 'agent' && agent.presence?.up && modesFor(agent.presence).length > 1 && (
              <Select
                className="agent-mode"
                title="What the agent may do without asking, in the jobs you start"
                value={String(shownMode(agent.presence, agent.mode))}
                options={modesFor(agent.presence)}
                onChange={(m) => agent.setMode(Number(m))}
              />
            )}
            {/* One control stops the agent: every job of yours, its orders kept or stopped as you then pick. */}
            {tab === 'agent' && agent.jobs.length > 0 && (
              <button
                className="sidebar__tool"
                aria-label="Stop all jobs"
                aria-pressed={agent.stopping === '*'}
                title="Stop all jobs"
                onClick={() => agent.askStop(agent.stopping === '*' ? null : '*')}
              >
                <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                  <rect x="2.5" y="2.5" width="7" height="7" rx="1" fill="currentColor" />
                </svg>
              </button>
            )}
            {tab === 'agent' && (
              <button className="sidebar__tool" aria-label="New conversation" title="New conversation" onClick={agent.fresh}>
                <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                  <path d="M6 1.5v9M1.5 6h9" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
                </svg>
              </button>
            )}
            {/* A tool, as in a toolbar: pressed while a zone is being drawn, and pressing it again abandons it. */}
            {tab === 'assets' && (
              <button className="sidebar__tool" aria-label="New team" title="New team" onClick={onNewTeam}>
                <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                  <path d="M6 1.5v9M1.5 6h9" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
                </svg>
              </button>
            )}
            {tab === 'zones' && (
              <button
                className="sidebar__tool"
                aria-label="New zone"
                aria-pressed={drawing}
                title={drawing ? 'Cancel drawing' : 'New zone'}
                onClick={drawing ? onCancelDraw : onNewZone}
              >
                <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                  <path d="M6 1.5v9M1.5 6h9" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
                </svg>
              </button>
            )}
          </span>
        )}
      </div>
      {searchable && (
        <div className="sidebar__search">
          <Magnifier />
          <input
            className="field sidebar__search-field"
            value={query}
            placeholder={`Search ${TITLE[tab].toLowerCase()}`}
            aria-label={`Search ${TITLE[tab].toLowerCase()}`}
            spellCheck={false}
            onChange={(e) => onQuery(e.target.value)}
            onKeyDown={(e) => e.key === 'Escape' && onQuery('')}
          />
          {query && (
            <button className="sidebar__search-clear" aria-label="Clear search" onClick={() => onQuery('')}>
              <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
                <path d="M1 1l6 6M7 1L1 7" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
              </svg>
            </button>
          )}
        </div>
      )}
      {picked.size > 1 && (
        <div className="sidebar__picked" role="status">
          <span>{picked.size} selected</span>
          <button className="sidebar__picked-tool sidebar__picked-tool--danger" title="Delete the selected (Delete)" aria-label="Delete the selected" onClick={() => onDeleteMany([...picked])}>
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
              <path d="M1.5 2.5h7M4 2.5V1.5h2v1M2.5 2.5l.4 6h4.2l.4-6" fill="none" stroke="currentColor" strokeWidth="1.1" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
          </button>
          <button className="sidebar__picked-tool" title="Clear the selection" aria-label="Clear the selection" onClick={clearPicked}>
            <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
              <path d="M1 1l6 6M7 1L1 7" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
            </svg>
          </button>
        </div>
      )}
      {filtering && found === 0 ? (
        <p className="sidebar__empty">Nothing matches “{query.trim()}”.</p>
      ) : (
        <>
          {tab === 'assets' && <AssetPanel assets={shown.assets} teams={shownTeams} selectedId={selectedId} onSelect={onSelect} onMenu={onMenu} onSetTeam={onSetTeam} renaming={renaming} onRenamed={onRenamed} agents={agentsByNode} onStar={onStar} held={held} />}
          {tab === 'tracks' && (
            <TrackPanel
              tracks={shown.tracks}
              // Searched by name or frequency, like a track by its name.
              signals={signals.filter((s) => !terms.length || terms.every((w) => `${s.name} ${frequencyText(s.freqMHz)}`.toLowerCase().includes(w)))}
              points={points.filter((p) => !terms.length || terms.every((w) => `${p.name} ${p.note} ${p.markedBy}`.toLowerCase().includes(w)))}
              investigating={investigating}
              suggestions={suggestions}
              time={time}
              selectedId={selectedId}
              onSelect={onSelect}
              onMenu={onMenu}
              onStar={onStar}
            />
          )}
          {tab === 'zones' && (
            <ZonePanel
              zones={shown.zones}
              assets={assets}
              tracks={tracks}
              alerts={alerts}
              selectedId={selectedId}
              onSelect={onSelect}
              onMenu={onMenu}
              renaming={renaming}
              onRenamed={onRenamed}
            />
          )}
          {tab === 'alerts' && (
            <AlertPanel alerts={alerts} time={time} selectedId={selectedId} onSelect={onSelect} onAcknowledge={onAcknowledge} onMenu={onMenu} />
          )}
          {tab === 'agent' && (
            <AgentPanel
              agent={agent}
              names={names}
              onSelect={onSelect}
              focusKey={agentFocus}
              onPoint={onPointProposal}
              onFrame={onFrameProposal}
              options={limitOptions}
            />
          )}
          {tab === 'settings' && <PresetPanel table={routeTable} saved={presets} selectedId={selectedId} onSelect={onSelect} />}
          {tab === 'tasks' && <TaskPanel tasks={shown.tasks} teamOrders={teamOrders} teams={teams} assets={assets} time={time} onCancelTask={onCancelTask} selectedId={selectedId} onSelect={onSelect} onStop={onStop} onMenu={onMenu} />}
        </>
      )}
    </aside>
  )
}
