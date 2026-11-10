import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { AgentEventKind, AgentJobState, type AgentJob, type AgentMode } from '../gen/c2/v1alpha/api_pb'
import { localTimes } from '../data/when'
import { modesFor, shownMode, type AgentLine, type AgentState } from '../lib/useAgent'
import Select from './Select'
import LimitsPopover, { type Bounds, type LimitKind } from './LimitsPopover'
import './AgentPanel.css'

interface Props {
  agent: AgentState
  /** Names in the picture, to make them links in what the agent says: name → id. */
  names: Map<string, string>
  onSelect: (id: string) => void
  /** Changes when the prompt should take the keyboard (the shortcut, or opening the panel). */
  focusKey: number
  /** The proposal pointed at, to brighten on the map; null when none. */
  onPoint: (proposalId: string | null) => void
  /** Brings a proposal's preview into view. */
  onFrame: (proposalId: string) => void
  /** What a job's limits can name: assets, teams and zones, by id. */
  options: LimitOptions
}

export interface LimitOptions {
  assets: { id: string; name: string }[]
  teams: { id: string; name: string }[]
  zones: { id: string; name: string }[]
}

// Made once: toLocaleTimeString builds a formatter on every call.
const CLOCK = new Intl.DateTimeFormat([], { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })
const clock = (ms: number) => CLOCK.format(ms)

/**
 * The agent's panel (AGENT_PLAN step 2): the operator's conversations, one line per step, and the
 * prompt at the foot. A question is the brightest line, the answer reads as text, the steps on the way
 * stay quiet underneath.
 */
