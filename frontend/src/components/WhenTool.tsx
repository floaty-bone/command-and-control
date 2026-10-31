import { useRef, useState } from 'react'
import { NOW, span, whenLabel, type When } from '../data/tasks'
import ContextMenu, { type MenuItem } from './ContextMenu'

const STARTS = [0, 60, 120, 300, 900, 1800, 3600]
const RUNS = [0, 300, 900, 1800, 3600]


/**
 * When the next order goes: now, or later, and for how long. A small tool in the Orders header, lit
 * while set to anything but now; the order given next takes it, and it goes back to now.
 */
export default function WhenTool({ when, onChange }: { when: When; onChange: (w: When) => void }) {
  const button = useRef<HTMLButtonElement>(null)
  const [at, setAt] = useState<{ x: number; y: number } | null>(null)
  const items: MenuItem[] = [
    { heading: 'Start' },
    ...STARTS.map((s) => ({ label: s ? `In ${span(s)}` : 'Now', checked: when.startIn === s, onSelect: () => onChange({ ...when, startIn: s }) })),
    { separator: true },
    { heading: 'Run for' },
    ...RUNS.map((s) => ({ label: s ? span(s) : 'Until done', checked: when.runFor === s, onSelect: () => onChange({ ...when, runFor: s }) })),
    ...(when.startIn || when.runFor ? [{ separator: true } as MenuItem, { label: 'Reset', onSelect: () => onChange(NOW) }] : []),
  ]
  const set = when.startIn > 0 || when.runFor > 0
  return (
    <>
      <button
        ref={button}
        className={`btn prop-button when${set ? ' when--set' : ''}`}
        title="When the next order starts, and how long it runs"
        aria-haspopup="menu"
        onClick={(e) => {
          e.stopPropagation()
          const r = button.current!.getBoundingClientRect()
          setAt({ x: r.left, y: r.bottom + 2 })
        }}
      >
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <circle cx="5" cy="5" r="4" fill="none" stroke="currentColor" strokeWidth="1" />
          <path d="M5 2.6V5l1.6 1.2" fill="none" stroke="currentColor" strokeWidth="1" />
        </svg>
        {whenLabel(when)}
      </button>
      {at && <ContextMenu x={at.x} y={at.y} items={items} onClose={() => setAt(null)} />}
    </>
  )
}
