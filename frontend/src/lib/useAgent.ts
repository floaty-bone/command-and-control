import { useCallback, useEffect, useState } from 'react'
import { AgentEventKind, type AgentEvent, type AgentPresence } from '../gen/c2/v1alpha/api_pb'
import type { NodeClient } from './nodeClient'

export type AgentLine = Pick<AgentEvent, 'conversationId' | 'kind' | 'text' | 'tool' | 'proposalId'> & { time: number }

export interface AgentState {
  /** Whether an agent serves the node, and its model. */
  presence: AgentPresence | null
  /** Every step of this operator's conversations since the page opened, oldest first. */
  lines: AgentLine[]
  /** An ask is being worked on: asked, and not yet answered or failed. */
  working: boolean
  ask: (text: string) => void
  /** The next ask starts a new conversation, without what was said before. */
  fresh: () => void
  /** Approves or rejects one of the agent's proposals. */
  decide: (line: AgentLine, approve: boolean) => void
  /** Proposals already decided: a later line says how. */
  decided: Set<string>
}

const ENDS = [AgentEventKind.ANSWER, AgentEventKind.FAILED]

/** The operator's conversations with the node's agent (AGENT_PLAN step 2), through their node. */
export function useAgent(client: NodeClient | null): AgentState {
  const [presence, setPresence] = useState<AgentPresence | null>(null)
  const [lines, setLines] = useState<AgentLine[]>([])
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
    )
  }, [client])
  const ask = useCallback(
    (text: string) => {
      if (!client || !text.trim()) return
      client
        .request({ case: 'agentAsk', value: { conversationId, text } })
        .then(setConversationId)
        .catch((e: unknown) =>
          setLines((all) => [
            ...all,
            { conversationId, kind: AgentEventKind.FAILED, text: e instanceof Error ? e.message : 'The ask failed', tool: '', proposalId: '', time: Date.now() },
          ]),
        )
    },
    [client, conversationId],
  )
  const decide = useCallback(
    (line: AgentLine, approve: boolean) => {
      client
        ?.request({ case: 'agentDecide', value: { conversationId: line.conversationId, proposalId: line.proposalId, approve } })
        .catch(() => {})
    },
    [client],
  )
  const decided = new Set(lines.filter((l) => l.proposalId && l.kind !== AgentEventKind.PROPOSAL).map((l) => l.proposalId))
  const last = lines.at(-1)
  // Waiting on the operator's decision isn't the agent working.
  const working = !!last && !ENDS.includes(last.kind) && last.kind !== AgentEventKind.PROPOSAL
  return { presence, lines, working, ask, fresh: () => setConversationId(''), decide, decided }
}
