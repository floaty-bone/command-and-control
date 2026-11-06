import { useEffect, useRef, useState, type ReactNode } from 'react'
import { keepLayout, layout } from '../lib/layout'
import './Inspector.css'

/**
 * The right panel's parts, as Photoshop's Properties panel and VS Code's views have them: a header with
 * the subject and its tools, sections that fold, and rows of label and value on one grid.
 */

/** A name that can be changed: Enter or leaving keeps it, Esc puts it back, an empty name isn't one. */
export interface Rename {
  max: number
  onRename: (name: string) => void
  /** Changes when the name should take the keyboard, as after Rename… or a new team. */
  focus?: number
}

/**
 * The panel header: what is selected, what kind of thing it is, and the few tools that act on it. A
 * name that can be changed is changed where it is read, in place, as a layer or a track is named.
 */
export function InspectorHead({ icon, name, sub, rename, children }: { icon: ReactNode; name: string; sub: string; rename?: Rename; children?: ReactNode }) {
  return (
    <div className="inspector__head">
      {icon}
      {rename ? <NameField name={name} {...rename} /> : <h2 className="inspector__name">{name}</h2>}
      <span className="inspector__sub">{sub}</span>
      {children && <span className="inspector__tools">{children}</span>}
    </div>
  )
}

function NameField({ name, max, onRename, focus }: Rename & { name: string }) {
  const [draft, setDraft] = useState(name)
  // A new name from outside (this rename, or another operator's) resets the draft in place: remounting
  // would take the focus again for the same rename and keep Delete typing into the field.
  const [shown, setShown] = useState(name)
  if (name !== shown) {
    setShown(name)
    setDraft(name)
  }
  const field = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (!focus) return
    field.current?.focus()
    field.current?.select()
  }, [focus])
  const commit = () => {
    const next = draft.trim()
    if (next && next !== name) onRename(next)
    else setDraft(name)
  }
  return (
    <input
      ref={field}
      className="inspector__name inspector__name--edit"
      aria-label="Name"
      title="Rename"
      value={draft}
      maxLength={max}
      spellCheck={false}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') e.currentTarget.blur()
        if (e.key === 'Escape') {
          setDraft(name)
          // After the draft is put back, so the blur doesn't keep what was typed.
          const el = e.currentTarget
          requestAnimationFrame(() => el.blur())
        }
      }}
    />
  )
}

/** A small icon tool in a header, as VS Code's view titles hold them. */
export function Tool({ label, onClick, pressed, danger, children }: { label: string; onClick: (e: React.MouseEvent<HTMLButtonElement>) => void; pressed?: boolean; danger?: boolean; children: ReactNode }) {
  return (
    <button
      className={`inspector__tool${danger ? ' inspector__tool--danger' : ''}`}
      aria-label={label}
      title={label}
      aria-pressed={pressed}
      onClick={(e) => {
        e.stopPropagation()
        onClick(e)
      }}
    >
      {children}
    </button>
  )
}

/** Which sections the operator has folded or opened, by title, so every asset opens the same way, across reloads. */
const folded = new Set<string>(layout().folded)
const unfolded = new Set<string>(layout().unfolded)

/**
 * A titled group of rows that folds; `tools` sit at the right of its title, such as Stop on an order.
 * A detail section starts `closed` until the operator opens it.
 */
