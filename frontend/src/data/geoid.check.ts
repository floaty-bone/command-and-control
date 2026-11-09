// The browser's geoid against the node's: `npm run check:geoid`. Reads the grid from disk as the simulator does,
// checks values the node's `geoid_at` printed and published ones, and the round trip; with `--points`, prints N at
// 1,000 seeded points as lat,lon,N for comparing against `cargo run -p c2-route --example geoid_at` line by line.
import '../../sim/geoid'
import { hae, msl, undulation } from './geoid'

if (process.argv.includes('--points')) {
  let s = 12345
  const rnd = () => ((s = (s * 1103515245 + 12345) % 2147483648), s / 2147483648)
  for (let i = 0; i < 1000; i++) {
    const lat = (rnd() * 180 - 90).toFixed(6)
    const lon = (rnd() * 360 - 180).toFixed(6)
    console.log(`${Number(lat)},${Number(lon)},${undulation(Number(lat), Number(lon)).toFixed(6)}`)
  }
  process.exit(0)
}

let failed = 0
const check = (what: string, ok: boolean, got?: unknown) => {
  if (!ok) failed++
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}${ok ? '' : `: ${JSON.stringify(got)}`}`)
}
// As the node printed them (c2_route::geoid, `geoid_at`), to the millimetre.
for (const [lat, lon, n] of [
  [16.775833, -3.009444, 28.701],
  [31.5638, -7.8661, 51.16],
  [49.6688, -73.8529, -34.72],
  [0, 0, 17.163],
  [4.75, 78.75, -106.992],
]) {
  const v = undulation(lat, lon)
  check(`N at ${lat}, ${lon} is the node's ${n} m`, Math.abs(v - n) < 0.001, v)
}
check('Timbuktu within the grid’s stated error of GeographicLib’s 28.7068 m', Math.abs(undulation(16.775833, -3.009444) - 28.7068) < 1.152)
check('180°E is 180°W', Math.abs(undulation(10, 180) - undulation(10, -180)) < 1e-9)
check('the north pole is one value', [0, 90, 180, 270].every((lon) => Math.abs(undulation(90, lon) - undulation(90, 0)) < 1e-9))
check('sea level → HAE → sea level', Math.abs(msl(31.5, -7.9, hae(31.5, -7.9, 1234.5)) - 1234.5) < 1e-9)
console.log(failed ? `${failed} failed` : 'geoid: all pass')
process.exit(failed ? 1 : 0)
