import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import './ConfirmPopover.css'

interface Props {
  x: number
  y: number
  /** What will happen, in a line: "Disband TEAM 1? Its 3 assets go back to the list." */
  children: ReactNode
  /** The button's word: Disband, Delete. */
  verb: string
  onConfirm: () => void
  onClose: () => void
}

/**
 * A one-line check before something is removed, where the operator asked for it: by the menu, the row
 * or the tool. Enter confirms and Esc keeps it, so a Delete then an Enter is the whole gesture; a click
 * anywhere else keeps it too.
 */
export default function ConfirmPopover({ x, y, children, verb, onConfirm, onClose }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const [pos, setPos] = useState({ left: x, top: y })
  useLayoutEffect(() => {
    const r = box.current?.getBoundingClientRect()
    if (!r) return
    setPos({ left: Math.max(4, Math.min(x, window.innerWidth - r.width - 4)), top: y + r.height > window.innerHeight - 4 ? Math.max(4, y - r.height - 24) : y })
  }, [x, y])
  useEffect(() => {
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && onClose()
    // Ahead of every other key handler, so Esc here doesn't also back out of something else.
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Enter') {
        onConfirm()
        onClose()
      } else if (e.key === 'Escape') onClose()
      else return
      e.preventDefault()
      e.stopPropagation()
    }
    // Next tick, so the press that opened it doesn't close it.
    const t = setTimeout(() => window.addEventListener('pointerdown', away))
    window.addEventListener('keydown', key, true)
    return () => {
      clearTimeout(t)
      window.removeEventListener('pointerdown', away)
      window.removeEventListener('keydown', key, true)
    }
  }, [onConfirm, onClose])

  return createPortal(
    <div ref={box} className="confirm-pop" role="alertdialog" aria-label={verb} style={pos}>
      <span className="confirm-pop__text">{children}</span>
      <span className="confirm-pop__buttons">
        <button className="btn prop-button" title="Keep it (Esc)" onClick={onClose}>
          Cancel
        </button>
        <button
          className="btn prop-button prop-button--danger"
          title={`${verb} (Enter)`}
          onClick={() => {
            onConfirm()
            onClose()
          }}
        >
          {verb}
        </button>
      </span>
    </div>,
    document.body,
  )
}
