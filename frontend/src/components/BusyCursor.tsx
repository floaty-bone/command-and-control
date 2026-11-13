import { useEffect, useRef } from 'react'
import { useBusy } from '../lib/busy'
import './BusyCursor.css'

/** A small ring beside the pointer while anything is loading: weather, tiles, layers, answers from the node. */
export default function BusyCursor() {
  const on = useBusy()
  const el = useRef<HTMLSpanElement>(null)
  useEffect(() => {
    const move = (e: PointerEvent) => {
      if (el.current) el.current.style.transform = `translate(${e.clientX + 14}px, ${e.clientY + 14}px)`
    }
    window.addEventListener('pointermove', move, { passive: true })
    return () => window.removeEventListener('pointermove', move)
  }, [])
  return <span ref={el} className={`busy-cursor${on ? ' busy-cursor--on' : ''}`} role="status" aria-label="Loading" aria-hidden={!on} />
}
