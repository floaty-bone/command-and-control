import { useEffect, useState } from 'react'
import type { Candidate } from '../gen/c2/v1alpha/api_pb'
import { TASK_TYPE } from '../proto/convert'
import type { TaskType } from '../data/tasks'
import type { NodeClient } from './nodeClient'

/** How often the answer is asked again while it is shown: the assets move. */
const REFRESH_MS = 2_000

/**
 * The assets the node says could take this order on this track, nearest first: only those that can,
 * offline and busy ones included (an order waits for a silent asset, and replaces a busy one's).
 */
export function useWhoCan(client: NodeClient | null, type: TaskType, trackId: string | null): Candidate[] {
  const key = client && trackId ? `${type}:${trackId}` : ''
  const [answer, setAnswer] = useState<{ key: string; list: Candidate[] }>({ key: '', list: [] })
  useEffect(() => {
    if (!client || !trackId) return
    let live = true
    const ask = () =>
      client
        .whoCan({ taskType: TASK_TYPE.to(type), trackId })
        .then((all) => all.filter((c) => !c.why), () => [])
        .then((list) => live && setAnswer({ key: `${type}:${trackId}`, list }))
    ask()
    const timer = setInterval(ask, REFRESH_MS)
    return () => {
      live = false
      clearInterval(timer)
    }
  }, [client, type, trackId])
  // An answer about another track is no answer about this one.
  return answer.key === key ? answer.list : []
}
