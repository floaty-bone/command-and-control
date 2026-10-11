import type { Asset } from '../data/assets'
import type { Task } from '../data/tasks'
import type { Track } from '../data/tracks'
import type { RailTab } from './IconRail'
import AssetPanel from './AssetPanel'
import TaskPanel from './TaskPanel'
import TrackPanel from './TrackPanel'
import './Sidebar.css'

interface Props {
  tab: RailTab
  assets: Asset[]
  tasks: Task[]
  tracks: Track[]
  /** Simulation clock, for track ages. */
  time: number
  selectedId: string | null
  onSelect: (id: string) => void
}

const TITLE: Record<RailTab, string> = { assets: 'Assets', tracks: 'Tracks', tasks: 'Tasks' }

/** The left panel: a track list, driven by the icon rail rather than its own tabs. */
export default function Sidebar({ tab, assets, tasks, tracks, time, selectedId, onSelect }: Props) {
  const count = { assets: assets.length, tracks: tracks.length, tasks: tasks.length }[tab]

  return (
    <aside className="sidebar">
      <div className="sidebar__head">
        <span className="section-label">{TITLE[tab]}</span>
        <span className="mono sidebar__count">{count}</span>
      </div>
      {tab === 'assets' && <AssetPanel assets={assets} selectedId={selectedId} onSelect={onSelect} />}
      {tab === 'tracks' && <TrackPanel tracks={tracks} time={time} selectedId={selectedId} onSelect={onSelect} />}
      {tab === 'tasks' && <TaskPanel tasks={tasks} assets={assets} selectedId={selectedId} onSelect={onSelect} />}
    </aside>
  )
}