export default function AgentPanel({ agent, names, onSelect, focusKey, onPoint, onFrame, options }: Props) {
  const [draft, setDraft] = useState('')
  const log = useRef<HTMLDivElement>(null)
  const prompt = useRef<HTMLInputElement>(null)
  const up = !!agent.presence?.up
  useEffect(() => prompt.current?.focus(), [focusKey])
  // Follow the conversation as it grows.
  useEffect(() => {
    log.current?.scrollTo({ top: log.current.scrollHeight })
  }, [agent.lines.length, agent.working])
  useEffect(() => {
    if (agent.answering) prompt.current?.focus()
  }, [agent.answering])

  // One group a conversation, the one heard from last at the foot: a job waking moves its own down.
  const conversations = useMemo(() => {
    const groups = new Map<string, AgentLine[]>()
    for (const line of agent.lines) {
      const id = line.conversationId
      const group = groups.get(id) ?? []
      groups.delete(id)
      groups.set(id, [...group, line])
    }
    return [...groups.values()]
  }, [agent.lines])
  const shown = useMemo(
    () => new Set(agent.lines.filter((l) => l.kind === AgentEventKind.PROPOSAL).map((l) => l.proposalId)),
    [agent.lines],
  )

  const linked = useMemo(() => linker(names, onSelect), [names, onSelect])

  return (
    <div className="agent">
      {agent.stopping !== null && (
        <div className="agent__stopping" role="alertdialog" aria-label="Stop">
          <span className="agent__stopping-text">{agent.stopping === '*' ? 'Stop all jobs. Their orders:' : 'Stop this job. Its orders:'}</span>
          <button className="agent__decide" onClick={() => agent.stop(false)}>
            Keep
          </button>
          <button className="agent__decide agent__decide--stop" onClick={() => agent.stop(true)}>
            Stop
          </button>
          <button className="agent__decide" onClick={() => agent.askStop(null)}>
            Cancel
          </button>
        </div>
      )}
      {agent.jobs.length > 0 && (
        <div className="agent__jobs">
          <div className="agent__jobs-head">Jobs</div>
          {agent.jobs.map((j) => (
            <Job
              key={j.conversationId}
              job={j}
              current={j.conversationId === agent.current}
              // A proposal already in the log is decided there; one from before the page opened, here.
              decideHere={j.state === AgentJobState.DECIDING && !shown.has(j.proposalId) && !agent.decided.has(j.proposalId)}
              onOpen={() => (agent.open(j.conversationId), prompt.current?.focus())}
              onDecide={(approve, note) => agent.decide(j, approve, note)}
              onPoint={onPoint}
              onFrame={onFrame}
              modes={modesFor(agent.presence)}
              mode={shownMode(agent.presence, j.mode)}
              onMode={(m) => agent.setJobMode(j.conversationId, m)}
              onLimits={(b) => agent.setJobLimits(j.conversationId, b)}
              options={options}
              onStop={() => agent.askStop(j.conversationId)}
              linked={linked}
            />
          ))}
        </div>
      )}
      <div className="agent__log" ref={log}>
        {!agent.lines.length && (
          <p className="sidebar__empty">{up ? 'Ask about the picture, or for an outcome.' : 'No agent serves this node.'}</p>
        )}
        {conversations.map((lines, i) => (
          <div className="agent__conv" key={i}>
            {lines.map((l, j) => (
              <Fragment key={j}>
                {l.kind === AgentEventKind.ASKED && (
                  <div className="agent__ask">
                    <span className="agent__ask-text">{l.text}</span>
                    <span className="agent__time">{clock(l.time)}</span>
                  </div>
                )}
                {l.kind === AgentEventKind.PROPOSAL && (
                  <Proposal
                    className="agent__proposal"
                    id={l.proposalId}
                    text={linked(l.text)}
                    open={!agent.decided.has(l.proposalId)}
                    drawn={l.changes.length > 0}
                    onDecide={(approve, note) => agent.decide(l, approve, note)}
                    onPoint={onPoint}
                    onFrame={onFrame}
                  />
                )}
                {l.kind === AgentEventKind.STEP && l.proposalId && <div className="agent__outcome">{linked(l.text)}</div>}
                {l.kind === AgentEventKind.STEP && !l.proposalId && <div className="agent__step">{plain(l.text)}</div>}
                {l.kind === AgentEventKind.NOTE && <div className="agent__note">{linked(l.text)}</div>}
                {l.kind === AgentEventKind.WAITING && <div className="agent__waiting">{linked(l.text)}</div>}
                {l.kind === AgentEventKind.QUESTION && <div className="agent__question">{linked(l.text)}</div>}
                {l.kind === AgentEventKind.ANSWER && <div className="agent__answer">{linked(l.text)}</div>}
                {l.kind === AgentEventKind.FAILED && <div className="agent__failed">{l.text}</div>}
              </Fragment>
            ))}
            {agent.working && lines[0].conversationId === agent.current && <div className="agent__working">Working</div>}
          </div>
        ))}
      </div>
      <form
        className="agent__prompt"
        onSubmit={(e) => {
          e.preventDefault()
          if (!draft.trim() || agent.working) return
          agent.ask(draft.trim())
          setDraft('')
        }}
      >
        <input
          ref={prompt}
          className="field agent__field"
          value={draft}
          disabled={!up}
          placeholder={!up ? 'No agent' : agent.answering ? 'Answer the agent' : 'Ask the agent'}
          aria-label="Ask the agent"
          spellCheck={false}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => e.key === 'Escape' && (e.currentTarget.blur(), setDraft(''))}
        />
        <kbd className="agent__key" title="Ctrl+K from anywhere">
          Ctrl K
        </kbd>
      </form>
    </div>
  )
}

const STATE: Record<number, string> = {
  [AgentJobState.WORKING]: 'Working',
  [AgentJobState.WAITING]: 'Waiting for',
  [AgentJobState.DECIDING]: 'Needs your approval:',
  [AgentJobState.ASKING]: 'Asks:',
}

/**
 * One job: what it is for (or what was asked), with its mode, since when and its stop; its limits once a
 * plan is approved; then where it has got to, one quiet line, with a decision it waits on inline.
 */
