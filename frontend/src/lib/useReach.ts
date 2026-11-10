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
 * One ask at a time for an asset: asks made while one is out wait for it and go as one, for where the asset is then.
 * Otherwise a flying asset's asks pile up on the node faster than it answers them, and every answer comes late. An
 * ask for another asset goes at once: a newly selected asset doesn't wait out the last one's answer, which can take
 * the node seconds and is no longer wanted.
 *
 * Undefined while this asset's first answer is out, null once the node has said there is none.
 */
function useAsk(client: NodeClient | null, of: ReachFor | null, offline: boolean, outlineOnly: boolean): Answer | null | undefined {
  const [answer, setAnswer] = useState<{ id: string; a: Answer | null } | null>(null)
  const [tick, setTick] = useState(0)
  // The asset whose ask is out, if one is.
  const out = useRef<string | null>(null)
  const again = useRef(false)
  const altM = of ? Math.max(1, Math.round(of.altM / 25) * 25) : 0
  const key = of ? [of.assetId, altM, Math.round(of.lat * 100), Math.round(of.lon * 100), Math.round(of.left)].join(' ') : ''
  useEffect(() => {
    if (!client || !of || offline) return
    const id = of.assetId
    if (out.current === id) {
      again.current = true
      return
    }
    out.current = id
    again.current = false
    const at = Date.now()
    client
      .query({ body: { case: 'reach', value: { assetId: id, altM, outlineOnly } } })
      .then((r) => setAnswer({ id, a: r.reach ? { id, r: r.reach, at } : null }))
      .catch(() => setAnswer({ id, a: null }))
      .finally(() => {
        // An ask for an asset no longer asked about ends quietly: another's is out by now, or none is wanted.
        if (out.current !== id) return
        out.current = null
        if (again.current) {
          again.current = false
          setTick((n) => n + 1)
        }
      })
    const timer = setTimeout(() => setTick((n) => n + 1), EVERY_MS)
    return () => clearTimeout(timer)
    // `key` holds everything the question depends on.
  }, [client, key, offline, tick])
  if (!of || !client) return null
  return answer?.id === of.assetId ? answer.a : offline ? null : undefined
}

/**
 * The selected asset's reach through the wind and its divert table, from its node (ROUTE_PLANNING_PLAN step 3.3).
 * Asked two ways at once: its outlines alone, which the node answers at once, and the full reach with every landing
 * site judged, which can take it seconds. `shape` is for the map, its outlines the newer of the two; `full` is for
 * the inspector's Diverts, undefined until the full reach answers and null when there is none. `shape` is null until
 * the node answers.
 */
export function useReach(client: NodeClient | null, of: ReachFor | null, offline: boolean): { shape: Reach | null; full: Reach | null | undefined } {
  const quick = useAsk(client, of, offline, true)
  const full = useAsk(client, of, offline, false)
  const shape = !quick || (full && full.at >= quick.at) ? (full?.r ?? null) : quick.r
  return { shape, full: full === undefined ? undefined : (full?.r ?? null) }
}
