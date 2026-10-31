import { isActive, needsAttention, type Alert, type AlertLevel } from '../data/alerts'
import type { Asset } from '../data/assets'
import { assetMatches, trackMatches, words, zoneMatches } from '../data/search'
import { isActive as isTaskActive, type Task } from '../data/tasks'
import type { Track } from '../data/tracks'
import type { Zone } from '../data/zones'
import type { MenuTarget } from '../lib/menus'
import type { RailTab } from './IconRail'
import AlertPanel from './AlertPanel'
import AssetPanel from './AssetPanel'
import TaskPanel from './TaskPanel'
import TrackPanel from './TrackPanel'
import ZonePanel from './ZonePanel'
import './Sidebar.css'

interface Props {
  tab: RailTab
  onTab: (tab: RailTab) => void
  /** Fold the panel to the icon rail. */
  onFold: () => void
  /** The most severe level among alerts needing attention, which colours the Alerts tab's count. */
  alertLevel: AlertLevel | null
  assets: Asset[]
  tasks: Task[]
  tracks: Track[]
  /** For each track, the one it is probably the same as. */
  suggestions: Map<string, Track>
  zones: Zone[]
  alerts: Alert[]
  /** Simulation clock, for track ages. */
  time: number
  selectedId: string | null
  onSelect: (id: string) => void
  onAcknowledge: (alertId: string) => void
  onAcknowledgeAll: () => void
  drawing: boolean
  onNewZone: () => void
  onCancelDraw: () => void
  /** Stop an asset's live order. */
  onStop: (assetId: string) => void
  /** Right-click on a row. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
  /** What's typed in the open tab's search field. */
  query: string
  onQuery: (query: string) => void
}

/** The tabs whose lists are things in the world, and so can be searched. */
const SEARCHABLE: RailTab[] = ['assets', 'tracks', 'zones']

const Magnifier = () => (
  <svg className="sidebar__search-icon" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
    <circle cx="5" cy="5" r="3.9" fill="none" stroke="currentColor" strokeWidth="1.3" />
    <path d="M8 8l3 3" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
  </svg>
)

const TITLE: Record<RailTab, string> = { assets: 'Assets', tracks: 'Tracks', zones: 'Zones', alerts: 'Alerts', tasks: 'Tasks' }
const TABS = Object.keys(TITLE) as RailTab[]

/** The left panel: its lists as tabs across the top, as a Photoshop panel group, with the open tab's tools under them. */
export default function Sidebar({
  tab,
  onTab,
  onFold,
  alertLevel,
  assets,
  tasks,
  tracks,
  suggestions,
  zones,
  alerts,
  time,
  selectedId,
  onSelect,
  onAcknowledge,
  onAcknowledgeAll,
  drawing,
  onNewZone,
  onCancelDraw,
  onStop,
  onMenu,
  query,
  onQuery,
}: Props) {
  const terms = words(query)
  const shown = {
    assets: assets.filter((a) => assetMatches(a, terms, zones)),
    tracks: tracks.filter((t) => trackMatches(t, terms, zones)),
    zones: zones.filter((z) => zoneMatches(z, terms)),
  }
  const searchable = SEARCHABLE.includes(tab)
  const filtering = searchable && terms.length > 0
  const total = searchable ? { assets, tracks, zones }[tab as 'assets' | 'tracks' | 'zones'].length : 0
  const found = searchable ? shown[tab as 'assets' | 'tracks' | 'zones'].length : 0
  // Alerts and tasks count what's going on now; finished ones below are history, not a number to act on.
  const count: Record<RailTab, number> = {
    assets: assets.length,
    tracks: tracks.length,
    zones: zones.length,
    alerts: alerts.filter(isActive).length,
    tasks: tasks.filter(isTaskActive).length,
  }
  const unacknowledged = alerts.some(needsAttention)
  const hasTools = searchable || tab === 'alerts'

  return (
    <aside className="sidebar">
      <div className="sidebar__tabs" role="tablist">
        {TABS.map((key) => (
          <button
            key={key}
            className="sidebar__tab"
            role="tab"
            aria-selected={tab === key}
            onClick={() => onTab(key)}
          >
            {TITLE[key]}
            {/* Only an alert count takes a colour, its most severe level's, and only while one needs attention. */}
            <span className={`sidebar__tab-count${key === 'alerts' && unacknowledged && alertLevel ? ` sidebar__tab-count--${alertLevel}` : ''}`}>
              {count[key]}
            </span>
          </button>
        ))}
        <button className="sidebar__fold" aria-label="Fold panel" title="Fold panel" onClick={onFold}>
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <path d="M6.5 2 3.5 5l3 3" fill="none" stroke="currentColor" strokeWidth="1" />
          </svg>
        </button>
      </div>
      {hasTools && (
        <div className="sidebar__toolbar">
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
          {/* Filtered, the count says how much is hidden, so nothing goes missing without a trace. */}
          {filtering && <span className="sidebar__count">{`${found} of ${total}`}</span>}
          {/* A tool, as in a toolbar: pressed while a zone is being drawn, and pressing it again abandons it. */}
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
          {tab === 'alerts' && (
            <button className="btn btn--quiet sidebar__action" disabled={!unacknowledged} onClick={onAcknowledgeAll}>
              Ack all
            </button>
          )}
        </div>
      )}
      {filtering && found === 0 ? (
        <p className="sidebar__empty">Nothing matches “{query.trim()}”.</p>
      ) : (
        <>
          {tab === 'assets' && <AssetPanel assets={shown.assets} selectedId={selectedId} onSelect={onSelect} onMenu={onMenu} />}
          {tab === 'tracks' && <TrackPanel tracks={shown.tracks} suggestions={suggestions} time={time} selectedId={selectedId} onSelect={onSelect} onMenu={onMenu} />}
          {tab === 'zones' && (
            <ZonePanel
              zones={shown.zones}
              assets={assets}
              tracks={tracks}
              alerts={alerts}
              selectedId={selectedId}
              onSelect={onSelect}
              onMenu={onMenu}
            />
          )}
          {tab === 'alerts' && (
            <AlertPanel alerts={alerts} time={time} selectedId={selectedId} onSelect={onSelect} onAcknowledge={onAcknowledge} onMenu={onMenu} />
          )}
          {tab === 'tasks' && <TaskPanel tasks={tasks} assets={assets} selectedId={selectedId} onSelect={onSelect} onStop={onStop} onMenu={onMenu} />}
        </>
      )}
    </aside>
  )
}
