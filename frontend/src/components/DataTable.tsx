import { useState, type CSSProperties, type ReactNode } from 'react'
import './DataTable.css'

export interface Column<T> {
  /** Header text; empty for a narrow column such as a status dot. */
  label: string
  /** The column's grid track: a fixed width for short values, `minmax(0, 1fr)` for ones that flex. */
  width: string
  align?: 'right'
  /** The row's primary column reads brighter than the rest, as the name does in a list. */
  primary?: boolean
  /** Figures that should line up down the column. */
  numeric?: boolean
  cell: (row: T) => ReactNode
}

export interface Group<T> {
  key: string
  label: string
  rows: T[]
}

interface Props<T> {
  columns: Column<T>[]
  groups: Group<T>[]
  rowKey: (row: T) => string
  isSelected: (row: T) => boolean
  /** Extra classes for a row, such as `row--stale` for one that is history. */
  rowClass?: (row: T) => string | false | undefined
  rowTitle?: (row: T) => string | undefined
  onSelect: (row: T) => void
  onMenu: (e: React.MouseEvent, row: T) => void
}

/**
 * Rows in aligned columns under one header, in groups that fold: what a desktop tool lists things in.
 * A row is one line, so a column of values can be read down as easily as a row across. A control in
 * a cell (Ack, Stop) takes its own click; anywhere else on the row selects it.
 */
export default function DataTable<T>({ columns, groups, rowKey, isSelected, rowClass, rowTitle, onSelect, onMenu }: Props<T>) {
  const [folded, setFolded] = useState<ReadonlySet<string>>(new Set())
  const toggle = (key: string) =>
    setFolded((f) => {
      const next = new Set(f)
      if (!next.delete(key)) next.add(key)
      return next
    })
  const style = { '--cols': columns.map((c) => c.width).join(' ') } as CSSProperties
  const cellClass = (c: Column<T>) =>
    ['table__cell', c.align === 'right' && 'table__cell--right', c.primary && 'table__cell--primary', c.numeric && 'table__cell--num']
      .filter(Boolean)
      .join(' ')

  return (
    <div className="table" role="table" style={style}>
      <div className="table__head" role="row">
        {columns.map((c, i) => (
          <span key={i} className={`table__cell${c.align === 'right' ? ' table__cell--right' : ''}`} role="columnheader">
            {c.label}
          </span>
        ))}
      </div>
      {groups
        .filter((g) => g.rows.length)
        .map((g) => {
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
              {open &&
                g.rows.map((r) => (
                  <div
                    key={rowKey(r)}
                    role="row"
                    className={['table__row', isSelected(r) && 'table__row--selected', rowClass?.(r)].filter(Boolean).join(' ')}
                    title={rowTitle?.(r)}
                    onClick={() => onSelect(r)}
                    onContextMenu={(e) => onMenu(e, r)}
                  >
                    {columns.map((c, i) => (
                      <span key={i} className={cellClass(c)} role="cell">
                        {c.cell(r)}
                      </span>
                    ))}
                  </div>
                ))}
            </div>
          )
        })}
    </div>
  )
}
