import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { keepLayout, layout } from '../lib/layout'
import { clearPicked, getAnchor, setAnchor, setPicked, togglePicked, usePicked } from '../lib/pickStore'
import './DataTable.css'

export interface Column<T> {
  /** Header text; empty for a narrow column such as a status dot. Also names the column's sort. */
  label: string
  /** The column's grid track: a fixed width for short values, `minmax(0, 1fr)` for ones that flex. */
  width: string
  align?: 'right'
  /** The row's primary column reads brighter than the rest, as the name does in a list. */
  primary?: boolean
  /** Figures that should line up down the column. */
  numeric?: boolean
  cell: (row: T) => ReactNode
  /** Ascending order for this column; a column with one can be sorted from its header. */
  sort?: (a: T, b: T) => number
}

export interface Group<T> {
  key: string
  /** Shown as a header that folds; an empty label is a table with no groups. */
  label: string
  rows: T[]
}

interface Props<T> {
  /** Names the table, so its sort is kept while another tab is open. */
  id: string
  columns: Column<T>[]
  groups: Group<T>[]
  rowKey: (row: T) => string
  isSelected: (row: T) => boolean
  /** Extra classes for a row, such as `row--stale` for one that is history. */
  rowClass?: (row: T) => string | false | undefined
  rowTitle?: (row: T) => string | undefined
  onSelect: (row: T) => void
  /** A double-click: what a row stands for, rather than the row itself. */
  onActivate?: (row: T) => void
  onMenu: (e: React.MouseEvent, row: T) => void
  /** Rows listed under this one, which folds them, as a team's members under the team. Null for a plain row. */
  childrenOf?: (row: T) => T[] | null
  /** Right-click on the table but not on a row, such as the space below the last one. */
  onMenuEmpty?: (e: React.MouseEvent) => void
  /** Rows that can be dragged onto others, as an asset into a team. */
  drag?: Drag<T>
  /** The row whose name is being changed in place, in its primary cell. */
  rename?: RowRename<T>
}

export interface RowRename<T> {
  /** The key of the row being renamed, or null. */
  key: string | null
  nameOf: (row: T) => string
  max: number
  /** The new name, or null when it was left as it was. */
  done: (row: T, name: string | null) => void
}

export interface Drag<T> {
  canDrag: (row: T) => boolean
  /**
   * Where a row dragged over `over` (null: over no row) would land, as the key of the row that takes it,
   * or '' for the table itself. Null where it can't be dropped, such as where it already is.
   */
  target: (dragged: T, over: T | null) => string | null
  drop: (dragged: T, target: string) => void
}

type Sort ={ label: string; desc: boolean } | null

/** Each table's sort, so switching tabs and back keeps it, and a reload. */
const sorts = new Map<string, Sort>(Object.entries(layout().sorts ?? {}))

/**
 * Rows in aligned columns under one header, in groups that fold: what a desktop tool lists things in.
 * A row is one line, so a column of values can be read down as easily as a row across. A control in
 * a cell (Ack, Stop) takes its own click; anywhere else on the row selects it.
 *
 * A header click sorts by that column, again reverses it, and a third time goes back to the order the
 * rows came in, which is the one each panel chose for an operator. Rows sort within their group.
 */
