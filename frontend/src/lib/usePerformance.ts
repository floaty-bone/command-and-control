import { useEffect, useState } from 'react'
import type { Performance } from '../gen/c2/v1alpha/api_pb'
import type { NodeClient } from './nodeClient'

/** How often the selected asset's Performance section is asked again: its mass and fuel change as it flies. */
const EVERY_MS = 10_000

/**
 * The selected asset's performance model as its node works it out now (ROUTE_PLANNING_PLAN step 2.1): null until
 * the node answers, and for an asset with no model (a ground robot).
 */
export function usePerformance(client: NodeClient | null, assetId: string | null, offline: boolean): Performance | null {
  const [perf, setPerf] = useState<{ id: string; p: Performance } | null>(null)
  const [tick, setTick] = useState(0)
  useEffect(() => {
    if (!client || !assetId || offline) return
    let gone = false
    client
      .query({ body: { case: 'performance', value: { assetId } } })
      .then((r) => !gone && setPerf(r.performance ? { id: assetId, p: r.performance } : null))
      .catch(() => !gone && setPerf(null))
    const again = setTimeout(() => setTick((n) => n + 1), EVERY_MS)
    return () => {
      gone = true
      clearTimeout(again)
    }
  }, [client, assetId, offline, tick])
  return perf && perf.id === assetId ? perf.p : null
}
