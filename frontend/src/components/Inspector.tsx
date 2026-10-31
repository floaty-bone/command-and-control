import { useState, type ReactNode } from 'react'
import './Inspector.css'

/**
 * The right panel's parts, as Photoshop's Properties panel and VS Code's views have them: a header with
 * the subject and its tools, sections that fold, and rows of label and value on one grid.
 */

/** The panel header: what is selected, what kind of thing it is, and the few tools that act on it. */
export function InspectorHead({ icon, name, sub, children }: { icon: ReactNode; name: string; sub: string; children?: ReactNode }) {
  return (
    <div className="inspector__head">
      {icon}
      <h2 className="inspector__name">{name}</h2>
      <span className="inspector__sub">{sub}</span>
      {children && <span className="inspector__tools">{children}</span>}
    </div>
  )
}

/**
 * Views of one subject, as tabs under its header: flat, the open one joined to the panel below it and
 * the rest a shade darker, as a DAW's inspector tabs are.
 */
export function InspectorTabs<T extends string>({ tabs, value, onChange }: { tabs: { id: T; label: string }[]; value: T; onChange: (id: T) => void }) {
  return (
    <div className="inspector__tabs" role="tablist">
      {tabs.map((t) => (
        <button key={t.id} role="tab" aria-selected={t.id === value} className="inspector__tab" onClick={() => onChange(t.id)}>
          {t.label}
        </button>
      ))}
    </div>
  )
}

/** A small icon tool in a header, as VS Code's view titles hold them. */
export function Tool({ label, onClick, pressed, danger, children }: { label: string; onClick: () => void; pressed?: boolean; danger?: boolean; children: ReactNode }) {
  return (
    <button
      className={`inspector__tool${danger ? ' inspector__tool--danger' : ''}`}
      aria-label={label}
      title={label}
      aria-pressed={pressed}
      onClick={(e) => {
        e.stopPropagation()
        onClick()
      }}
    >
      {children}
    </button>
  )
}

/** Which sections the operator has folded or opened, by title: kept while the page is open, so every asset opens the same way. */
const folded = new Set<string>()
const unfolded = new Set<string>()

/**
 * A titled group of rows that folds; `tools` sit at the right of its title, such as Stop on an order.
 * A detail section starts `closed` until the operator opens it.
 */
export function Section({ title, tools, closed, children }: { title: string; tools?: ReactNode; closed?: boolean; children: ReactNode }) {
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
  }
  return (
    <section className="prop-section">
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

export type Tone = 'warn' | 'quiet'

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
