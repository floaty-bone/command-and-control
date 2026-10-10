import { useRef, type PointerEvent } from 'react'
import './ResizeHandle.css'

interface Props {
  side: 'left' | 'right'
  width: number
  onChange: (width: number) => void
  onToggle: () => void
}

export default function ResizeHandle({ side, width, onChange, onToggle }: Props) {
  const drag = useRef<{ x: number; width: number } | null>(null)

  const down = (e: PointerEvent<HTMLDivElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId)
    drag.current = { x: e.clientX, width }
    document.body.classList.add('is-resizing')
  }
  const move = (e: PointerEvent<HTMLDivElement>) => {
    if (!drag.current) return
    const dx = e.clientX - drag.current.x
    onChange(drag.current.width + (side === 'left' ? dx : -dx))
  }
  const up = () => {
    drag.current = null
    document.body.classList.remove('is-resizing')
  }

  return (
    <div
      className={`resize-handle resize-handle--${side}`}
      role="separator"
      aria-orientation="vertical"
      aria-label={`Resize ${side} panel (double-click to ${width > 0 ? 'collapse' : 'expand'})`}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={up}
      onDoubleClick={onToggle}
    />
  )
}
