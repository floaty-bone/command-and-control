import { createServer } from 'node:http'
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import type { Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { SourceShape, SourceState } from '../src/gen/c2/v1alpha/source_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { decodeWxTile, wxAt } from '../src/lib/wxTile'
import { startMesh, until } from './testMesh'

/**
 * `npm run sim:weather` (WEATHER_PLAN step 1): a gateway on a mesh of its own fetching two models from a stub server
 * on this machine (no internet) that answers as NOMADS's GRIB filter and ECMWF's open data do, with real GRIB2 saved
 * from both (`node/c2-node/tests/fixtures/weather`). Checks, through an operator node with BRAVO-2 on it:
 * the newest run, not out yet, is passed over for the one before; the tiles cover the asset's reach; an hour that
 * fails is fetched again; a tile fetched through the operator node holds the values eccodes reads from the same
 * GRIB2, with icing, turbulence, the freezing level and thunderstorm risk worked out; ECMWF's CCSDS fields come by
 * byte range; the world grid is cut in eight; WAFS waits for an account, and a wrong file is refused. Step 2b:
 * DAFS's GTG and IFI are fetched by byte range only for a view over the US, and put on a 0.1° lattice.
 */

declare const process: { env: Record<string, string | undefined>; exit: (code: number) => never }

const GW = { id: 'gw-w', role: 'gateway' as const, port: 7215, zenoh: 7575 }
const OPS = { id: 'ops-w', role: 'operator' as const, port: 7216, zenoh: 7576, assets: ['BRAVO-2'] }
const STUB = 7217
const FIX = '../node/c2-node/tests/fixtures/weather'
const GFS = readFileSync(join(FIX, 'gfs-f006.grib2'))
const ECMWF_2T = readFileSync(join(FIX, 'ecmwf-2t-6h.grib2'))
const ECMWF_R10 = readFileSync(join(FIX, 'ecmwf-r10-6h.grib2'))
const ECMWF_FILE = Buffer.concat([ECMWF_R10, ECMWF_2T])
// DAFS (WEATHER_PLAN step 2b): GTG at FL300 and IFI's severity at FL100, saved from NOMADS; each file's index
// ends with a field we don't take, so the one we do has a known end.
const DAFS_GTG = readFileSync(join(FIX, 'dafs-gtg-edr-9144m.grib2'))
const DAFS_IFI = readFileSync(join(FIX, 'dafs-ifi-sev-3048m.grib2'))
const dafsIdx = (var_: string, height: number, len: number, day: string, hh: string) =>
  `1:0:d=${day}${hh}:${var_}:${height} m above mean sea level:1 hour fcst:
2:${len}:d=${day}${hh}:MWTURB:${height} m above mean sea level:1 hour fcst:
`
const ECMWF_INDEX = [
  JSON.stringify({ levtype: 'pl', levelist: '10', param: 'r', _offset: 0, _length: ECMWF_R10.length }),
  JSON.stringify({ levtype: 'sfc', param: '2t', _offset: ECMWF_R10.length, _length: ECMWF_2T.length }),
].join('\n')

const HOUR = 3_600_000
// The runs every hour, out an hour after: the stub says the newest isn't out yet.
const newest = Math.floor((Date.now() - HOUR) / HOUR) * HOUR
const runOf = (day: string, hh: string) => Date.UTC(+day.slice(0, 4), +day.slice(4, 6) - 1, +day.slice(6, 8), +hh)

const files: Record<string, string> = {
  'wx-gfs': `id = "wx-gfs"
name = "GFS stub"
group = "Weather"
shape = "grid"
format = "gfs-filter"
model = "GFS"
url = "http://127.0.0.1:${STUB}/gfs"
overview_url = "http://127.0.0.1:${STUB}/gfs1"
runs = [${[...Array(24).keys()].join(', ')}]
available_after = "1h"
steps = "0-14"
overview_steps = "0-3"
levels = [850, 700, 500]
max_tiles = 4
licence = "Public domain"
attribution = "Stub NOMADS"`,
  'wx-ecmwf': `id = "wx-ecmwf"
name = "ECMWF stub"
group = "Weather"
shape = "grid"
format = "ecmwf-open"
model = "ECMWF"
url = "http://127.0.0.1:${STUB}/ecmwf"
runs = [${[...Array(24).keys()].join(', ')}]
available_after = "1h"
steps = "0-6/3"
levels = [850, 700, 500]
max_tiles = 4
licence = "CC BY 4.0"
attribution = "Stub ECMWF"`,
  'wx-dafs': `id = "wx-dafs"
name = "DAFS stub"
group = "Weather"
shape = "grid"
format = "dafs"
model = "DAFS"
url = "http://127.0.0.1:${STUB}/dafs"
runs = [${[...Array(24).keys()].join(', ')}]
available_after = "1h"
steps = "1-2"
levels = [100, 300]
step = 0.1
block = 6
bounds = [20.0, -135.0, 55.0, -60.0]
licence = "Public domain"
attribution = "Stub NOMADS DAFS"`,
  'wx-wafs': `id = "wx-wafs"
name = "WAFS"
group = "Weather"
shape = "grid"
format = "wafs-wifs"
model = "WAFS"
url = "http://127.0.0.1:${STUB}/wafs"
runs = [0]
available_after = "6h"
steps = "6"
levels = [500]
licence = "x"
attribution = "x"
key_env = "C2_SIM_NO_WIFS_ACCOUNT"`,
  'wx-wrong': `id = "wx-wrong"
name = "Wrong"
group = "Weather"
shape = "grid"
format = "gfs-filter"
model = "GFS"
url = "http://127.0.0.1:${STUB}/gfs"
runs = [0]
available_after = "1h"
steps = "0"
levels = [500, 850]
licence = "x"
attribution = "x"`,
}

let ok = true
const check = (label: string, pass: boolean, detail = '') => {
  console.log(`${pass ? 'pass' : 'FAIL'}  ${label}${detail ? `  ${detail}` : ''}`)
  ok &&= pass
}

const asked: string[] = []
let failures = 0
const stub = createServer((req, res) => {
  const url = new URL(req.url ?? '/', `http://127.0.0.1:${STUB}`)
  asked.push(url.pathname + url.search)
  if (url.pathname === '/gfs' || url.pathname === '/gfs1') {
    const dir = url.searchParams.get('dir') ?? ''
    const [, day, hh] = /gfs\.(\d{8})\/(\d{2})/.exec(dir) ?? []
    const hour = Number(/\.f(\d{3})$/.exec(url.searchParams.get('file') ?? '')?.[1])
    if (runOf(day, hh) >= newest) return res.writeHead(404).end('<html>no such file</html>')
    // The run before: hour 14 fails its first three asks, past the gateway's own two retries, so it is left pending.
    if (hour === 14 && failures < 3) return failures++, res.writeHead(502).end('busy')
    return res.writeHead(200, { 'content-type': 'application/octet-stream' }).end(GFS)
  }
  const dafs = /^\/dafs\/dafs\.(\d{8})\/dafs\.t(\d{2})z\.(gtg|ifi)\.3km\.conus\.f\d{3}\.grib2(\.idx)?$/.exec(url.pathname)
  if (dafs) {
    if (runOf(dafs[1], dafs[2]) >= newest) return res.writeHead(404).end()
    const body = dafs[3] === 'gtg' ? DAFS_GTG : DAFS_IFI
    if (dafs[4]) return res.writeHead(200).end(dafs[3] === 'gtg' ? dafsIdx('EDPARM', 9144, body.length, dafs[1], dafs[2]) : dafsIdx('var discipline=0 master_table=2 parmcat=19 parm=37', 3048, body.length, dafs[1], dafs[2]))
    const file = Buffer.concat([body, Buffer.from('7777')])
    const range = /bytes=(\d+)-(\d+)/.exec(req.headers.range ?? '')
    return range ? res.writeHead(206).end(file.subarray(+range[1], +range[2] + 1)) : res.writeHead(200).end(file)
  }
  const ec = /^\/ecmwf\/(\d{8})\/(\d{2})z\/ifs\/0p25\/(oper|scda)\/\d+-(\d+)h-\w+-fc\.(index|grib2)$/.exec(url.pathname)
  if (ec) {
    if (runOf(ec[1], ec[2]) >= newest) return res.writeHead(404).end()
    if (ec[5] === 'index') return res.writeHead(200).end(ECMWF_INDEX)
    const range = /bytes=(\d+)-(\d+)/.exec(req.headers.range ?? '')
    if (!range) return res.writeHead(200).end(ECMWF_FILE)
    return res.writeHead(206).end(ECMWF_FILE.subarray(+range[1], +range[2] + 1))
  }
  res.writeHead(404).end()
})
await new Promise<void>((r) => stub.listen(STUB, '127.0.0.1', r))

const dir = mkdtempSync(join(tmpdir(), 'c2-weather-'))
for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, `${name}.toml`), text)
delete process.env.C2_SIM_NO_WIFS_ACCOUNT
process.env.C2_WEATHER_CHECK_S = '3'

