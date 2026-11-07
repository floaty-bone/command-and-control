import { useEffect, useState } from 'react'
import type { FlightRoute } from '../data/route'
import { metresBetween } from '../data/geo'
import type { NodeClient } from './nodeClient'

/** The ground under a route, and the wind at a few heights along it, for its profile strip (ROUTE_PLANNING_PLAN 4.2). */
export interface RouteProfile {
  /** Metres along, and the ground there (m MSL); absent where the node doesn't hold it. */
  ground: { alongM: number; m: number }[]
  /** The wind at each band (m MSL) every so far along, at the time the route is there. */
  wind: { alongM: number; altM: number; east: number; north: number }[]
  /** The heights the wind was asked at. */
  bands: number[]
}

/** Ground samples along the route, and wind columns. */
const GROUND_SAMPLES = 160
const WIND_COLUMNS = 10

/** Where along a route each of its points is, in metres. */
export function alongOf(route: FlightRoute): number[] {
  const out = [0]
  for (let i = 1; i < route.points.length; i++) {
    const a = route.points[i - 1]
    const b = route.points[i]
    out.push(out[i - 1] + metresBetween(a.lat, a.lon, b.lat, b.lon))
  }
  return out
}

/** The point and time `x` metres along the route, by straight lines between its points. */
export function atAlong(route: FlightRoute, along: number[], x: number) {
  const p = route.points
  const k = Math.max(1, Math.min(p.length - 1, along.findIndex((a) => a >= x)))
  const span = along[k] - along[k - 1]
  const f = span > 0 ? Math.max(0, Math.min(1, (x - along[k - 1]) / span)) : 1
  const a = p[k - 1]
  const b = p[k]
  return {
    lat: a.lat + (b.lat - a.lat) * f,
    lon: a.lon + (b.lon - a.lon) * f,
    altM: a.altM + (b.altM - a.altM) * f,
    timeMs: a.timeMs + (b.timeMs - a.timeMs) * f,
  }
}

/** The bands the wind is asked at: four, from low to just over the route's top. */
export function bandsFor(top: number): number[] {
  const step = Math.max(500, Math.ceil(top / 4 / 500) * 500)
  return [1, 2, 3, 4].map((k) => k * step).filter((b) => b <= top + step)
}

/**
 * Asks the node once a route for the ground along it (`TerrainAlong`) and the wind at four bands (`WeatherAlong`),
 * from what it holds. Null until it answers; ground or wind empty where nothing is held.
 */
export function useRouteProfile(client: NodeClient | null, route: FlightRoute | undefined): RouteProfile | null {
  const [profile, setProfile] = useState<{ key: string; p: RouteProfile } | null>(null)
  const key = route ? `${route.plannedAt ?? 0} ${route.points.length} ${route.points[route.points.length - 1]?.timeMs ?? 0}` : ''
  useEffect(() => {
    if (!client || !route || route.points.length < 2) return
    let gone = false
    const along = alongOf(route)
    const length = along[along.length - 1]
    const top = Math.max(...route.points.map((p) => p.altM))
    const bands = bandsFor(top)
    const columns = Array.from({ length: WIND_COLUMNS }, (_, i) => ((i + 0.5) / WIND_COLUMNS) * length)
    const ground = client
      .query({ body: { case: 'terrainAlong', value: { path: route.points.map((p) => ({ latDeg: p.lat, lonDeg: p.lon })), spacingM: Math.max(90, length / GROUND_SAMPLES) } } })
      .then((r) => {
        let x = 0
        let prev: { lat: number; lon: number } | null = null
        const out: RouteProfile['ground'] = []
        for (const s of r.terrain) {
          const at = { lat: s.at?.latDeg ?? 0, lon: s.at?.lonDeg ?? 0 }
          if (prev) x += metresBetween(prev.lat, prev.lon, at.lat, at.lon)
          prev = at
          if (s.held) out.push({ alongM: x, m: s.elevationM })
        }
        return out
      })
      .catch(() => [])
    const wind = Promise.all(
      bands.map((b) => {
        const asked = columns.map((x) => atAlong(route, along, x))
        return client
          .query({ body: { case: 'weatherAt', value: { points: asked.map((p) => ({ latDeg: p.lat, lonDeg: p.lon, altM: b, timeMs: BigInt(Math.round(p.timeMs)) })) } } })
          .then((r) => {
            // One sample a point a model: the first model with a wind, at each point asked.
            const out = new Map<number, RouteProfile['wind'][number]>()
            for (const s of r.weather) {
              if (s.values.u === undefined || s.values.v === undefined) continue
              const lat = s.at?.latDeg ?? 0
              const lon = s.at?.lonDeg ?? 0
              const i = asked.reduce((best, p, k) => ((p.lat - lat) ** 2 + (p.lon - lon) ** 2 < (asked[best].lat - lat) ** 2 + (asked[best].lon - lon) ** 2 ? k : best), 0)
              if (!out.has(i)) out.set(i, { alongM: columns[i], altM: b, east: s.values.u, north: s.values.v })
            }
            return [...out.values()]
          })
          .catch(() => [] as RouteProfile['wind'])
      }),
    ).then((cols) => cols.flat())
    Promise.all([ground, wind]).then(([g, w]) => !gone && setProfile({ key, p: { ground: g, wind: w, bands } }))
    return () => {
      gone = true
    }
  }, [client, key])
  return profile && profile.key === key ? profile.p : null
}