export function Section({
  title,
  tools,
  closed,
  onDropId,
  children,
}: {
  title: string
  tools?: ReactNode
  closed?: boolean
  /** Takes a row dragged in from a list, by its id: an asset onto a team's members. */
  onDropId?: (id: string) => void
  children: ReactNode
}) {
  const [over, setOver] = useState(false)
  const [open, setOpen] = useState(closed ? unfolded.has(title) : !folded.has(title))
  const toggle = () => {
    if (open) {
      folded.add(title)
      unfolded.delete(title)
    } else {
      folded.delete(title)
      unfolded.add(title)
    }
    setOpen(!open)
    keepLayout({ folded: [...folded], unfolded: [...unfolded] })
  }
  return (
    <section
      className={`prop-section${over ? ' prop-section--drop' : ''}`}
      onDragOver={
        onDropId &&
        ((e) => {
          if (!e.dataTransfer.types.includes('text/plain')) return
          e.preventDefault()
          e.dataTransfer.dropEffect = 'move'
          setOver(true)
        })
      }
      onDragLeave={onDropId && ((e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setOver(false))}
      onDrop={
        onDropId &&
        ((e) => {
          e.preventDefault()
          setOver(false)
          onDropId(e.dataTransfer.getData('text/plain'))
        })
      }
    >
      <div className="prop-section__head">
        <button className="prop-section__title" aria-expanded={open} onClick={toggle}>
          <svg className="prop-section__chevron" width="8" height="8" viewBox="0 0 8 8" aria-hidden>
            <path d="M2 1.5 5 4 2 6.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
          {title}
        </button>
        {tools}
      </div>
      {open && <div className="prop-section__body">{children}</div>}
    </section>
  )
}

export type Tone = 'warn' | 'alarm' | 'quiet'

/** One property: its label, and its value or the control that sets it. */
export function Prop({ label, tone, wrap, children }: { label: string; tone?: Tone; wrap?: boolean; children: ReactNode }) {
  return (
    <div className={`prop${wrap ? ' prop--wrap' : ''}`}>
      <span className="prop__label">{label}</span>
      <span className={`prop__value${tone ? ` prop__value--${tone}` : ''}`}>{children}</span>
    </div>
  )
}

/** A small text button sized to a property row: Stop, Resume, Merge, Split. */
export function RowButton({ onClick, primary, disabled, title, children }: { onClick: () => void; primary?: boolean; disabled?: boolean; title?: string; children: ReactNode }) {
  return (
    <button className={`btn prop-button${primary ? ' prop-button--primary' : ''}`} disabled={disabled} title={title} onClick={onClick}>
      {children}
    </button>
  )
}

/** The trash can, for the one header tool that deletes. */
export const TrashIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
    <path
      d="M1.5 3h9M4.5 3V1.75h3V3M2.75 3l.5 7.25h5.5l.5-7.25M5 5v3.5M7 5v3.5"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.1"
      strokeLinecap="round"
      strokeLinejoin="round"
    />
  </svg>
)

/**
 * A number typed in place in a property row: committed on Enter or blur, Escape puts it back. Empty clears it
 * (`onSet(undefined)`); one outside `min`–`max`, or not a number, goes back to what it was. `scale` divides what is
 * held for showing, so metres can be typed in km.
 */
export function NumberField({ value, onSet, label, min = 0, max, scale = 1, digits = 0, width, placeholder = '—' }: { value: number | undefined; onSet: (v: number | undefined) => void; label: string; min?: number; max: number; scale?: number; digits?: number; width?: string; placeholder?: string }) {
  const shown = value === undefined ? '' : String(Math.round((value / scale) * 10 ** digits) / 10 ** digits)
  const [draft, setDraft] = useState(shown)
  const [was, setWas] = useState(shown)
  // Another operator's value, or this one coming back from the node, resets the draft in place.
  if (shown !== was) {
    setWas(shown)
    setDraft(shown)
  }
  const commit = () => {
    if (draft.trim() === '') return value !== undefined && onSet(undefined)
    const typed = Number(draft.replace(',', '.'))
    if (!Number.isFinite(typed) || typed < min || typed > max) return setDraft(shown)
    const next = Math.round(typed * scale)
    if (next !== (value === undefined ? undefined : Math.round(value))) onSet(next)
  }
  return (
    <input
      className="prop-number"
      style={width ? { width } : undefined}
      aria-label={label}
      inputMode="decimal"
      placeholder={placeholder}
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') e.currentTarget.blur()
        if (e.key === 'Escape') {
          setDraft(shown)
          const el = e.currentTarget
          requestAnimationFrame(() => el.blur())
        }
      }}
    />
  )
}

/** Two words a click switches between, such as AGL and MSL: shows what is set, says what a click makes it. */
export function Flip<T extends string>({ value, options, onChange, label }: { value: T; options: [T, T]; onChange: (v: T) => void; label: string }) {
  const other = value === options[0] ? options[1] : options[0]
  return (
    <button type="button" className="prop-flip" aria-label={`${label}: ${value.toUpperCase()}`} title={`${value.toUpperCase()}: click for ${other.toUpperCase()}`} onClick={() => onChange(other)}>
      {value.toUpperCase()}
    </button>
  )
}
