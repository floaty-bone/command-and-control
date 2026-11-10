import type { Asset } from '../src/data/assets'
import { advance, KNOT_MS } from '../src/data/geo'
import type { NodeClient } from '../src/lib/nodeClient'

/**
 * Aircraft kept over the ground. An order flown by heading alone (one the planner gave no route) holds whatever height
 * the aircraft had, and would carry it into a mountainside: ALPHA-1 went from the Haouz plain into Toubkal at 1,000 m.
 * The simulator asks its node for the ground under each aircraft and along its heading, and climbs ahead of it.
 */

/** The least height kept over the highest ground ahead, metres. */
export const CLEARANCE_M = 150
/** Never closer to the ground under it than this, metres: reached at once, whatever the climb. */
const HARD_M = 50
/** The climb over rising ground, m/s. */
const CLIMB_MPS = 15
/** How far ahead the ground is read, in seconds along its heading at its speed. */
const AHEAD_S = [0, 15, 30, 60, 90, 120]

/** Per aircraft: the ground under it and the highest ahead, as last read. */
const floors = new Map<string, { under: number; ahead: number }>()
let asking = false

/** Reads the ground under and ahead of every aircraft from the node; one question at a time, answered later. */
export function readGround(client: NodeClient, assets: Asset[], skip: (id: string) => boolean): void {
  if (asking || !client.connected) return
  const air = assets.filter((a) => a.kind === 'air' && !a.expended && !skip(a.id))
  if (air.length === 0) return
  const points = air.flatMap((a) =>
    AHEAD_S.map((s) => {
      const p = s === 0 ? a : advance(a.lat, a.lon, a.heading, a.speed * KNOT_MS * s)
      return { latDeg: p.lat, lonDeg: p.lon }
    }),
  )
  asking = true
  client
    .query({ body: { case: 'terrainAt', value: { points } } })
    .then((r) => {
      air.forEach((a, i) => {
        const got = r.terrain.slice(i * AHEAD_S.length, (i + 1) * AHEAD_S.length)
        if (!got[0]?.held) return floors.delete(a.id)
        const ahead = Math.max(...got.filter((x) => x.held).map((x) => x.elevationM))
        floors.set(a.id, { under: got[0].elevationM, ahead })
      })
    })
    .catch(() => {})
    .finally(() => {
      asking = false
    })
}

/** Each aircraft climbed over the ground as last read: toward the highest ahead, and at once out of the ground under. */
export function overGround(assets: Asset[], dt: number): Asset[] {
  return assets.map((a) => {
    const f = floors.get(a.id)
    if (a.kind !== 'air' || !f) return a
    const want = f.ahead + CLEARANCE_M
    if (a.alt >= want) return a
    const alt = Math.max(Math.min(want, a.alt + CLIMB_MPS * dt), f.under + HARD_M)
    return alt === a.alt ? a : { ...a, alt }
  })
}
