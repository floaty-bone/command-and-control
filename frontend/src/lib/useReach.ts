import { useEffect, useState } from 'react'
import type { Reach } from '../gen/c2/v1alpha/api_pb'
import type { NodeClient } from './nodeClient'

/** How often the selected asset's reach is asked again: its fuel, the wind and the sites change as it flies. */
const EVERY_MS = 30_000

/** What the reach is asked for: the asset, the height it plans to fly at, where it is and what it has left. */
export interface ReachFor {
  assetId: string
  altM: number
  lat: number
  lon: number
  /** Percent of fuel or charge left. */
  left: number
}

/**
 * The selected asset's reach through the wind and its divert table, from its node (ROUTE_PLANNING_PLAN step 3.3).
 * Asked again when it moves about a kilometre, climbs 25 m, uses 1% or every 30 s; the last answer stands while the
 * next is asked for the same asset. Null until the node answers.
 */
export function useReach(client: NodeClient | null, of: ReachFor | null, offline: boolean): Reach | null {
  const [reach, setReach] = useState<{ id: string; r: Reach } | null>(null)
  const [tick, setTick] = useState(0)
  const altM = of ? Math.max(1, Math.round(of.altM / 25) * 25) : 0
  const key = of ? [of.assetId, altM, Math.round(of.lat * 100), Math.round(of.lon * 100), Math.round(of.left)].join(' ') : ''
  useEffect(() => {
    if (!client || !of || offline) return
    let gone = false
    const id = of.assetId
    client
      .query({ body: { case: 'reach', value: { assetId: id, altM } } })
      .then((r) => !gone && setReach(r.reach ? { id, r: r.reach } : null))
      .catch(() => !gone && setReach(null))
    const again = setTimeout(() => setTick((n) => n + 1), EVERY_MS)
    return () => {
      gone = true
      clearTimeout(again)
    }
    // `key` holds everything the question depends on.
  }, [client, key, offline, tick])
  return reach && reach.id === of?.assetId ? reach.r : null
}
