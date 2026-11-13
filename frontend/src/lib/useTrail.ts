import { useEffect, useMemo, useRef, useState } from 'react'
import type { NodeClient, TrailPoint } from './nodeClient'

/** How far back a selected asset's or track's trail reaches. */
export const TRAIL_MS = 10 * 60_000
/** How often the gateway is asked again. Live positions fill in between. */
const REFRESH_MS = 60_000
/** How soon a question lost to a dropped connection is asked again. */
const RETRY_MS = 5_000
/** The least time between two live points added to the trail, as the gateway keeps them. */
const SAMPLE_MS = 1_000

export interface Trail {
  points: TrailPoint[]
  /** Whether a gateway answered; null while the first answer is on its way. */
  available: boolean | null
}

const NONE: Trail = { points: [], available: null }

/**
 * The selected entity's trail: the gateway's record of the last ten minutes, asked for again each
 * minute, with the live positions seen since added on so the line always reaches the marker.
 */
export function useTrail(client: NodeClient | null, id: string | null, here: { lat: number; lon: number; alt: number } | null): Trail {
  const [answer, setAnswer] = useState<{ id: string | null; trail: Trail }>({ id: null, trail: NONE })

  useEffect(() => {
    if (!client || !id) return
    let current = true
    let retry: ReturnType<typeof setTimeout> | undefined
    // A trail once shown stays shown: a refresh that fails or comes back empty (its gateway out of reach for a
    // moment) keeps it rather than wiping it until the next minute's answer.
    let shown = false
    const ask = () =>
      client.history(id, Date.now() - TRAIL_MS).then(
        (points) => {
          if (!current || (shown && points.length < 2)) return
          shown = points.length >= 2
          setAnswer({ id, trail: { points, available: true } })
        },
        (e: unknown) => {
          if (!current) return
          // Only the node saying so, before anything was shown, means there is no history. A dropped connection
          // keeps what is shown and asks again shortly.
          if (!shown && e instanceof Error && e.message === 'History unavailable') setAnswer({ id, trail: { points: [], available: false } })
          else if (!shown) retry = setTimeout(ask, RETRY_MS)
        },
      )
    ask()
    const timer = setInterval(ask, REFRESH_MS)
    return () => {
      current = false
      clearInterval(timer)
      clearTimeout(retry)
    }
  }, [client, id])

  // Live positions since selection, at most one a second. Read on the next render.
  const live = useRef<{ id: string | null; points: TrailPoint[] }>({ id: null, points: [] })
  const lat = here?.lat
  const lon = here?.lon
  const alt = here?.alt ?? 0
  useEffect(() => {
    if (live.current.id !== id) live.current = { id, points: [] }
    if (lat === undefined || lon === undefined) return
    const now = Date.now()
    const last = live.current.points.at(-1)
    if (last && now - last.t < SAMPLE_MS) return
    live.current.points = [...live.current.points.filter((p) => p.t >= now - TRAIL_MS), { t: now, lat, lon, alt }]
  }, [id, lat, lon, alt])

  const fetched = answer.id === id ? answer.trail : NONE
  const newest = live.current.id === id ? live.current.points.at(-1)?.t : undefined
  return useMemo(() => {
    if (!fetched.available) return fetched
    const written = fetched.points.at(-1)?.t ?? 0
    const tail = live.current.id === id ? live.current.points.filter((p) => p.t > written) : []
    return tail.length ? { ...fetched, points: [...fetched.points, ...tail] } : fetched
    // `newest` stands for the live points: the trail changes when one is added.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fetched, id, newest])
}
