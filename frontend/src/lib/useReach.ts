import { useEffect, useRef, useState } from 'react'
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

interface Answer {
  id: string
  r: Reach
  /** When it was asked, for the newer outline of the two kinds of answer. */
  at: number
}

/**
 * One kind of reach for the selected asset, asked again when it moves about a kilometre, climbs 25 m, uses 1% or
 * every 30 s; the last answer stands while the next is asked for the same asset.
 *
 * One ask at a time: asks made while one is out wait for it and go as one, for where the asset is then. Otherwise a
 * flying asset's asks pile up on the node faster than it answers them, and every answer comes late.
 */
function useAsk(client: NodeClient | null, of: ReachFor | null, offline: boolean, outlineOnly: boolean): Answer | null {
  const [answer, setAnswer] = useState<Answer | null>(null)
  const [tick, setTick] = useState(0)
  const out = useRef(false)
  const again = useRef(false)
  const altM = of ? Math.max(1, Math.round(of.altM / 25) * 25) : 0
  const key = of ? [of.assetId, altM, Math.round(of.lat * 100), Math.round(of.lon * 100), Math.round(of.left)].join(' ') : ''
  useEffect(() => {
    if (!client || !of || offline) return
    if (out.current) {
      again.current = true
      return
    }
    out.current = true
    const id = of.assetId
    const at = Date.now()
    client
      .query({ body: { case: 'reach', value: { assetId: id, altM, outlineOnly } } })
      .then((r) => setAnswer(r.reach ? { id, r: r.reach, at } : null))
      .catch(() => setAnswer(null))
      .finally(() => {
        out.current = false
        if (again.current) {
          again.current = false
          setTick((n) => n + 1)
        }
      })
    const timer = setTimeout(() => setTick((n) => n + 1), EVERY_MS)
    return () => clearTimeout(timer)
    // `key` holds everything the question depends on.
  }, [client, key, offline, tick])
  return answer && answer.id === of?.assetId ? answer : null
}

/**
 * The selected asset's reach through the wind and its divert table, from its node (ROUTE_PLANNING_PLAN step 3.3).
 * Asked two ways at once: its outlines alone, which the node answers at once, and the full reach with every landing
 * site judged, which can take it seconds. `shape` is for the map, its outlines the newer of the two; `full` is for
 * the inspector's Diverts, null until the full reach answers. Each null until the node answers.
 */
export function useReach(client: NodeClient | null, of: ReachFor | null, offline: boolean): { shape: Reach | null; full: Reach | null } {
  const quick = useAsk(client, of, offline, true)
  const full = useAsk(client, of, offline, false)
  const shape = !quick || (full && full.at >= quick.at) ? (full?.r ?? null) : quick.r
  return { shape, full: full?.r ?? null }
}