export default function DataTable<T>({
  id,
  columns,
  groups,
  rowKey,
  isSelected,
  rowClass,
  rowTitle,
  onSelect,
  onActivate,
  onMenu,
  childrenOf,
  onMenuEmpty,
  drag,
  rename,
}: Props<T>) {
  // Folded groups are kept across reloads; a folded row (a team's shares) only while the page is open.
  // Rows picked together with Ctrl- or Shift-click; a plain click goes back to the one.
  const picked = usePicked()
  const table = useRef<HTMLDivElement>(null)
  useEffect(() => () => clearPicked(), [])
  const click = (e: React.MouseEvent, r: T, key: string) => {
    if (e.ctrlKey || e.metaKey) {
      const was = table.current?.querySelector('.table__row--selected')?.getAttribute('data-key')
      togglePicked(key, was && was !== key ? [was] : [])
      return
    }
    if (e.shiftKey) {
      const keys = [...(table.current?.querySelectorAll('[data-key]') ?? [])].map((el) => el.getAttribute('data-key')!)
      const from = keys.indexOf(getAnchor() ?? table.current?.querySelector('.table__row--selected')?.getAttribute('data-key') ?? key)
      const to = keys.indexOf(key)
      if (from >= 0 && to >= 0) {
        setPicked(keys.slice(Math.min(from, to), Math.max(from, to) + 1))
        setAnchor(keys[from])
        return
      }
    }
    clearPicked()
    setAnchor(key)
    onSelect(r)
  }
  const [folded, setFolded] = useState<ReadonlySet<string>>(() => new Set(layout().groups?.[id]))
  const [sort, setSortState] = useState<Sort>(() => sorts.get(id) ?? null)
  const setSort = (s: Sort) => {
    sorts.set(id, s)
    setSortState(s)
    keepLayout({ sorts: Object.fromEntries(sorts) })
  }
  const toggle = (key: string) =>
    setFolded((f) => {
      const next = new Set(f)
      if (!next.delete(key)) next.add(key)
      keepLayout({ groups: { ...layout().groups, [id]: [...next].filter((k) => !k.startsWith('row:')) } })
      return next
    })
  const clickHeader = (c: Column<T>) => {
    if (!c.sort) return
    if (sort?.label !== c.label) setSort({ label: c.label, desc: false })
    else if (!sort.desc) setSort({ label: c.label, desc: true })
    else setSort(null)
  }
  // The row being dragged, and the key of what it would land in: a row, or '' for the table.
  const [dragged, setDragged] = useState<T | null>(null)
  const [dropAt, setDropAt] = useState<string | null>(null)
  const over = (e: React.DragEvent, r: T | null) => {
    if (dragged === null || !drag) return
    e.stopPropagation()
    const at = drag.target(dragged, r)
    if (at !== null) {
      e.preventDefault()
      e.dataTransfer.dropEffect = 'move'
    }
    setDropAt(at)
  }
  const endDrag = () => {
    setDragged(null)
    setDropAt(null)
  }
  const dropOn = (e: React.DragEvent) => {
    e.preventDefault()
    e.stopPropagation()
    if (dragged !== null && dropAt !== null) drag?.drop(dragged, dropAt)
    endDrag()
  }

  const by = sort && columns.find((c) => c.label === sort.label)?.sort
  const order = (rows: T[]) => (by ? [...rows].sort((a, b) => (sort.desc ? by(b, a) : by(a, b))) : rows)

  const style = { '--cols': columns.map((c) => c.width).join(' ') } as CSSProperties
  const cellClass = (c: Column<T>) =>
    ['table__cell', c.align === 'right' && 'table__cell--right', c.primary && 'table__cell--primary', c.numeric && 'table__cell--num']
      .filter(Boolean)
      .join(' ')

  // A parent row's chevron, or a child's indent, sits at the start of the primary cell.
  const row = (r: T, depth: 0 | 1, kids: T[] | null, parent: string | null) => {
    const key = rowKey(r)
    const open = !folded.has(`row:${key}`)
    const renaming = rename?.key === key
    const canDrag = !renaming && !!drag?.canDrag(r)
    // The row that would take the drop is lit, and the rows under it with it, as the one place it goes.
    const lit = dropAt !== null && dropAt !== '' && (dropAt === key || dropAt === parent)
    return (
      <div
        key={key}
        role="row"
        data-key={key}
        aria-expanded={kids ? open : undefined}
        className={[
          'table__row',
          depth && 'table__row--child',
          kids && 'table__row--parent',
          (picked.size > 1 ? picked.has(key) : isSelected(r)) && 'table__row--selected',
          lit && 'table__row--drop',
          dragged !== null && rowKey(dragged) === key && 'table__row--dragged',
          rowClass?.(r),
        ]
          .filter(Boolean)
          .join(' ')}
        title={rowTitle?.(r)}
        aria-selected={picked.size > 1 ? picked.has(key) : undefined}
        onClick={(e) => click(e, r, key)}
        onDoubleClick={() => onActivate?.(r)}
        onContextMenu={(e) => {
          e.stopPropagation()
          onMenu(e, r)
        }}
        draggable={canDrag || undefined}
        onDragStart={
          canDrag
            ? (e) => {
                e.dataTransfer.effectAllowed = 'move'
                e.dataTransfer.setData('text/plain', key)
                setDragged(r)
              }
            : undefined
        }
        onDragEnd={endDrag}
        onDragOver={(e) => over(e, r)}
        onDrop={dropOn}
      >
        {columns.map((c, i) => (
          <span key={i} className={cellClass(c)} role="cell">
            {c.primary && kids && (
              <button
                className="table__fold"
                aria-label={open ? 'Fold' : 'Unfold'}
                onClick={(e) => {
                  e.stopPropagation()
                  toggle(`row:${key}`)
                }}
              >
                <svg className="table__chevron" width="8" height="8" viewBox="0 0 8 8" aria-hidden>
                  <path d="M2 1.5 5 4 2 6.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
              </button>
            )}
            {c.primary && renaming ? <RowName name={rename.nameOf(r)} max={rename.max} done={(name) => rename.done(r, name)} /> : c.cell(r)}
          </span>
        ))}
      </div>
    )
  }
  const rows = (list: T[]) =>
    order(list).flatMap((r) => {
      const kids = childrenOf?.(r) ?? null
      const shown = kids && !folded.has(`row:${rowKey(r)}`) ? order(kids).map((k) => row(k, 1, null, rowKey(r))) : []
      return [row(r, 0, kids, null), ...shown]
    })

  return (
    <div
      className={['table', (onMenuEmpty || drag) && 'table--fill', dropAt === '' && 'table--drop'].filter(Boolean).join(' ')}
      role="table"
      ref={table}
      aria-multiselectable
      style={style}
      onContextMenu={onMenuEmpty}
      onDragOver={(e) => over(e, null)}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDropAt(null)
      }}
      onDrop={dropOn}
    >
      <div className="table__head" role="row">
        {columns.map((c, i) => {
          const sorted = sort?.label === c.label
          return (
            <span
              key={i}
              role="columnheader"
              aria-sort={sorted ? (sort.desc ? 'descending' : 'ascending') : undefined}
              className={['table__cell', c.align === 'right' && 'table__cell--right', c.sort && 'table__sortable', sorted && 'table__sorted']
                .filter(Boolean)
                .join(' ')}
              onClick={() => clickHeader(c)}
            >
              {c.label}
              {sorted && (
                <svg className={`table__sort${sort.desc ? ' table__sort--desc' : ''}`} width="7" height="7" viewBox="0 0 8 8" aria-hidden>
                  <path d="M1.5 5 4 2.5 6.5 5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
              )}
            </span>
          )
        })}
      </div>
      {groups
        .filter((g) => g.rows.length)
        .map((g) => {
          if (!g.label) return <div key={g.key} role="rowgroup">{rows(g.rows)}</div>
          const open = !folded.has(g.key)
          return (
            <div key={g.key} role="rowgroup">
              <button className="table__group" aria-expanded={open} onClick={() => toggle(g.key)}>
                <svg className="table__chevron" width="8" height="8" viewBox="0 0 8 8" aria-hidden>
                  <path d="M2 1.5 5 4 2 6.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
                {g.label}
                <span className="table__group-count">{g.rows.length}</span>
              </button>
              {open && rows(g.rows)}
            </div>
          )
        })}
    </div>
  )
}

/** A name changed in its row: it takes the keyboard with the name selected; Enter or leaving keeps it, Esc doesn't. */
function RowName({ name, max, done }: { name: string; max: number; done: (name: string | null) => void }) {
  const [draft, setDraft] = useState(name)
  const field = useRef<HTMLInputElement>(null)
  const finished = useRef(false)
  useEffect(() => {
    field.current?.focus()
    field.current?.select()
  }, [])
  const finish = (name: string | null) => {
    if (finished.current) return
    finished.current = true
    done(name)
  }
  return (
    <input
      ref={field}
      className="field table__rename"
      aria-label="Name"
      value={draft}
      maxLength={max}
      spellCheck={false}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => finish(draft.trim() && draft.trim() !== name ? draft.trim() : null)}
      onKeyDown={(e) => {
        e.stopPropagation()
        if (e.key === 'Enter') e.currentTarget.blur()
        if (e.key === 'Escape') finish(null)
      }}
    />
  )
}
