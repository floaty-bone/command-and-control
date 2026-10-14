import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'

type Row = {
  label: string
  icon?: ReactNode
  /** Quiet text at the right edge: a distance, a shortcut, the current value of a submenu. */
  meta?: string
  destructive?: boolean
  disabled?: boolean
}

export type MenuItem =
  | (Row & {
      onSelect: () => void
      /** Marks the current value of the setting the group changes. */
      checked?: boolean
    })
  // A row that opens a list beside it, so a long set of choices costs one row, not twenty.
  | (Row & { submenu: Choice[] })
  | { separator: true }
  | { heading: string }

type Choice = Extract<MenuItem, { onSelect: () => void }>

interface Props {
  x: number
  y: number
  items: MenuItem[]
  onClose: () => void
}

/** A flyout is about this wide; the menu opens it to the left instead when the right edge is too near. */
const FLYOUT_W = 190

const Check = () => (
  <svg width="10" height="8" viewBox="0 0 10 8" aria-hidden="true">
    <path d="M1 4.2 3.8 7 9 1" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
  </svg>
)

const Chevron = () => (
  <svg className="menu__chevron" width="6" height="9" viewBox="0 0 6 9" aria-hidden="true">
    <path d="M1 1l3.5 3.5L1 8" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
  </svg>
)

