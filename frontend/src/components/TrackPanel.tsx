import { PLATFORM_LABEL } from '../data/contacts'
import { DISPOSITION_LABEL, type Disposition } from '../data/disposition'
import { agoShort, isStale, type Track } from '../data/tracks'
import type { MenuTarget } from '../lib/menus'
import { DISPOSITION_VAR } from '../lib/tokens'
import { byText } from '../lib/byText'
import DataTable, { type Column } from './DataTable'
import './FlagMark.css'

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

/** Sorting by disposition puts the most threatening first. */
const THREAT: Record<Disposition, number> = {
  hostile: 0,
  suspicious: 1,
  unknown: 2,
  pending: 3,
  neutral: 4,
  assumedFriendly: 5,
  friendly: 6,
}

export default function TrackPanel({ tracks, suggestions, time, selectedId, onSelect, onMenu }: Props) {
  if (!tracks.length) {
    return <p className="sidebar__empty">Nothing sensed yet.</p>
  }
  const columns: Column<Track>[] = [
    { label: '', width: '6px', cell: (t) => <span className="dot" style={{ background: DISPOSITION_VAR[t.disposition] }} /> },
    {
      label: 'Track',
      width: '74px',
      primary: true,
      cell: (t) => (
        <>
          <span>{t.name}</span>
          {t.threat && <span className="flag-mark flag-mark--threat" title="Threat" />}
          {t.highValue && <span className="flag-mark flag-mark--hvt" title="High value">★</span>}
        </>
      ),
      sort: (a, b) => byText(a.name, b.name),
    },
    {
      label: 'Platform',
      width: 'minmax(0, 1fr)',
      // A track that is probably another one says so here, in the accent, until merged or kept apart.
      cell: (t) =>
        suggestions.has(t.id) ? (
          <span className="table__hint">Same as {suggestions.get(t.id)?.name}?</span>
        ) : (
          <span>{PLATFORM_LABEL[t.platform]}</span>
        ),
      sort: (a, b) => byText(PLATFORM_LABEL[a.platform], PLATFORM_LABEL[b.platform]),
    },
    {
      label: 'Disposition',
      width: 'minmax(0, 1fr)',
      cell: (t) => <span>{DISPOSITION_LABEL[t.disposition]}</span>,
      sort: (a, b) => THREAT[a.disposition] - THREAT[b.disposition],
    },
    {
      label: 'Seen',
      width: '34px',
      align: 'right',
      numeric: true,
      cell: (t) => agoShort(time, t.lastSeen),
      // Ascending is the most recently seen first, as an age column reads.
      sort: (a, b) => b.lastSeen - a.lastSeen,
    },
  ]
  // Unsorted, newest first and otherwise in the order they were opened: a list that re-sorted itself
  // every time a sensor gained or lost a contact would move rows out from under the cursor.
  return (
    <DataTable
      id="tracks"
      columns={columns}
      groups={[{ key: 'all', label: '', rows: [...tracks].reverse() }]}
      rowKey={(t) => t.id}
      isSelected={(t) => t.id === selectedId}
      rowClass={(t) => isStale(t, time) && 'row--stale'}
      rowTitle={(t) => (t.source ? `${t.name} · from ${t.source}` : undefined)}
      onSelect={(t) => onSelect(t.id)}
      onMenu={(e, t) => onMenu(e, { type: 'track', id: t.id })}
    />
  )
}
