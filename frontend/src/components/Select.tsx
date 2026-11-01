import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

interface Props<T extends string> {
  id?: string
  /** Added to the button's own, for a place that sizes it differently. */
  className?: string
  /** What it sets, for a control with no label beside it. */
  title?: string
  value: T
  options: { value: T; label: string }[]
  onChange: (value: T) => void
}

/** A dropdown drawn by us rather than the OS, so the menu matches the rest of the interface. */
export default function Select<T extends string>({ id, className, title, value, options, onChange }: Props<T>) {
  const button = useRef<HTMLButtonElement>(null)
  const [rect, setRect] = useState<DOMRect | null>(null)
  const open = rect !== null

  useEffect(() => {
    if (!open) return
    const close = () => setRect(null)
    const onDown = (e: PointerEvent) => {
      if (!(e.target as Element).closest('.select__menu') && e.target !== button.current) close()
    }
    window.addEventListener('pointerdown', onDown)
    window.addEventListener('resize', close)
    window.addEventListener('blur', close)
    return () => {
      window.removeEventListener('pointerdown', onDown)
      window.removeEventListener('resize', close)
      window.removeEventListener('blur', close)
    }
  }, [open])

  const pick = (v: T) => {
    setRect(null)
    if (v !== value) onChange(v)
    button.current?.focus()
  }

  return (
    <>
      <button
        ref={button}
        id={id}
        type="button"
        className={`field select${className ? ` ${className}` : ''}`}
        title={title}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => setRect(open ? null : button.current!.getBoundingClientRect())}
        onKeyDown={(e) => {
          if (e.key === 'Escape') setRect(null)
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault()
            const i = options.findIndex((o) => o.value === value)
            const next = options[Math.min(options.length - 1, Math.max(0, i + (e.key === 'ArrowDown' ? 1 : -1)))]
            if (next) onChange(next.value)
          }
        }}
      >
        <span>{options.find((o) => o.value === value)?.label}</span>
        <svg className="select__chevron" width="7" height="4" viewBox="0 0 7 4" aria-hidden>
          <path d="M0 0h7L3.5 4z" fill="currentColor" />
        </svg>
      </button>
      {/* On the page itself, as a desktop menu is: inside a panel, a row that clips its overflow cuts it off. */}
      {rect &&
        createPortal(
          <ul className="select__menu" role="listbox" style={{ left: rect.left, top: rect.bottom + 2, width: rect.width }}>
            {options.map((o) => (
              <li key={o.value} role="option" aria-selected={o.value === value} className="select__option" onClick={() => pick(o.value)}>
                {o.label}
              </li>
            ))}
          </ul>,
          document.body,
        )}
    </>
  )
}
