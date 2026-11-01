import { useCallback, useEffect, useState } from 'react'
import { AgentEventKind, AgentJobState, type AgentEvent, type AgentJob, type AgentPresence } from '../gen/c2/v1alpha/api_pb'
import type { NodeClient } from './nodeClient'

export type AgentLine = Pick<AgentEvent, 'conversationId' | 'kind' | 'text' | 'tool' | 'proposalId'> & { time: number }

export interface AgentState {
  /** Whether an agent serves the node, and its model. */
  presence: AgentPresence | null
  /** Every step of this operator's conversations since the page opened, oldest first. */
  lines: AgentLine[]
  /** This operator's jobs: asks the agent is still carrying out, as it last said, even from before the page opened. */
  jobs: AgentJob[]
  /** An ask is being worked on in the conversation the prompt speaks to, and the agent isn't waiting on anything. */
  working: boolean
  /** The conversation the prompt speaks to; empty before the first ask and after `fresh`. */
  current: string
  /** The prompt answers a question the agent asked. */
  answering: boolean
  ask: (text: string) => void
  /** The next ask starts a new conversation, without what was said before. */
  fresh: () => void
  /** The prompt speaks to this conversation next: to answer a job's question. */
  open: (conversationId: string) => void
  /** Approves or rejects one of the agent's proposals. */
  decide: (proposal: { conversationId: string; proposalId: string }, approve: boolean) => void
  /** Proposals already decided: a later line says how. */
  decided: Set<string>
}

const ENDS = [AgentEventKind.ANSWER, AgentEventKind.FAILED]
/** Where the agent waits on something other than its own thinking. */
const IDLE = [AgentEventKind.PROPOSAL, AgentEventKind.WAITING, AgentEventKind.QUESTION]

/** The operator's conversations with the node's agent (AGENT_PLAN steps 2–4), through their node. */
export function useAgent(client: NodeClient | null): AgentState {
  const [presence, setPresence] = useState<AgentPresence | null>(null)
  const [lines, setLines] = useState<AgentLine[]>([])
  const [jobs, setJobs] = useState<AgentJob[]>([])
  const [conversationId, setConversationId] = useState('')
  useEffect(() => {
    if (!client) return
    return client.listenAgent(
      (e) =>
        setLines((all) => [
          ...all,
          { conversationId: e.conversationId, kind: e.kind, text: e.text, tool: e.tool, proposalId: e.proposalId, time: Number(e.timeMs) },
        ]),
      setPresence,
      (j) => setJobs(j?.jobs ?? []),
    )
  }, [client])
  const job = jobs.find((j) => j.conversationId === conversationId)
  const answering = job?.state === AgentJobState.ASKING
  const ask = useCallback(
    (text: string) => {
      if (!client || !text.trim()) return
      // A conversation busy with a job takes only the answer to its question: anything else starts a new one.
      const to = job && !answering ? '' : conversationId
      client
        .request({ case: 'agentAsk', value: { conversationId: to, text } })
        .then(setConversationId)
        .catch((e: unknown) =>
          setLines((all) => [
            ...all,
            { conversationId: to, kind: AgentEventKind.FAILED, text: e instanceof Error ? e.message : 'The ask failed', tool: '', proposalId: '', time: Date.now() },
          ]),
        )
    },
    [client, conversationId, job, answering],
  )
  const decide = useCallback(
    (p: { conversationId: string; proposalId: string }, approve: boolean) => {
      client?.request({ case: 'agentDecide', value: { conversationId: p.conversationId, proposalId: p.proposalId, approve } }).catch(() => {})
    },
    [client],
  )
  const decided = new Set(lines.filter((l) => l.proposalId && l.kind !== AgentEventKind.PROPOSAL).map((l) => l.proposalId))
  const last = lines.findLast((l) => l.conversationId === conversationId)
  const working = !!last && !ENDS.includes(last.kind) && !IDLE.includes(last.kind)
  return { presence, lines, jobs, working, current: conversationId, answering, ask, fresh: () => setConversationId(''), open: setConversationId, decide, decided }
}