const mesh = await startMesh([{ ...GW, args: ['--sources', dir] }, OPS])
try {
  const client = new NodeClient(`ws://localhost:${OPS.port}/api`, { role: ClientRole.OPERATOR, name: 'check' })
  const held = new Map<string, Entity>()
  client.onEntity = (type, e) => {
    if (type === EventType.DELETED) held.delete(e.entityId)
    else held.set(e.entityId, e)
  }
  await client.connect()
  await client.subscribe({ templates: [], rateLimitMs: 0 })
  const source = (id: string) => held.get(`src-${id}`)?.source

  await until('every weather source on the operator node', 30_000, () => ['wx-gfs', 'wx-ecmwf', 'wx-dafs', 'wx-wafs', 'wx-wrong'].every((id) => source(id)))
  check('WAFS waits for an account, and is never fetched', source('wx-wafs')!.state === SourceState.NEEDS_KEY && /account/i.test(source('wx-wafs')!.error) && !asked.some((u) => u.startsWith('/wafs')), source('wx-wafs')!.error)
  check('a wrong grid file is refused, saying why', source('wx-wrong')!.state === SourceState.REFUSED && /levels/.test(source('wx-wrong')!.error), source('wx-wrong')!.error)

  const gfs = await until('a GFS run held', 90_000, () => source('wx-gfs')?.weather?.runTime && source('wx-gfs'))
  const run = Number(gfs.weather!.runTime!.seconds) * 1000
  check('a grid source says what it is', gfs.shape === SourceShape.GRID && gfs.weather!.model === 'GFS' && gfs.state === SourceState.OK)
  check('the newest run, not out yet, is passed over for the one before', run === newest - HOUR, new Date(run).toISOString())
  const whole = await until('the hour that failed fetched again', 60_000, () => {
    const w = source('wx-gfs')?.weather
    return w && w.stepHours.length === 15 && w.stepsPending === 0 && w
  }).catch(() => source('wx-gfs')!.weather!)
  check('every hour of the run held, the one that failed fetched again', whole.stepHours.length === 15 && whole.stepsPending === 0 && failures === 3, `${whole.stepHours.join(',')} pending ${whole.stepsPending}`)
  const fine = whole.tiles.filter((t) => !t.overview)
  check("the tiles cover BRAVO-2's reach, the box cut at the server", fine.some((t) => t.lat0 === 30 && t.lon0 === -10) && asked.some((u) => u.includes('subregion=') && u.includes('bottomlat=')), [...new Set(fine.map((t) => `${t.lat0},${t.lon0}`))].join(' '))
  check('a run is cut in blocks of six hours', fine.filter((t) => t.lat0 === 30 && t.lon0 === -10).map((t) => `${t.firstHour}-${t.lastHour}`).sort().join(' ') === '0-5 12-12 13-13 14-14 6-11', fine.filter((t) => t.lat0 === 30 && t.lon0 === -10).map((t) => `${t.firstHour}-${t.lastHour}`).join(' '))
  const world = whole.tiles.filter((t) => t.overview)
  check('the world grid in eight squares a block', world.length === 16 && world.every((t) => t.sizeDeg === 90), `${world.length}`)
  check('the fields carried, derived ones among them', ['u', 'v', 't', 'rh', 'gh', 'w', 'cc', 'vis', 'gust', 'ceil', 'orog', 'ice', 'edr', 'frz', 'ts'].every((f) => whole.fields.includes(f)), whole.fields.join(','))

  // A tile through the operator node, which gets it from the gateway.
  const fetchTile = async (id: string) => {
    const res = await fetch(`http://localhost:${OPS.port}/objects/${id}`, { headers: { origin: 'http://localhost:5173' } })
    return decodeWxTile(new Uint8Array(await res.arrayBuffer()))
  }
  const ref = fine.find((t) => t.lat0 === 30 && t.lon0 === -10 && t.firstHour === 6)!
  const tile = await fetchTile(ref.objectId)
  // 31° N 8° W is row 4, column 8 of the square at 30° N 10° W. Values from eccodes (reference.txt).
  const near = (a: number, b: number, tol: number) => Math.abs(a - b) <= tol
  const u850 = wxAt(tile, 'u', 0, 0, 4, 8)
  // Each to within half its precision (0.05 m/s, 0.5 m, 10 m, 0.05 hPa).
  check('a tile holds what eccodes reads from the same GRIB2, each to its precision', near(u850, 0.1386, 0.026) && near(wxAt(tile, 'gh', 0, 0, 4, 8), 1521.78, 0.26) && near(wxAt(tile, 'vis', 0, 0, 4, 8), 24135, 5.1) && near(wxAt(tile, 'pmsl', 0, 0, 4, 8), 1018.29, 0.026), `u ${u850.toFixed(4)} gh ${wxAt(tile, 'gh', 0, 0, 4, 8).toFixed(1)}`)
  check('a tile says its model, run and hours', tile.model === 'GFS' && tile.runMs === run && tile.steps.join(',') === '6,7,8,9,10,11' && tile.levels.join(',') === '850,700,500' && tile.nlat === 21)
  const frz = wxAt(tile, 'frz', 0, 0, 4, 8)
  // 286.0 K at 1,522 m, 274.8 K at 3,120 m, 258.8 K at 5,750 m: 0 °C at 3,120 + 2,630 × 1.67 / 16.0, about 3,395 m.
  check('the freezing level worked out from the column', near(frz, 3120 + (5750 - 3120) * (274.824 - 273.15) / (274.824 - 258.82), 2), frz.toFixed(0))
  check('icing, turbulence and thunderstorm risk worked out', Number.isFinite(wxAt(tile, 'ice', 0, 1, 4, 8)) && Number.isFinite(wxAt(tile, 'edr', 0, 0, 4, 8)) && wxAt(tile, 'edr', 0, 0, 4, 8) >= 0 && wxAt(tile, 'ts', 0, 0, 4, 8) === 0)
  check('outside what the source gave, missing rather than made up', Number.isNaN(wxAt(tile, 'u', 0, 0, 20, 20)))
  const wref = world.find((t) => t.lat0 === 0 && t.lon0 === -90 && t.firstHour === 0)!
  const wtile = await fetchTile(wref.objectId)
  check('the world grid at 1°, on its own levels', wtile.dlat === 1 && wtile.nlat === 91 && wtile.levels.join(',') === '850,700,500' && near(wxAt(wtile, 'u', 0, 0, 31, 82), 0.1386, 0.026), `u ${wxAt(wtile, 'u', 0, 0, 31, 82)}`)

  const ec = await until('an ECMWF run held', 120_000, () => source('wx-ecmwf')?.weather?.stepHours.length === 3 && source('wx-ecmwf'))
  const ecFine = ec.weather!.tiles.find((t) => !t.overview && t.lat0 === 30 && t.lon0 === -10)!
  const ect = await fetchTile(ecFine.objectId)
  check("ECMWF's CCSDS fields come by byte range and crop to the square", asked.some((u) => u.endsWith('.grib2')) && near(wxAt(ect, 't2', 0, 0, 4, 8), 278.3478, 0.026) && near(wxAt(ect, 't2', 0, 0, 1, 10), 283.0978, 0.026), `t2 ${wxAt(ect, 't2', 0, 0, 4, 8).toFixed(3)}`)
  check('a field the model leaves out of our levels is not taken', !ec.weather!.fields.includes('rh'), ec.weather!.fields.join(','))
  check("ECMWF's world fields make its world grid too", ec.weather!.tiles.filter((t) => t.overview).length === 16)
  check('the world grid carries temperature and cloud aloft and the derived fields', ['t', 'cc', 'ice', 'edr', 'ts', 'frz'].every((f) => wtile.fields.some((x) => x.name === f)) && !wtile.fields.some((x) => x.name === 'rh'), wtile.fields.map((x) => x.name).join(','))

  // Step 2: an operator looks where no asset is, with weather drawn. The operator node publishes the view, and the
  // gateway fetches the fine grid over it for the run it holds: GFS only, whose server cuts the box.
  const sicily = { south: 36, west: 12, north: 39, east: 16 }
  await client.request({ case: 'weatherView', value: { boxes: [sicily] } })
  await until("the operator node's view at the gateway's", 15_000, () => held.get('wxview-ops-w')?.weatherWanted?.boxes.length === 1)
  const viewed = await until('the fine grid fetched over the view', 60_000, () => {
    const t = source('wx-gfs')?.weather?.tiles.filter((x) => !x.overview && x.lat0 === 35) ?? []
    return t.some((x) => x.lon0 === 10) && t.some((x) => x.lon0 === 15) && t
  }).catch(() => [])
  check('looking where no asset is fetches the fine grid there, cut at the server', viewed.length > 0 && asked.some((u) => u.includes('leftlon=10') && u.includes('bottomlat=35')), [...new Set((source('wx-gfs')?.weather?.tiles ?? []).filter((x) => !x.overview).map((x) => `${x.lat0},${x.lon0}`))].join(' '))
  check("ECMWF's fine grid isn't fetched for a view: its world grid serves there", !(source('wx-ecmwf')?.weather?.tiles ?? []).some((x) => !x.overview && x.lat0 === 35))
  await client.request({ case: 'weatherView', value: { boxes: [{ south: 0, west: -40, north: 60, east: 40 }] } })
  const tooWide = await until('a view too wide dropped', 10_000, () => !held.get('wxview-ops-w')?.weatherWanted?.boxes.length).then(() => true, () => false)
  check('a view too wide for the fine grid asks for nothing (the world grid serves)', tooWide)
  await client.request({ case: 'weatherView', value: { boxes: [sicily] } })
  await until('the view back', 10_000, () => held.get('wxview-ops-w')?.weatherWanted?.boxes.length === 1)
  await client.request({ case: 'weatherView', value: { boxes: [] } })
  const gone = await until('the view withdrawn', 15_000, () => !held.get('wxview-ops-w')?.weatherWanted?.boxes.length).then(() => true, () => false)
  check('the view withdrawn once weather is no longer drawn', gone)
  check('DAFS is not fetched where it has no data (BRAVO-2 over Morocco, a view over Sicily)', !asked.some((u) => u.startsWith('/dafs')) && !source('wx-dafs')?.weather?.tiles.length)

  // Step 2b: a view over Colorado fetches DAFS's GTG and IFI there, by byte range, on its 0.1° lattice.
  await client.request({ case: 'weatherView', value: { boxes: [{ south: 36, west: -104, north: 39, east: -101 }] } })
  const dafs = await until('DAFS fetched over the view', 120_000, () => {
    const w = source('wx-dafs')?.weather
    return w && w.tiles.some((t) => t.lat0 === 35 && t.lon0 === -105) && w.stepsPending === 0 && w
  }).catch(() => source('wx-dafs')?.weather)
  const dref = dafs?.tiles.find((t) => t.lat0 === 35 && t.lon0 === -105)
  check('a view over the US fetches DAFS there, field by field by byte range', !!dref && asked.some((u) => u.endsWith('.idx')) && asked.some((u) => /gtg.*grib2$/.test(u)), (dafs?.tiles ?? []).map((t) => `${t.lat0},${t.lon0} +${t.firstHour}-${t.lastHour}`).join(' '))
  if (dref) {
    const dt = await fetchTile(dref.objectId)
    const edr = wxAt(dt, 'edr', 0, 1, 25, 25)
    const ice = wxAt(dt, 'ice', 0, 0, 25, 25)
    check("a DAFS tile: EDR at FL300, icing at FL100, on 0.1° with each level's height", dt.model === 'DAFS' && near(dt.dlat, 0.1, 1e-6) && dt.nlat === 51 && dt.levels.join(',') === '100,300' && edr >= 0 && edr < 1 && [0, 0.6, 1, 2, 3].includes(ice) && near(wxAt(dt, 'gh', 0, 1, 25, 25), 9144, 0.5), `edr ${edr} ice ${ice} steps ${dt.steps.join(',')}`)
    check('DAFS carries only the hazards and their heights', dafs!.fields.slice().sort().join(',') === 'edr,gh,ice', dafs!.fields.join(','))
  }
  client.close()
} catch (e) {
  check('ran to the end', false, String(e))
} finally {
  await mesh.stop()
  stub.close()
}
console.log(ok ? 'sim:weather passed' : 'sim:weather FAILED')
process.exit(ok ? 0 : 1)
