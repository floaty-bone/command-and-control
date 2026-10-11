import type { ReactElement } from 'react'
import './IconRail.css'

export type RailTab = 'assets' | 'tracks' | 'tasks'

interface Props {
  tab: RailTab
  collapsed: boolean
  /** Tracks some sensor holds right now. */
  trackCount: number
  taskCount: number
  onSelect: (tab: RailTab) => void
}

/* Drawn rather than typed: a text glyph inherits a font's own weight and metrics and
   lands off-centre at small sizes. These share one stroke weight and one 20px box. */
const ICON: Record<RailTab, ReactElement> = {
  assets: (
    <svg viewBox="0 0 20 20" aria-hidden="true">
      <path d="M10 2.6 17.4 10 10 17.4 2.6 10z" />
    </svg>
  ),
  // A reticle: what the fleet's sensors are looking at.
  tracks: (
    <svg viewBox="0 0 20 20" aria-hidden="true">
      <circle cx="10" cy="10" r="5" />
      <path d="M10 2.5v3M10 14.5v3M2.5 10h3M14.5 10h3" />
    </svg>
  ),
  tasks: (
    <svg viewBox="0 0 20 20" aria-hidden="true">
      <path d="M3.5 6h13M3.5 10h13M3.5 14h8" />
    </svg>
  ),
}

/** Left nav dock: icon buttons pick what the track-list panel shows. */
export default function IconRail({ tab, collapsed, trackCount, taskCount, onSelect }: Props) {
  const item = (key: RailTab, label: string, badge?: number) => (
    <button
      key={key}
      className="rail__btn"
      aria-label={label}
      aria-pressed={!collapsed && tab === key}
      title={label}
      onClick={() => onSelect(key)}
    >
      {ICON[key]}
      {!!badge && <span className="rail__badge">{badge}</span>}
    </button>
  )

  return (
    <nav className="rail">
      {item('assets', 'Assets')}
      {item('tracks', 'Tracks', trackCount || undefined)}
      {item('tasks', 'Tasks', taskCount || undefined)}
    </nav>
  )
}