function Job({
  job,
  current,
  decideHere,
  onOpen,
  onDecide,
  onPoint,
  onFrame,
  modes,
  mode,
  onMode,
  onLimits,
  options,
  onStop,
  linked,
}: {
  job: AgentJob
  current: boolean
  decideHere: boolean
  onOpen: () => void
  onDecide: (approve: boolean, note?: string) => void
  onPoint: (proposalId: string | null) => void
  onFrame: (proposalId: string) => void
  modes: { value: string; label: string }[]
  mode: AgentMode
  onMode: (mode: AgentMode) => void
  onLimits: (b: Bounds) => void
  options: LimitOptions
  onStop: () => void
  linked: (text: string) => ReactNode
}) {
  const needsYou = job.state === AgentJobState.DECIDING || job.state === AgentJobState.ASKING
  const dot = needsYou ? 'you' : job.state === AgentJobState.WAITING ? 'waiting' : 'working'
  return (
    <div className={`agent__job${current ? ' agent__job--current' : ''}`}>
      <div className="agent__job-row">
        <span className={`agent__job-dot agent__job-dot--${dot}`} />
        <button className="agent__job-ask" onClick={onOpen} title={job.ask}>
          {job.purpose || job.ask}
        </button>
        {modes.length > 1 && (
          <Select
            className="agent-mode"
            title="What the agent may do in this job without asking"
            value={String(mode)}
            options={modes}
            onChange={(m) => onMode(Number(m))}
          />
        )}
        <span className="agent__time">{clock(Number(job.sinceMs))}</span>
        <button className="agent__job-stop" aria-label="Stop this job" title="Stop this job" onClick={onStop}>
          <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
            <path d="M1.5 1.5l5 5M6.5 1.5l-5 5" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
          </svg>
        </button>
      </div>
      <Limits bounds={job.bounds} onSet={onLimits} options={options} />
      {decideHere ? (
        <Proposal
          className="agent__job-state"
          id={job.proposalId}
          text={
            <>
              {STATE[job.state]} {linked(job.text)}
            </>
          }
          open
          drawn={job.changes.length > 0}
          onDecide={onDecide}
          onPoint={onPoint}
          onFrame={onFrame}
        />
      ) : (
        <div className="agent__job-state">
          <span className="agent__job-text">
            {STATE[job.state]} {job.text && linked(job.text)}
          </span>
        </div>
      )}
    </div>
  )
}

const NO_BOUNDS: Bounds & { given: number } = { assetIds: [], areaId: '', maxOrders: 0, untilMs: 0n, given: 0 }

/**
 * A job's limits as four cells, each a click from its own small menu (REWORK_PLAN 3.2): the assets it
 * may order, where its orders stay, how many, until when. One with no limit reads dim.
 */
function Limits({ bounds = NO_BOUNDS, onSet, options }: { bounds?: Bounds & { given: number }; onSet: (b: Bounds) => void; options: LimitOptions }) {
  const [open, setOpen] = useState<{ kind: LimitKind; x: number; y: number } | null>(null)
  const nameOf = (id: string) => [...options.teams, ...options.assets, ...options.zones].find((x) => x.id === id)?.name ?? id
  const until = Number(bounds.untilMs)
  const cells: { kind: LimitKind; text: string; set: boolean; title: string }[] = [
    { kind: 'assets', text: bounds.assetIds.length ? `Only ${bounds.assetIds.map(nameOf).join(', ')}` : 'Any asset', set: bounds.assetIds.length > 0, title: 'Which assets it may order' },
    { kind: 'area', text: bounds.areaId ? `in ${nameOf(bounds.areaId)}` : 'Anywhere', set: !!bounds.areaId, title: 'Where its orders stay' },
    {
      kind: 'orders',
      text: bounds.maxOrders ? `${bounds.given} of ${bounds.maxOrders} ${bounds.maxOrders === 1 ? 'order' : 'orders'}` : 'Any number',
      set: bounds.maxOrders > 0,
      title: 'How many orders it may give',
    },
    { kind: 'until', text: until ? `until ${clock(until)}` : 'No end', set: until > 0, title: 'Until when it may act' },
  ]
  return (
    <div className="agent__job-limits" role="group" aria-label="Limits">
      {cells.map((c, i) => (
        <Fragment key={c.kind}>
          {i > 0 && <span className="agent__limit-sep">·</span>}
          <button
            className={`agent__limit${c.set ? '' : ' agent__limit--none'}`}
            title={`${c.title}: click to change`}
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect()
              setOpen({ kind: c.kind, x: r.left, y: r.bottom + 2 })
            }}
          >
            {c.text}
          </button>
        </Fragment>
      ))}
      {open && (
        <LimitsPopover
          {...open}
          bounds={bounds}
          given={bounds.given}
          {...options}
          now={Date.now() / 1000}
          onSet={onSet}
          onClose={() => setOpen(null)}
        />
      )}
    </div>
  )
}

