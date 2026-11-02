import { PLATFORM_LABEL } from '../data/contacts'
import { DISPOSITION_LABEL, type Disposition } from '../data/disposition'
import { frequencyText, isSignalStale, type Signal } from '../data/signals'
import { agoShort, isStale, type Track } from '../data/tracks'
import { plusMinus } from '../data/uncertainty'
import type { MenuTarget } from '../lib/menus'
import { DISPOSITION_VAR } from '../lib/tokens'
import { byText } from '../lib/byText'
import DataTable, { type Column } from './DataTable'
import './FlagMark.css'

interface Props {
  tracks: Track[]
  /** Emitters heard, perhaps never seen: their own group under the tracks. */
  signals: Signal[]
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

/** What the sensors know of, one row each: a track, or a signal heard. */
type Row = { kind: 'track'; t: Track } | { kind: 'signal'; s: Signal }

const nameOf = (r: Row) => (r.kind === 'track' ? r.t.name : r.s.name)
const seenOf = (r: Row) => (r.kind === 'track' ? r.t.lastSeen : r.s.lastHeard)

export default function TrackPanel({ tracks, signals, suggestions, time, selectedId, onSelect, onMenu }: Props) {
  if (!tracks.length && !signals.length) {
    return <p className="sidebar__empty">Nothing sensed yet.</p>
  }
  const columns: Column<Row>[] = [
    {
      label: '',
      width: '6px',
      cell: (r) => <span className="dot" style={{ background: DISPOSITION_VAR[r.kind === 'track' ? r.t.disposition : 'unknown'] }} />,
    },
    {
      label: 'Track',
      width: '74px',
      primary: true,
      cell: (r) =>
        r.kind === 'signal' ? (
          <span>{r.s.name}</span>
        ) : (
          <>
            <span>{r.t.name}</span>
            {r.t.threat && <span className="flag-mark flag-mark--threat" title="Threat" />}
            {r.t.highValue && <span className="flag-mark flag-mark--hvt">★</span>}
          </>
        ),
      sort: (a, b) => byText(nameOf(a), nameOf(b)),
    },
    {
      label: 'Platform',
      width: 'minmax(0, 1fr)',
      // A track that is probably another one says so here, in the accent, until merged or kept apart. A signal
      // shows its frequency, which is all that is known of what it is.
      cell: (r) =>
        r.kind === 'signal' ? (
          <span className="mono">{frequencyText(r.s.freqMHz)}</span>
        ) : suggestions.has(r.t.id) ? (
          <span className="table__hint">Same as {suggestions.get(r.t.id)?.name}?</span>
        ) : (
          <span>{PLATFORM_LABEL[r.t.platform]}</span>
        ),
      sort: (a, b) =>
        byText(a.kind === 'track' ? PLATFORM_LABEL[a.t.platform] : frequencyText(a.s.freqMHz), b.kind === 'track' ? PLATFORM_LABEL[b.t.platform] : frequencyText(b.s.freqMHz)),
    },
    {
      label: 'Disposition',
      width: 'minmax(0, 1fr)',
      // For a signal: where it is, if its lines fix it, else how many lines there are.
      cell: (r) => <span>{r.kind === 'track' ? DISPOSITION_LABEL[r.t.disposition] : signalState(r.s)}</span>,
      sort: (a, b) => (a.kind === 'track' ? THREAT[a.t.disposition] : 9) - (b.kind === 'track' ? THREAT[b.t.disposition] : 9),
    },
    {
      label: 'Seen',
      width: '34px',
      align: 'right',
      numeric: true,
      cell: (r) => agoShort(time, seenOf(r)),
      // Ascending is the most recently seen first, as an age column reads.
      sort: (a, b) => seenOf(b) - seenOf(a),
    },
  ]
  const groups = [{ key: 'tracks', label: signals.length ? 'Tracks' : '', rows: [...tracks].reverse().map((t): Row => ({ kind: 'track', t })) }]
  if (signals.length) groups.push({ key: 'signals', label: 'Signals', rows: [...signals].reverse().map((s): Row => ({ kind: 'signal', s })) })
  // Unsorted, newest first and otherwise in the order they were opened: a list that re-sorted itself
  // every time a sensor gained or lost a contact would move rows out from under the cursor.
  return (
    <DataTable
      id="tracks"
      columns={columns}
      groups={groups.filter((g) => g.rows.length)}
      rowKey={(r) => (r.kind === 'track' ? r.t.id : r.s.id)}
      isSelected={(r) => (r.kind === 'track' ? r.t.id : r.s.id) === selectedId}
      rowClass={(r) => (r.kind === 'track' ? isStale(r.t, time) : isSignalStale(r.s, time)) && 'row--stale'}
      rowTitle={(r) => (r.kind === 'track' && r.t.source ? `${r.t.name} · from ${r.t.source}` : undefined)}
      onSelect={(r) => onSelect(r.kind === 'track' ? r.t.id : r.s.id)}
      onMenu={(e, r) => r.kind === 'track' && onMenu(e, { type: 'track', id: r.t.id })}
    />
  )
}

/** "Located ±80 m", "2 lines", "Unheard": what is known of where a signal is. */
function signalState(s: Signal): string {
  if (s.fixed && s.uncertainty) return `Located ${plusMinus(s.uncertainty)}`
  const n = new Set(s.lines.map((l) => l.assetId)).size
  return n ? `${n} ${n === 1 ? 'bearing' : 'bearings'}` : 'Unheard'
}
