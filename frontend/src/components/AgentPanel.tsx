import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { AgentEventKind, AgentJobState, type AgentJob } from '../gen/c2/v1alpha/api_pb'
import type { AgentLine, AgentState } from '../lib/useAgent'
import './AgentPanel.css'

interface Props {
  agent: AgentState
  /** Names in the picture, to make them links in what the agent says: name → id. */
  names: Map<string, string>
  onSelect: (id: string) => void
  /** Changes when the prompt should take the keyboard (the shortcut, or opening the panel). */
  focusKey: number
}

const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })

/**
 * The agent's panel (AGENT_PLAN step 2): the operator's conversations, one line per step, and the
 * prompt at the foot. A question is the brightest line, the answer reads as text, the steps on the way
 * stay quiet underneath.
 */
export default function AgentPanel({ agent, names, onSelect, focusKey }: Props) {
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
              onDecide={(approve) => agent.decide(j, approve)}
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
                  <div className="agent__proposal">
                    <span className="agent__proposal-text">{linked(l.text)}</span>
                    {!agent.decided.has(l.proposalId) && (
                      <span className="agent__proposal-actions">
                        <button className="agent__decide agent__decide--yes" onClick={() => agent.decide(l, true)}>
                          Approve
                        </button>
                        <button className="agent__decide" onClick={() => agent.decide(l, false)}>
                          Reject
                        </button>
                      </span>
                    )}
                  </div>
                )}
                {l.kind === AgentEventKind.STEP && l.proposalId && <div className="agent__outcome">{l.text}</div>}
                {l.kind === AgentEventKind.STEP && !l.proposalId && <div className="agent__step">{l.text}</div>}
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

/** One job: what was asked, then where it has got to, one quiet line; a decision it waits on, inline. */
function Job({
  job,
  current,
  decideHere,
  onOpen,
  onDecide,
  linked,
}: {
  job: AgentJob
  current: boolean
  decideHere: boolean
  onOpen: () => void
  onDecide: (approve: boolean) => void
  linked: (text: string) => ReactNode
}) {
  const needsYou = job.state === AgentJobState.DECIDING || job.state === AgentJobState.ASKING
  const dot = needsYou ? 'you' : job.state === AgentJobState.WAITING ? 'waiting' : 'working'
  return (
    <div className={`agent__job${current ? ' agent__job--current' : ''}`}>
      <button className="agent__job-row" onClick={onOpen} title="Speak to this job">
        <span className={`agent__job-dot agent__job-dot--${dot}`} />
        <span className="agent__job-ask">{job.ask}</span>
        <span className="agent__time">{clock(Number(job.sinceMs))}</span>
      </button>
      <div className="agent__job-state">
        <span className="agent__job-text">
          {STATE[job.state]} {job.text && linked(job.text)}
        </span>
        {decideHere && (
          <span className="agent__proposal-actions">
            <button className="agent__decide agent__decide--yes" onClick={() => onDecide(true)}>
              Approve
            </button>
            <button className="agent__decide" onClick={() => onDecide(false)}>
              Reject
            </button>
          </span>
        )}
      </div>
    </div>
  )
}

/** A model asked for plain text may still mark it up: bold and headings are dropped, lists kept. */
const plain = (text: string) =>
  text
    .replace(/\*\*(.+?)\*\*/g, '$1')
    .replace(/__(.+?)__/g, '$1')
    .replace(/^#{1,6}\s+/gm, '')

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
