import { useCallback, useEffect, useState } from 'react'
import { AgentEventKind, type AgentEvent, type AgentPresence } from '../gen/c2/v1alpha/api_pb'
import type { NodeClient } from './nodeClient'

export type AgentLine = Pick<AgentEvent, 'conversationId' | 'kind' | 'text' | 'tool'> & { time: number }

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
      (e) => setLines((all) => [...all, { conversationId: e.conversationId, kind: e.kind, text: e.text, tool: e.tool, time: Number(e.timeMs) }]),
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
            { conversationId, kind: AgentEventKind.FAILED, text: e instanceof Error ? e.message : 'The ask failed', tool: '', time: Date.now() },
          ]),
        )
    },
    [client, conversationId],
  )
  const last = lines.at(-1)
  const working = !!last && !ENDS.includes(last.kind)
  return { presence, lines, working, ask, fresh: () => setConversationId('') }
}
