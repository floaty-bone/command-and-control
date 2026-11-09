// The browser's and the simulator's geometry on WGS-84 (GEODESY_PLAN step 5): `npm run check:geo`. GeographicLib's
// published solution, the short path against Karney's, the node's own figures, and an asset steered tick by tick
// across the antimeridian and over a pole.
import { Geodesic } from 'geographiclib-geodesic'
import { advance, alongGeodesic, bearingTo, metresBetween } from './geo'

let failed = 0
const check = (what: string, ok: boolean, got?: unknown) => {
  if (!ok) failed++
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}${ok ? '' : `: ${JSON.stringify(got)}`}`)
}

// JFK to Singapore Changi, GeographicLib's documented inverse problem: "The distance is 15347512.941 m".
const jfk = metresBetween(40.64, -73.78, 1.36, 103.99)
check('JFK–Changi is 15,347,512.941 m', Math.abs(jfk - 15_347_512.941) < 1e-3, jfk)
check('leaving on 3.3058°', Math.abs(bearingTo(40.64, -73.78, 1.36, 103.99) - 3.3058) < 1e-4, bearingTo(40.64, -73.78, 1.36, 103.99))
// The node's figures for the Atlantic order (c2_route::geo::distance_m).
const atl = metresBetween(31.5638, -7.8661, 49.6688, -73.8529)
check('the Atlantic order is within 0.5% of the sphere’s 5,719 km', Math.abs(atl - 5_719_000) / 5_719_000 < 0.005, atl)
check('a degree of latitude: 110,574 m at the equator, 111,694 m at the pole', Math.abs(metresBetween(0, 0, 1, 0) - 110_574) < 2 && Math.abs(metresBetween(89, 0, 90, 0) - 111_694) < 2)

// The short path against Karney's: every course, the equator to 80°, up to its 5 km limit (within 4 mm; the node's
// test holds 0.5 mm to 2.5 km).
let worstD = 0
let worstC = 0
for (const lat of [0, 20, 31.5, 45, 60, 79]) {
  for (let course = 0; course < 360; course += 15) {
    for (const d of [30, 500, 2236, 4900]) {
      const b = Geodesic.WGS84.Direct(lat, -7.9, course, d)
      const k = Geodesic.WGS84.Inverse(lat, -7.9, b.lat2!, b.lon2!)
      const half = Geodesic.WGS84.Direct(lat, -7.9, k.azi1!, k.s12! / 2)
      worstD = Math.max(worstD, Math.abs(metresBetween(lat, -7.9, b.lat2!, b.lon2!) - k.s12!))
      const dc = Math.abs(((bearingTo(lat, -7.9, b.lat2!, b.lon2!) - half.azi2! + 540) % 360) - 180)
      worstC = Math.max(worstC, (dc * Math.PI) / 180)
    }
  }
}
check(`the short path is Karney’s within 4 mm (${(worstD * 1000).toFixed(2)} mm) and 2 µrad of course halfway along (${(worstC * 1e6).toFixed(2)} µrad)`, worstD < 4e-3 && worstC < 2e-6, { worstD, worstC })

// Steered tick by tick, as the simulator flies: course to the target each second, one second's move at 60 m/s.
const fly = (from: { lat: number; lon: number }, to: { lat: number; lon: number }) => {
  let p = from
  let ticks = 0
  let flown = 0
  while (metresBetween(p.lat, p.lon, to.lat, to.lon) > 60 && ticks < 200_000) {
    p = advance(p.lat, p.lon, bearingTo(p.lat, p.lon, to.lat, to.lon), 60)
    flown += 60
    ticks++
  }
  return { arrived: metresBetween(p.lat, p.lon, to.lat, to.lon) <= 60, flown, straight: metresBetween(from.lat, from.lon, to.lat, to.lon) }
}
const date = fly({ lat: 10, lon: 179.5 }, { lat: 10.5, lon: -179.5 })
check('flown across the antimeridian, it arrives by the short way', date.arrived && date.flown < date.straight + 120, date)
const pole = fly({ lat: 89.5, lon: 0 }, { lat: 89.5, lon: 180 })
check('flown over the north pole, it arrives along the geodesic', pole.arrived && pole.flown < pole.straight + 120, pole)
const atlantic = fly({ lat: 31.5638, lon: -7.8661 }, { lat: 49.6688, lon: -73.8529 })
check('the Atlantic order flown tick by tick is its geodesic’s length to 0.01%', atlantic.arrived && Math.abs(atlantic.flown - atlantic.straight) / atlantic.straight < 1e-4, atlantic)

// Drawn legs follow the geodesic: every point on it, none further apart than asked.
const pts = alongGeodesic({ lat: 31.5638, lon: -7.8661 }, { lat: 49.6688, lon: -73.8529 }, 20_000)
const off = Math.max(...pts.map((p, i) => (i ? metresBetween(pts[i - 1].lat, pts[i - 1].lon, p.lat, p.lon) : 0)))
check(`a drawn leg: ${pts.length} points, at most ${(off / 1000).toFixed(2)} km apart`, off <= 20_000 + 1 && pts[pts.length - 1].lat === 49.6688, off)

console.log(failed ? `${failed} failed` : 'geo: all pass')
process.exit(failed ? 1 : 0)