/** A right-click menu at the pointer. Closes on a pick, an outside press, Escape or any scroll. */
export default function ContextMenu({ x, y, items, onClose }: Props) {
  const ref = useRef<HTMLDivElement>(null)
  const [pos, setPos] = useState({ left: x, top: y })
  const [flip, setFlip] = useState(false)
  // Which submenu row is open, by index.
  const [open, setOpen] = useState<number | null>(null)
  // Moving toward a flyout crosses the rows beside it. Leaving the open row only switches after a
  // beat, and reaching the flyout cancels that, so a diagonal path doesn't close what it's heading for.
  const openRef = useRef<number | null>(null)
  const switching = useRef<number | undefined>(undefined)
  const hoverRow = (e: React.PointerEvent<HTMLButtonElement>, next: number | null) => {
    const row = e.currentTarget
    window.clearTimeout(switching.current)
    const go = () => {
      openRef.current = next
      setOpen(next)
      row.focus({ preventScroll: true })
    }
    if (openRef.current === null || openRef.current === next) go()
    else switching.current = window.setTimeout(go, 160)
  }
  const keepOpen = () => window.clearTimeout(switching.current)
  useEffect(() => () => window.clearTimeout(switching.current), [])

  // Kept inside the window: measured once the menu has its real size.
  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    const { width, height } = el.getBoundingClientRect()
    const left = Math.max(4, Math.min(x, window.innerWidth - width - 4))
    setPos({ left, top: Math.max(4, Math.min(y, window.innerHeight - height - 4)) })
    setFlip(left + width + FLYOUT_W > window.innerWidth)
    el.querySelector<HTMLElement>('button:not(:disabled)')?.focus({ preventScroll: true })
  }, [x, y, items])

  useEffect(() => {
    const onDown = (e: Event) => {
      if (ref.current?.contains(e.target as Node)) return
      // The map opens its menu from its own right-click handling, and the browser's contextmenu
      // for that same press can land after the menu is up: that one is the opener, not an outsider.
      if (e.type === 'contextmenu') {
        const m = e as MouseEvent
        if (Math.abs(m.clientX - x) <= 2 && Math.abs(m.clientY - y) <= 2) return
      }
      onClose()
    }
    const close = () => onClose()
    // Capture, so a right-click elsewhere closes this menu before that target opens its own.
    window.addEventListener('pointerdown', onDown, true)
    window.addEventListener('contextmenu', onDown, true)
    window.addEventListener('wheel', close, true)
    window.addEventListener('resize', close)
    window.addEventListener('blur', close)
    return () => {
      window.removeEventListener('pointerdown', onDown, true)
      window.removeEventListener('contextmenu', onDown, true)
      window.removeEventListener('wheel', close, true)
      window.removeEventListener('resize', close)
      window.removeEventListener('blur', close)
    }
  }, [onClose, x, y])

  const lead = (list: MenuItem[]) => list.some((i) => 'label' in i && (i.icon || ('checked' in i && i.checked !== undefined)))

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault()
      onClose()
      return
    }
    const here = (e.target as HTMLElement).closest<HTMLElement>('.menu')
    if (!here) return
    // Arrows move within the list the focus is in; a submenu is a list of its own.
    const buttons = [...here.querySelectorAll<HTMLButtonElement>(':scope > button:not(:disabled), :scope > .menu__host > button:not(:disabled)')]
    const i = buttons.indexOf(document.activeElement as HTMLButtonElement)
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      const step = e.key === 'ArrowDown' ? 1 : -1
      buttons[(i + step + buttons.length) % buttons.length]?.focus()
    } else if (e.key === 'ArrowRight' && document.activeElement?.hasAttribute('aria-haspopup')) {
      e.preventDefault()
      const index = Number((document.activeElement as HTMLElement).dataset.index)
      openRef.current = index
      setOpen(index)
      requestAnimationFrame(() =>
        (document.activeElement as HTMLElement).parentElement?.querySelector<HTMLElement>('.menu--sub button:not(:disabled)')?.focus(),
      )
    } else if (e.key === 'ArrowLeft' && here.classList.contains('menu--sub')) {
      e.preventDefault()
      here.parentElement?.querySelector<HTMLElement>(':scope > button')?.focus()
      openRef.current = null
      setOpen(null)
    }
  }

  const choice = (item: Choice, list: MenuItem[], key: number, inFlyout = false) => (
    <button
      key={key}
      role="menuitem"
      className={`menu__item${item.destructive ? ' menu__item--destructive' : ''}`}
      disabled={item.disabled}
      onPointerEnter={(e) => {
        // Inside a flyout, pointing at an option is staying: it never closes the flyout it is in.
        if (inFlyout) {
          keepOpen()
          e.currentTarget.focus({ preventScroll: true })
        } else hoverRow(e, null)
      }}
      onClick={() => {
        onClose()
        item.onSelect()
      }}
    >
      {lead(list) && <span className="menu__lead">{item.icon ?? (item.checked && <Check />)}</span>}
      <span className="menu__label">{item.label}</span>
      {item.meta && <span className="mono menu__meta">{item.meta}</span>}
    </button>
  )

  return (
    <div ref={ref} className="menu" role="menu" style={pos} onKeyDown={onKeyDown} onContextMenu={(e) => e.preventDefault()}>
      {items.map((item, i) => {
        if ('separator' in item) return <div key={i} className="menu__separator" role="separator" />
        if ('heading' in item) {
          return (
            <div key={i} className="menu__heading section-label">
              {item.heading}
            </div>
          )
        }
        if ('submenu' in item) {
          return (
            <div key={i} className="menu__host">
              <button
                role="menuitem"
                aria-haspopup="menu"
                aria-expanded={open === i}
                data-index={i}
                className={`menu__item${item.destructive ? ' menu__item--destructive' : ''}${open === i ? ' menu__item--open' : ''}`}
                onPointerEnter={(e) => hoverRow(e, i)}
                onClick={() => {
                  openRef.current = i
                  setOpen(i)
                }}
              >
                {lead(items) && <span className="menu__lead">{item.icon}</span>}
                <span className="menu__label">{item.label}</span>
                {item.meta && <span className="mono menu__meta">{item.meta}</span>}
                <Chevron />
              </button>
              {open === i && (
                <div className={`menu menu--sub${flip ? ' menu--flip' : ''}`} role="menu" onPointerEnter={keepOpen}>
                  {item.submenu.map((c, j) => choice(c, item.submenu, j, true))}
                </div>
              )}
            </div>
          )
        }
        return choice(item, items, i)
      })}
    </div>
  )
}
