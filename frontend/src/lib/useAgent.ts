import { useCallback, useEffect, useMemo, useState } from 'react'
import type { ClientMessage } from '../gen/c2/v1alpha/api_pb'
import {
  AgentAuthority,
  AgentEventKind,
  AgentJobState,
  AgentMode,
  type AgentEvent,
  type AgentJob,
  type AgentPresence,
} from '../gen/c2/v1alpha/api_pb'
import type { NodeClient } from './nodeClient'
import type { Bounds } from '../components/LimitsPopover'

export type AgentLine = Pick<AgentEvent, 'conversationId' | 'kind' | 'text' | 'tool' | 'proposalId' | 'changes' | 'nodeId'> & { time: number }

/** A proposal waiting for this operator, with the requests it would send, to draw on the map. */
export interface Pending {
  conversationId: string
  proposalId: string
  changes: ClientMessage[]
}

export interface AgentState {
  /** The agent the panel talks to: whether it serves its node, and its model. */
  presence: AgentPresence | null
  /** Every agent this operator can reach, their own node's first (NODE_AGENT_PLAN step 2). */
  agents: AgentPresence[]
  /** The node whose agent the panel talks to. */
  target: string
  /** Talks to another node's agent: its own conversations and jobs. */
  setTarget: (nodeId: string) => void
  /** Every step of this operator's conversations with the agent talked to since the page opened, oldest first. */
  lines: AgentLine[]
  /** This operator's jobs: asks the agent is still carrying out, as it last said, even from before the page opened. */
  jobs: AgentJob[]
  /** An ask is being worked on in the conversation the prompt speaks to, and the agent isn't waiting on anything. */
  working: boolean
  /** The conversation the prompt speaks to; empty before the first ask and after `fresh`. */
  current: string
  /** The prompt answers a question the agent asked. */
  answering: boolean
  /** How much the agent may do without asking, for the jobs the next asks start. */
  mode: AgentMode
  setMode: (mode: AgentMode) => void
  ask: (text: string) => void
  /** The next ask starts a new conversation, without what was said before. */
  fresh: () => void
  /** The prompt speaks to this conversation next: to answer a job's question, or speak to one that waits. */
  open: (conversationId: string) => void
  /** Approves or rejects one of the agent's proposals; a rejection may say why. */
  decide: (proposal: { conversationId: string; proposalId: string }, approve: boolean, note?: string) => void
  /** Proposals already decided: a later line says how. */
  decided: Set<string>
  /** Proposals still waiting for a decision, from the log or from a job that has waited since before the page opened. */
  pending: Pending[]
  /** Changes a running job's mode. */
  setJobMode: (conversationId: string, mode: AgentMode) => void
  /** Sets a running job's limits, all of them; empty or zero is no limit of that kind. */
  setJobLimits: (conversationId: string, limits: Bounds) => void
  /** The stop waiting for the operator to say what becomes of the orders: a job's id, or '*' for all of them. */
  stopping: string | null
  askStop: (conversationId: string | null) => void
  /** Ends the job being stopped (or all), keeping or stopping its orders. */
  stop: (stopOrders: boolean) => void
}

const ENDS = [AgentEventKind.ANSWER, AgentEventKind.FAILED]
/** Where the agent waits on something other than its own thinking. */
const IDLE = [AgentEventKind.PROPOSAL, AgentEventKind.WAITING, AgentEventKind.QUESTION]
/** A job in these states listens to the operator: what they say goes to it, not to a new conversation. */
const LISTENING = [AgentJobState.WAITING, AgentJobState.ASKING]
const MODE_KEY = 'agent.mode'

/** The modes as the operator picks them: how much the agent may do in a job without asking. */
export const MODES = [
  { value: String(AgentMode.EACH), label: 'Ask each' },
  { value: String(AgentMode.PLAN), label: 'Plan' },
  { value: String(AgentMode.OWN), label: 'On its own' },
]

/**
 * The modes the agent's qualification allows (AGENT_PLAN step 6): every one for a model qualified to act,
 * only Ask each for one qualified to propose, none for one that only looks.
 */
export const modesFor = (presence: AgentPresence | null) =>
  presence?.authority === AgentAuthority.ACT ? MODES : presence?.authority === AgentAuthority.PROPOSE ? MODES.slice(0, 1) : []

const AUTHORITY: Record<number, string> = { [AgentAuthority.LOOK]: 'Look', [AgentAuthority.PROPOSE]: 'Propose', [AgentAuthority.ACT]: 'Act' }

/** An agent as the operator picks it: its node, its model and what it may do, "asset-2 · qwen3.5:4b · Look". */
export const agentLabel = (p: AgentPresence) =>
  [p.nodeId, p.up ? p.model : 'none', p.up ? AUTHORITY[p.authority] : ''].filter(Boolean).join(' · ')

/** The mode shown for a job or an ask: below acting, every change is put to the operator. */
export const shownMode = (presence: AgentPresence | null, mode: AgentMode) =>
  presence?.authority === AgentAuthority.ACT ? mode : AgentMode.EACH

const savedMode = () => {
  try {
    const m = Number(localStorage.getItem(MODE_KEY))
    return m === AgentMode.EACH || m === AgentMode.OWN ? m : AgentMode.PLAN
  } catch {
    return AgentMode.PLAN
  }
}

/**
 * The operator's conversations with an agent (AGENT_PLAN steps 2–5), through their node: their own node's, or
 * another node's the mesh reaches (NODE_AGENT_PLAN step 2).
 */
