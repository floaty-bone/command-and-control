import type { Asset } from '../data/assets'
import type { Task } from '../data/tasks'
import type { RailTab } from './IconRail'
import AssetPanel from './AssetPanel'
import TaskPanel from './TaskPanel'
import './Sidebar.css'

interface Props {
  tab: RailTab
  assets: Asset[]
  tasks: Task[]
  selectedId: string | null
  onSelect: (id: string) => void
}

const TITLE: Record<RailTab, string> = { assets: 'Assets', tasks: 'Tasks' }

/** The left panel: a track list, driven by the icon rail rather than its own tabs. */
export default function Sidebar({ tab, assets, tasks, selectedId, onSelect }: Props) {
  const count = tab === 'assets' ? assets.length : tasks.length

  return (
    <aside className="sidebar">
      <div className="sidebar__head">
        <span className="section-label">{TITLE[tab]}</span>
        <span className="mono sidebar__count">{count}</span>
      </div>
      {tab === 'assets' ? (
        <AssetPanel assets={assets} selectedId={selectedId} onSelect={onSelect} />
      ) : (
        <TaskPanel tasks={tasks} assets={assets} selectedId={selectedId} onSelect={onSelect} />
      )}
    </aside>
  )
}
