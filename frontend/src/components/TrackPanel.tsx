import { PLATFORM_LABEL } from '../data/contacts'
import { DISPOSITION_LABEL, type Disposition } from '../data/disposition'
import { emergencyOf, emergencyText, iffOf, mismatch, squawk } from '../data/identity'
import Star from './Star'
import { IconStar } from './icons'
import { frequencyText, isSignalStale, type Signal } from '../data/signals'
import { DISMISSED_SHOWN_S, type Point } from '../data/points'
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
  /** Marked points, seen and not yet tracks: a group of their own under the signals. */
  points: Point[]
  /** The points an order is investigating now. */
  investigating: Set<string>
  /** For each track, the one it is probably the same as: a quiet hint on its row. */
  suggestions: Map<string, Track>
  /** Simulation clock, for how long ago each track was last seen. */
  time: number
  selectedId: string | null
  onSelect: (id: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
  /** Stars or unstars a track (IDENTITY_PLAN step 4). */
  onStar: (id: string, on: boolean) => void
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

/** What the sensors know of, one row each: a track, a signal heard, or a point marked. */
type Row = { kind: 'track'; t: Track } | { kind: 'signal'; s: Signal } | { kind: 'point'; p: Point }

const idOf = (r: Row) => (r.kind === 'track' ? r.t.id : r.kind === 'signal' ? r.s.id : r.p.id)
const nameOf = (r: Row) => (r.kind === 'track' ? r.t.name : r.kind === 'signal' ? r.s.name : r.p.name)
const iffText = (r: Row, time: number) => (r.kind === 'track' ? (iffOf(r.t.transponder, time)?.text ?? '') : '')
const seenOf = (r: Row) => (r.kind === 'track' ? r.t.lastSeen : r.kind === 'signal' ? r.s.lastHeard : r.p.at)
/** What a column says of a point: its note, then where it stands. */
const POINT_STATE_LABEL: Record<Point['state'], string> = { open: 'Open', tracked: 'Tracked', dismissed: 'Dismissed' }

export default function TrackPanel({ tracks, signals, points, investigating, suggestions, time, selectedId, onSelect, onMenu, onStar }: Props) {
  // A dismissed point stays a while, dimmed, so it can be taken back; then it leaves the list.
  const shownPoints = points.filter((p) => p.state !== 'dismissed' || time - (p.decided?.at ?? p.at) < DISMISSED_SHOWN_S)
  if (!tracks.length && !signals.length && !shownPoints.length) {
    return <p className="sidebar__empty">Nothing sensed yet.</p>
  }
  const columns: Column<Row>[] = [
    {
      label: '',
      width: '6px',
      cell: (r) => <span className="dot" style={{ background: DISPOSITION_VAR[r.kind === 'track' ? r.t.disposition : 'unknown'] }} />,
    },
    { label: '', width: '10px', cell: (r) => (r.kind === 'track' ? <Star on={!!r.t.flags?.starred} onToggle={(on) => onStar(r.t.id, on)} /> : null) },
    {
      label: 'Track',
      width: '74px',
      primary: true,
      cell: (r) =>
        r.kind !== 'track' ? (
          <span className="code">{nameOf(r)}</span>
        ) : (
          <>
            <span className="code">{r.t.name}</span>
            {r.t.threat && <span className="flag-mark flag-mark--threat" title="Threat" />}
            {r.t.highValue && <IconStar filled className="flag-mark flag-mark--hvt" />}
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
        r.kind === 'point' ? (
          <span title={r.p.note}>{r.p.note || `Marked by ${r.p.markedBy}`}</span>
        ) : r.kind === 'signal' ? (
          <span className="mono">{frequencyText(r.s.freqMHz)}</span>
        ) : suggestions.has(r.t.id) ? (
          <span className="table__hint">Same as {suggestions.get(r.t.id)?.name}?</span>
        ) : (
          <span>{PLATFORM_LABEL[r.t.platform]}</span>
        ),
      sort: (a, b) => byText(platformOf(a), platformOf(b)),
    },
    {
      label: 'Disposition',
      width: 'minmax(0, 1fr)',
      // For a signal: where it is, if its lines fix it, else how many lines there are.
      // A friend's IFF reply on a track called hostile or suspicious: in the warning colour until either changes.
      cell: (r) => (
        <span className={r.kind === 'track' && mismatch(r.t, time) ? 'table__warning' : undefined}>
          {r.kind === 'track'
            ? DISPOSITION_LABEL[r.t.disposition]
            : r.kind === 'signal'
              ? signalState(r.s)
              : r.p.state === 'open' && investigating.has(r.p.id)
                ? 'Investigating'
                : POINT_STATE_LABEL[r.p.state]}
        </span>
      ),
      sort: (a, b) => (a.kind === 'track' ? THREAT[a.t.disposition] : 9) - (b.kind === 'track' ? THREAT[b.t.disposition] : 9),
    },
    {
      // What the track answered an interrogator (IDENTITY_PLAN step 2), quiet once stale; — when never asked.
      label: 'IFF',
      width: '50px',
      cell: (r) => {
        if (r.kind !== 'track') return null
        // An emergency, by squawk or declared, before anything IFF says: in the warning colour.
        const emergency = emergencyOf(r.t)
        // The code alone, in red, is what an operator reads at a glance; the cell's title says it in full.
        if (emergency)
          return (
            <span className="table__warning" title={emergencyText(emergency)}>
              {emergency.code !== undefined ? squawk(emergency.code) : 'Emergency'}
            </span>
          )
        const iff = iffOf(r.t.transponder, time)
        return <span className={!iff || iff.stale ? 'table__quiet' : undefined}>{iff?.text ?? '—'}</span>
      },
      sort: (a, b) => byText(iffText(a, time), iffText(b, time)),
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
  if (shownPoints.length) groups.push({ key: 'points', label: 'Points', rows: [...shownPoints].reverse().map((p): Row => ({ kind: 'point', p })) })
  // Unsorted, newest first and otherwise in the order they were opened: a list that re-sorted itself
  // every time a sensor gained or lost a contact would move rows out from under the cursor.
  return (
    <DataTable
      id="tracks"
      columns={columns}
      groups={groups.filter((g) => g.rows.length)}
      rowKey={idOf}
      isSelected={(r) => idOf(r) === selectedId}
      rowClass={(r) =>
        [
          (r.kind === 'track' ? isStale(r.t, time) : r.kind === 'signal' ? isSignalStale(r.s, time) : r.p.state !== 'open') && 'row--stale',
          r.kind === 'track' && r.t.flags?.exercise && 'row--exercise',
        ]
          .filter(Boolean)
          .join(' ')
      }
      rowTitle={(r) => (r.kind === 'track' && r.t.source ? `${r.t.name} · from ${r.t.source}` : undefined)}
      onSelect={(r) => onSelect(idOf(r))}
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

/** What a row says under Platform, for sorting: a track's platform, a signal's frequency, a point's note. */
const platformOf = (r: Row) => (r.kind === 'track' ? PLATFORM_LABEL[r.t.platform] : r.kind === 'signal' ? frequencyText(r.s.freqMHz) : r.p.note)
