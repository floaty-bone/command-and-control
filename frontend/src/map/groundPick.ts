import { Cartesian3, Cartographic, Math as CesiumMath, Ray, type Scene } from 'cesium'

const f = new Cartesian3()
const g = new Cartographic()

/** Height of the ground as drawn (exaggerated) at a point, or undefined where none has loaded. */
export type GroundHeight = (lat: number, lon: number) => number | undefined

/**
 * Where a ray from the camera meets the ground — the ground everything on this map is drawn on.
 *
 * `globe.pick` intersects the terrain tiles *last rendered*, while the app places things on the
 * terrain from the most detailed tiles *loaded* (`ground`). While terrain is still refining the
 * two can disagree by hundreds of metres in these mountains, and on an oblique ray that becomes a
 * large error in position: a click put a zone corner, a circle's centre or a task objective well
 * beyond where the operator clicked, and the draft drawn around it landed far up the screen from
 * the dot marking the click. So take `globe.pick` as a first guess, then walk the same ray to
 * where it crosses the `ground` surface nearest that guess.
 */
export function groundPick(scene: Scene, ray: Ray, ground: GroundHeight): Cartesian3 | undefined {
  const hit = scene.globe.pick(ray, scene)
  if (!hit) return undefined
  /** Height of the ray above the detailed ground at distance t, or undefined where there's none. */
  const above = (t: number) => {
    Ray.getPoint(ray, t, f)
    Cartographic.fromCartesian(f, undefined, g)
    const h = ground(CesiumMath.toDegrees(g.latitude), CesiumMath.toDegrees(g.longitude))
    return h === undefined ? undefined : g.height - h
  }
  const t0 = Cartesian3.distance(ray.origin, hit)
  const d0 = above(t0)
  if (d0 === undefined || Math.abs(d0) < 1) return hit

  // Above the detailed ground: the true crossing is further along the ray. Below it: nearer.
  const dir = d0 > 0 ? 1 : -1
  let a = t0
  let da = d0
  let step = Math.max(10, t0 * 0.002)
  for (let i = 0; i < 60; i++) {
    const b = a + dir * step
    if (b <= 0) return hit
    const db = above(b)
    if (db === undefined) return hit
    if (Math.sign(db) !== Math.sign(da)) {
      // Bracketed: bisect down to well under a metre.
      let lo = a
      let dlo = da
      let hi = b
      for (let k = 0; k < 24 && Math.abs(hi - lo) > 0.25; k++) {
        const m = (lo + hi) / 2
        const dm = above(m)
        if (dm === undefined) break
        if (Math.sign(dm) === Math.sign(dlo)) {
          lo = m
          dlo = dm
        } else hi = m
      }
      return Ray.getPoint(ray, (lo + hi) / 2)
    }
    a = b
    da = db
    step *= 1.4
  }
  return hit
}
