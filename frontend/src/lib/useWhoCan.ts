import { useEffect, useState } from 'react'
import type { Candidate } from '../gen/c2/v1alpha/api_pb'
import { TASK_TYPE } from '../proto/convert'
import type { TaskType } from '../data/tasks'
import type { NodeClient } from './nodeClient'

/** How often the quick answer (nearest first, in a straight line) is asked again while it is shown: the assets move. */
const REFRESH_MS = 2_000

/** How often the bids are asked for again (FLEET_PLAN step 1): each one plans a route on its asset's node. */
const PRICED_MS = 30_000

/**
 * The assets the node says could take this order on this track: only those that can, offline and busy ones included
 * (an order waits for a silent asset, and replaces a busy one's). Nearest first at once; then, once each asset's node
 * has priced it (FLEET_PLAN step 1), best bid first, with each one's bid.
 */
export function useWhoCan(client: NodeClient | null, type: TaskType, trackId: string | null): Candidate[] {
  const key = client && trackId ? `${type}:${trackId}` : ''
  const [quick, setQuick] = useState<{ key: string; list: Candidate[] }>({ key: '', list: [] })
  const [priced, setPriced] = useState<{ key: string; list: Candidate[] }>({ key: '', list: [] })
  useEffect(() => {
    if (!client || !trackId) return
    let live = true
    const k = `${type}:${trackId}`
    const ask = () =>
      client
        .whoCan({ taskType: TASK_TYPE.to(type), trackId })
        .then((all) => all.filter((c) => !c.why), () => [])
        .then((list) => live && setQuick({ key: k, list }))
    const price = () =>
      client
        .whoCan({ taskType: TASK_TYPE.to(type), trackId, priced: true })
        .then((all) => all.filter((c) => !c.why), () => null)
        .then((list) => live && list && setPriced({ key: k, list }))
    ask()
    price()
    const timer = setInterval(ask, REFRESH_MS)
    const pricer = setInterval(price, PRICED_MS)
    return () => {
      live = false
      clearInterval(timer)
      clearInterval(pricer)
    }
  }, [client, type, trackId])
  // An answer about another track is no answer about this one.
  if (quick.key !== key) return []
  if (priced.key !== key) return quick.list
  // Best bid first; one that can now but wasn't priced yet goes after, nearest first.
  const ids = new Set(priced.list.map((c) => c.assetId))
  const able = new Set(quick.list.map((c) => c.assetId))
  return [...priced.list.filter((c) => able.has(c.assetId)), ...quick.list.filter((c) => !ids.has(c.assetId))]
}