export function useAgent(client: NodeClient | null): AgentState {
  const [agents, setAgents] = useState<AgentPresence[]>([])
  const [jobsByNode, setJobsByNode] = useState<Map<string, AgentJob[]>>(new Map())
  const [allLines, setLines] = useState<AgentLine[]>([])
  const [chosen, setChosen] = useState('')
  const [conversationId, setConversationId] = useState('')
  const [mode, setModeState] = useState<AgentMode>(savedMode)
  const [stopping, setStopping] = useState<string | null>(null)
  useEffect(() => {
    if (!client) return
    const refresh = () => {
      setAgents([...client.agents.values()])
      setJobsByNode(new Map([...client.agentJobsByNode].map(([node, j]) => [node, j.jobs])))
    }
    const unlisten = client.listenAgents(refresh)
    const stop = client.listenAgent(
      (e) =>
        setLines((all) => [
          ...all,
          {
            conversationId: e.conversationId,
            kind: e.kind,
            text: e.text,
            tool: e.tool,
            proposalId: e.proposalId,
            changes: e.changes,
            nodeId: e.nodeId || client.nodeId,
            time: Number(e.timeMs),
          },
        ]),
      () => {},
    )
    return () => {
      stop()
      unlisten()
    }
  }, [client])
  // The agent chosen while it can be reached; else the operator's own node's.
  const target = agents.some((a) => a.nodeId === chosen) ? chosen : (agents[0]?.nodeId ?? '')
  const presence = agents.find((a) => a.nodeId === target) ?? null
  const lines = useMemo(() => allLines.filter((l) => l.nodeId === target), [allLines, target])
  const jobs = useMemo(() => jobsByNode.get(target) ?? [], [jobsByNode, target])
  const setTarget = useCallback((nodeId: string) => {
    setChosen(nodeId)
    setConversationId('')
  }, [])
  const job = jobs.find((j) => j.conversationId === conversationId)
  const answering = job?.state === AgentJobState.ASKING
  const ask = useCallback(
    (text: string) => {
      if (!client || !text.trim()) return
      // A conversation busy with a job takes only words it is listening for: anything else starts a new one.
      const to = job && !LISTENING.includes(job.state) ? '' : conversationId
      client
        .request({ case: 'agentAsk', value: { conversationId: to, text, mode, nodeId: target } })
        .then(setConversationId)
        .catch((e: unknown) =>
          setLines((all) => [
            ...all,
            {
              conversationId: to,
              kind: AgentEventKind.FAILED,
              text: e instanceof Error ? e.message : 'The ask failed',
              tool: '',
              proposalId: '',
              changes: [],
              nodeId: target,
              time: Date.now(),
            },
          ]),
        )
    },
    [client, conversationId, job, mode, target],
  )
  const decide = useCallback(
    (p: { conversationId: string; proposalId: string }, approve: boolean, note = '') => {
      client?.request({ case: 'agentDecide', value: { conversationId: p.conversationId, proposalId: p.proposalId, approve, note, nodeId: target } }).catch(() => {})
    },
    [client, target],
  )
  const setMode = useCallback((m: AgentMode) => {
    setModeState(m)
    try {
      localStorage.setItem(MODE_KEY, String(m))
    } catch {
      // Remembering it is a convenience only.
    }
  }, [])
  const setJobMode = useCallback(
    (id: string, m: AgentMode) => {
      client?.request({ case: 'agentSteer', value: { conversationId: id, mode: m, nodeId: target } }).catch(() => {})
    },
    [client, target],
  )
  const setJobLimits = useCallback(
    (id: string, limits: Bounds) => {
      client?.request({ case: 'agentSteer', value: { conversationId: id, limits, nodeId: target } }).catch(() => {})
    },
    [client, target],
  )
  const stop = useCallback(
    (stopOrders: boolean) => {
      if (stopping === null) return
      const id = stopping === '*' ? '' : stopping
      client?.request({ case: 'agentSteer', value: { conversationId: id, stop: true, stopOrders, nodeId: target } }).catch(() => {})
      setStopping(null)
    },
    [client, stopping, target],
  )
  const decided = useMemo(
    () => new Set(lines.filter((l) => l.proposalId && l.kind !== AgentEventKind.PROPOSAL).map((l) => l.proposalId)),
    [lines],
  )
  const pending = useMemo(() => {
    const open = new Map<string, Pending>()
    for (const l of lines) if (l.kind === AgentEventKind.PROPOSAL && !decided.has(l.proposalId)) open.set(l.proposalId, l)
    for (const j of jobs) if (j.state === AgentJobState.DECIDING && !decided.has(j.proposalId) && !open.has(j.proposalId)) open.set(j.proposalId, j)
    // A job that has moved on has left its proposal behind, whatever the log missed.
    const live = new Set(jobs.filter((j) => j.state === AgentJobState.DECIDING).map((j) => j.proposalId))
    return [...open.values()].filter((p) => live.has(p.proposalId) || !jobs.some((j) => j.conversationId === p.conversationId))
  }, [lines, jobs, decided])
  const last = lines.findLast((l) => l.conversationId === conversationId)
  // A job says what it is doing; without one, the last line does.
  const working = job ? job.state === AgentJobState.WORKING : !!last && !ENDS.includes(last.kind) && !IDLE.includes(last.kind)
  return {
    presence,
    agents,
    target,
    setTarget,
    lines,
    jobs,
    working,
    current: conversationId,
    answering,
    mode,
    setMode,
    ask,
    fresh: () => setConversationId(''),
    open: setConversationId,
    decide,
    decided,
    pending,
    setJobMode,
    setJobLimits,
    stopping: jobs.length ? stopping : null,
    askStop: setStopping,
    stop,
  }
}
