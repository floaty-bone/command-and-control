import { PLATFORM_LABEL } from '../data/contacts'
import { DISPOSITION_LABEL } from '../data/disposition'
import { ago, isStale, type Track } from '../data/tracks'
import type { MenuTarget } from '../lib/menus'
import { DISPOSITION_VAR } from '../lib/tokens'

interface Props {
  tracks: Track[]
  /** For each track, the one it is probably the same as: a quiet hint on its row. */
  suggestions: Map<string, Track>
  /** Simulation clock, for how long ago each track was last seen. */
  time: number
  selectedId: string | null
  onSelect: (id: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
}

export default function TrackPanel({ tracks, suggestions, time, selectedId, onSelect, onMenu }: Props) {
  if (!tracks.length) {
    return <p className="sidebar__empty">Nothing sensed yet.</p>
  }
  // Newest first, and otherwise in the order they were opened: a list that re-sorted itself every
  // time a sensor gained or lost a contact would move rows out from under the cursor.
  return (
    <div className="sidebar__list">
      {[...tracks].reverse().map((t) => (
        <button
          key={t.id}
          className={`row${t.id === selectedId ? ' row--selected' : ''}${isStale(t, time) ? ' row--stale' : ''}`}
          onClick={() => onSelect(t.id)}
          onContextMenu={(e) => onMenu(e, { type: 'track', id: t.id })}
        >
          <span className="dot" style={{ background: DISPOSITION_VAR[t.disposition] }} />
          <span className="row__main">
            <span className="row__name">
              {t.name}
              {t.threat && <span className="flag-mark flag-mark--threat" title="Threat" />}
              {t.highValue && <span className="flag-mark flag-mark--hvt" title="High value">★</span>}
            </span>
            {suggestions.has(t.id) ? (
              <span className="row__meta row__meta--hint">Same as {suggestions.get(t.id)?.name}?</span>
            ) : (
              <span className="row__meta">
                {PLATFORM_LABEL[t.platform]} · {DISPOSITION_LABEL[t.disposition]}
                {t.source && ` · ${t.source}`}
              </span>
            )}
          </span>
          <span className="mono row__value">{ago(time, t.lastSeen)}</span>
        </button>
      ))}
    </div>
  )
}
