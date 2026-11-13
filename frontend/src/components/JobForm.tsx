import { useEffect, useRef, useState } from 'react'
import { AgentAuthority, type AgentPresence } from '../gen/c2/v1alpha/api_pb'
import type { TaskSpec } from '../data/tasks'
import Select from './Select'
import './JobForm.css'

interface Props {
  assetId: string
  /** The agent on the asset's node, whose authority sets the modes offered. */
  agent: AgentPresence
  zones: { id: string; name: string }[]
  /** Gives the job; resolves once the node has taken it, or rejects with why not. */
  onGive: (spec: Extract<TaskSpec, { type: 'job' }>, untilMs: number) => Promise<unknown>
  onClose: () => void
}

const OWN = 'own'
const EACH = 'each'
const HOME = 'home'
const HOLD = 'hold'

/**
 * A job for the asset's own agent (NODE_AGENT_PLAN step 4), written in place in the inspector: what it is for,
 * then its limits on one line (the zone its orders stay in, for how long, how many orders), then how much the agent
 * may do without asking and, for a job with an end, what the asset does then (step 5). Enter gives it, Escape
 * closes it.
 */
export default function JobForm({ assetId, agent, zones, onGive, onClose }: Props) {
  const intent = useRef<HTMLInputElement>(null)
  const [text, setText] = useState('')
  const [area, setArea] = useState('')
  const [minutes, setMinutes] = useState('30')
  const [orders, setOrders] = useState('')
  const [end, setEnd] = useState(HOME)
  const act = agent.authority === AgentAuthority.ACT
  const [mode, setMode] = useState(act ? OWN : EACH)
  const [why, setWhy] = useState('')
  const [giving, setGiving] = useState(false)
  useEffect(() => intent.current?.focus(), [])

  const mins = Number(minutes)
  const cap = Number(orders)
  const problem = !text.trim()
    ? ''
    : minutes && !(mins > 0)
      ? 'Minutes: a number above 0'
      : orders && !(Number.isInteger(cap) && cap > 0)
        ? 'Orders: a whole number above 0'
        : ''
  const give = () => {
    if (!text.trim() || problem || giving) return
    const untilMs = minutes ? Date.now() + mins * 60_000 : 0
    setGiving(true)
    onGive(
      { type: 'job', intent: text.trim(), assetIds: [assetId], areaId: area, maxOrders: orders ? cap : 0, untilMs, onItsOwn: mode === OWN, holdAtEnd: end === HOLD },
      untilMs,
    )
      .then(onClose)
      .catch((e: unknown) => setWhy(e instanceof Error ? e.message : 'Not given'))
      .finally(() => setGiving(false))
  }

  return (
    <div
      className="job-form"
      onKeyDown={(e) => {
        if (e.key === 'Escape') onClose()
        if (e.key === 'Enter') give()
      }}
    >
      <input ref={intent} className="field job-form__intent" placeholder="What the job is for" value={text} onChange={(e) => (setText(e.target.value), setWhy(''))} />
      <div className="job-form__limits">
        <Select
          className="job-form__area"
          title="The zone its orders stay in"
          value={area}
          options={[{ value: '', label: 'Anywhere' }, ...zones.map((z) => ({ value: z.id, label: `In ${z.name}` }))]}
          onChange={setArea}
        />
        <label className="job-form__num" title="How long the job runs; empty for until stopped">
          <input className="field" inputMode="numeric" value={minutes} placeholder="—" onChange={(e) => setMinutes(e.target.value.trim())} />
          min
        </label>
        <label className="job-form__num" title="The most orders it may give; empty for no limit">
          <input className="field" inputMode="numeric" value={orders} placeholder="—" onChange={(e) => setOrders(e.target.value.trim())} />
          orders
        </label>
      </div>
      <div className="job-form__limits">
        {act ? (
          <Select
            className="job-form__mode"
            title="What its agent may do without asking"
            value={mode}
            options={[
              { value: OWN, label: 'On its own' },
              { value: EACH, label: 'Ask each' },
            ]}
            onChange={setMode}
          />
        ) : (
          <span className="job-form__mode-text">Ask each</span>
        )}
        {minutes && (
          <Select
            className="job-form__end"
            title="What the asset does when the time is up"
            value={end}
            options={[
              { value: HOME, label: 'Then home' },
              { value: HOLD, label: 'Then hold' },
            ]}
            onChange={setEnd}
          />
        )}
      </div>
      <div className="job-form__foot">
        <span className="job-form__why">{why || problem}</span>
        <button className="btn prop-button" onClick={onClose}>
          Cancel
        </button>
        <button className="btn prop-button prop-button--primary" disabled={!text.trim() || !!problem || giving} onClick={give}>
          {giving ? <span className="busy">Giving…</span> : 'Give'}
        </button>
      </div>
    </div>
  )
}
