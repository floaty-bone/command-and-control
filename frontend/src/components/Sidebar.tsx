import { isActive, needsAttention, type Alert } from '../data/alerts'
import type { Asset } from '../data/assets'
import type { Task } from '../data/tasks'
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
}

const TITLE: Record<RailTab, string> = { assets: 'Assets', tracks: 'Tracks', zones: 'Zones', alerts: 'Alerts', tasks: 'Tasks' }

/** The left panel: a track list, driven by the icon rail rather than its own tabs. */
export default function Sidebar({
  tab,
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
}: Props) {
  // Alerts count what's going on now; cleared ones below are history, not a number to act on.
  const count = {
    assets: assets.length,
    tracks: tracks.length,
    zones: zones.length,
    alerts: alerts.filter(isActive).length,
    tasks: tasks.length,
  }[tab]
  const unacknowledged = alerts.some(needsAttention)

  return (
    <aside className="sidebar">
      <div className="sidebar__head">
        <span className="section-label">{TITLE[tab]}</span>
        {tab === 'alerts' && unacknowledged ? (
          <button className="btn btn--quiet sidebar__action" onClick={onAcknowledgeAll}>
            Ack all
          </button>
        ) : (
          <span className="mono sidebar__count">{count}</span>
        )}
      </div>
      {tab === 'assets' && <AssetPanel assets={assets} selectedId={selectedId} onSelect={onSelect} onMenu={onMenu} />}
      {tab === 'tracks' && <TrackPanel tracks={tracks} suggestions={suggestions} time={time} selectedId={selectedId} onSelect={onSelect} onMenu={onMenu} />}
      {tab === 'zones' && (
        <ZonePanel
          zones={zones}
          assets={assets}
          tracks={tracks}
          alerts={alerts}
          selectedId={selectedId}
          onSelect={onSelect}
          drawing={drawing}
          onNewZone={onNewZone}
          onCancelDraw={onCancelDraw}
          onMenu={onMenu}
        />
      )}
      {tab === 'alerts' && (
        <AlertPanel alerts={alerts} time={time} selectedId={selectedId} onSelect={onSelect} onAcknowledge={onAcknowledge} onMenu={onMenu} />
      )}
      {tab === 'tasks' && <TaskPanel tasks={tasks} assets={assets} selectedId={selectedId} onSelect={onSelect} onStop={onStop} onMenu={onMenu} />}
    </aside>
  )
}