/**
 * A change the agent puts to the operator: its sentence, then Approve and Reject while it is open.
 * Pointing at it brightens its preview on the map, and a click on the sentence brings that into view.
 * Reject asks why, in place: Enter sends it (empty is fine), Esc leaves the proposal undecided.
 */
function Proposal({
  className,
  id,
  text,
  open,
  drawn,
  onDecide,
  onPoint,
  onFrame,
}: {
  className: string
  id: string
  text: ReactNode
  open: boolean
  /** It has something on the map to bring into view. */
  drawn: boolean
  onDecide: (approve: boolean, note?: string) => void
  onPoint: (proposalId: string | null) => void
  onFrame: (proposalId: string) => void
}) {
  const [why, setWhy] = useState<string | null>(null)
  useEffect(() => () => onPoint(null), [onPoint])
  return (
    <div className={className} onMouseEnter={() => open && onPoint(id)} onMouseLeave={() => onPoint(null)}>
      {drawn && open ? (
        <span
          className="agent__proposal-text agent__proposal-text--drawn"
          title="Show it on the map"
          // A name in it selects that thing instead.
          onClick={(e) => !(e.target as Element).closest('.agent__name') && onFrame(id)}
        >
          {text}
        </span>
      ) : (
        <span className="agent__proposal-text">{text}</span>
      )}
      {open && why === null && (
        <span className="agent__proposal-actions">
          <button className="agent__decide agent__decide--yes" onClick={() => onDecide(true)}>
            Approve
          </button>
          <button className="agent__decide" onClick={() => setWhy('')}>
            Reject
          </button>
        </span>
      )}
      {open && why !== null && (
        <form
          className="agent__why"
          onSubmit={(e) => {
            e.preventDefault()
            onDecide(false, why.trim())
            setWhy(null)
          }}
        >
          <input
            className="field agent__why-field"
            autoFocus
            value={why}
            placeholder="Why not? (optional)"
            aria-label="Why not"
            spellCheck={false}
            onChange={(e) => setWhy(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== 'Escape') return
              e.stopPropagation()
              setWhy(null)
            }}
          />
        </form>
      )}
    </div>
  )
}

/** A model asked for plain text may still mark it up: bold and headings are dropped, lists kept. UTC times read in the display's zone. */
const plain = (text: string) =>
  localTimes(
    text
      .replace(/\*\*(.+?)\*\*/g, '$1')
      .replace(/__(.+?)__/g, '$1')
      .replace(/^#{1,6}\s+/gm, ''),
  )

/** Turns the picture's names in a text into links that select them. Longest names first, whole words only. */
function linker(names: Map<string, string>, onSelect: (id: string) => void) {
  const keys = [...names.keys()].filter((k) => k.length > 1).sort((a, b) => b.length - a.length)
  if (!keys.length) return (text: string): ReactNode => plain(text)
  const escaped = keys.map((k) => k.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
  const pattern = new RegExp(`(?<![\\w-])(${escaped.join('|')})(?![\\w-])`, 'g')
  return (text: string): ReactNode =>
    plain(text).split(pattern).map((part, i) => {
      const id = i % 2 ? names.get(part) : undefined
      return id ? (
        <button key={i} className="agent__name" onClick={() => onSelect(id)}>
          {part}
        </button>
      ) : (
        part
      )
    })
}
