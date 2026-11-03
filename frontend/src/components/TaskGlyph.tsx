import type { TaskType } from '../data/tasks'

// One simple outline per order, drawn on a 14px grid like ZoneGlyph, so the New Task menu reads
// by shape as well as by name.
const SHAPE: Record<TaskType, React.ReactNode> = {
  moveTo: <path d="M2.5 7h8M7.5 3.5L11 7l-3.5 3.5" />,
  orbit: <path d="M7 2.5a4.5 4.5 0 1 1-4.5 4.5M2.5 4.5V7H5" />,
  investigate: <path d="M6 2.5a3.5 3.5 0 1 1 0 7a3.5 3.5 0 0 1 0-7zM8.6 8.6L11.5 11.5" />,
  search: <path d="M2.5 3.5h9v3.5h-9v3.5h9" />,
  engage: <path d="M7 2.5v3M7 8.5v3M2.5 7h3M8.5 7h3M7 5.6a1.4 1.4 0 1 1 0 2.8a1.4 1.4 0 0 1 0-2.8z" />,
  hold: <path d="M5 3v8M9 3v8" />,
  returnToBase: <path d="M2 7l5-4.5L12 7M3.75 6v5h6.5V6" />,
  // The agent's prompt, as on the rail: a job is the asset's agent's to carry out.
  job: <path d="M2.5 4 6 7 2.5 10M7.5 10.5h4" />,
}

export default function TaskGlyph({ type }: { type: TaskType }) {
  return (
    <svg className="task-glyph" viewBox="0 0 14 14" aria-hidden="true">
      {SHAPE[type]}
    </svg>
  )
}
