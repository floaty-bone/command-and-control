import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { AgentEventKind } from '../gen/c2/v1alpha/api_pb'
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

  const conversations = useMemo(() => {
    const groups: AgentLine[][] = []
    for (const line of agent.lines) {
      const last = groups.at(-1)
      if (last && last[0].conversationId === line.conversationId) last.push(line)
      else groups.push([line])
    }
    return groups
  }, [agent.lines])

  const linked = useMemo(() => linker(names, onSelect), [names, onSelect])

  return (
    <div className="agent">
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
                {l.kind === AgentEventKind.ANSWER && <div className="agent__answer">{linked(l.text)}</div>}
                {l.kind === AgentEventKind.FAILED && <div className="agent__failed">{l.text}</div>}
              </Fragment>
            ))}
            {agent.working && i === conversations.length - 1 && <div className="agent__working">Working</div>}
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
          placeholder={up ? 'Ask the agent' : 'No agent'}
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
