import { createServer } from 'node:http'
import { crc32, deflateSync } from 'node:zlib'
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import type { Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { SourceShape, SourceState } from '../src/gen/c2/v1alpha/source_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { decodeWxTile, wxAt } from '../src/lib/wxTile'
import { idOf, sleep, startMesh, until } from './testMesh'

/**
 * `npm run sim:weather` (WEATHER_PLAN step 1): a gateway on a mesh of its own fetching two models from a stub server
 * on this machine (no internet) that answers as NOMADS's GRIB filter and ECMWF's open data do, with real GRIB2 saved
 * from both (`node/c2-node/tests/fixtures/weather`). Checks, through an operator node with BRAVO-2 on it:
 * the newest run, not out yet, is passed over for the one before; the tiles cover the asset's reach; an hour that
 * fails is fetched again; a tile fetched through the operator node holds the values eccodes reads from the same
 * GRIB2, with icing, turbulence, the freezing level and thunderstorm risk worked out; ECMWF's CCSDS fields come by
 * byte range; the world grid is cut in eight; WAFS waits for an account, and a wrong file is refused. Step 2b:
 * DAFS's GTG and IFI are fetched by byte range only for a view over the US, and put on a 0.1° lattice. Step 3: an
 * asset node (GOLF-7 on it) holds the weather and terrain over its own reach, pinned; it answers WeatherAt and
 * TerrainAt exactly as the gateway does, and still answers cut off, saying the run; terrain is made from Terrarium
 * tiles (a stub serving a plane of known heights); a source switched off on board stays held; a second fetcher
 * stands by and takes over when the first stops.
 */

declare const process: { env: Record<string, string | undefined>; exit: (code: number) => never }

const GW = { id: 'gw-w', role: 'gateway' as const, port: 7215, zenoh: 7575 }
const OPS = { id: 'ops-w', role: 'operator' as const, port: 7216, zenoh: 7576, assets: ['BRAVO-2'] }
// Step 3: an asset's node, and a second node with internet that stands by while the first fetches.
const ASSET = { id: 'asset-w', role: 'asset' as const, port: 7218, zenoh: 7577, assets: ['GOLF-7'] }
// Linked to the operator node, so it is still heard when the first gateway stops.
const GW2 = { id: 'gw-x', role: 'gateway' as const, port: 7219, zenoh: 7578, later: true, connect: 7576 }
const STUB = 7217
const FIX = '../node/c2-node/tests/fixtures/weather'
const GFS = readFileSync(join(FIX, 'gfs-f006.grib2'))
// The surface models over the US (WEATHER_PLAN.md step 4): HRRR's hour and RTMA's analysis, saved over Colorado.
const HRRR = readFileSync(join(FIX, 'hrrr-f001.grib2'))
const RTMA = readFileSync(join(FIX, 'rtma-anl.grib2'))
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

// Terrain (step 3): Terrarium tiles at zoom 11 whose heights are a plane in pixels, so what any point should read
// is known: 1,500 m at 31.05° N 7.9° W, rising half a metre a pixel east and 0.3 m a pixel north.
const Z = 11
const pixelOf = (lat: number, lon: number) => {
  const n = 256 * 2 ** Z
  const r = (lat * Math.PI) / 180
  return [((lon + 180) / 360) * n, ((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * n]
}
const [X0, Y0] = pixelOf(31.05, -7.9)
const heightAt = (ix: number, iy: number) => 1500 + 0.5 * (ix - X0) - 0.3 * (iy - Y0)
const groundAt = (lat: number, lon: number) => {
  const [px, py] = pixelOf(lat, lon)
  return heightAt(px - 0.5, py - 0.5)
}
const chunk = (type: string, data: Buffer) => {
  const len = Buffer.alloc(4)
  len.writeUInt32BE(data.length)
  const crc = Buffer.alloc(4)
  crc.writeUInt32BE(crc32(Buffer.concat([Buffer.from(type), data])))
  return Buffer.concat([len, Buffer.from(type), data, crc])
}
const terrariumPng = (tx: number, ty: number) => {
  const rows: Buffer[] = []
  for (let y = 0; y < 256; y++) {
    const row = Buffer.alloc(1 + 256 * 3)
    for (let x = 0; x < 256; x++) {
      const v = heightAt(tx * 256 + x, ty * 256 + y) + 32768
      row[1 + x * 3] = Math.floor(v / 256)
      row[2 + x * 3] = Math.floor(v) % 256
      row[3 + x * 3] = Math.floor((v - Math.floor(v)) * 256)
    }
    rows.push(row)
  }
  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(256, 0)
  ihdr.writeUInt32BE(256, 4)
  ihdr.set([8, 2, 0, 0, 0], 8)
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', deflateSync(Buffer.concat(rows))), chunk('IEND', Buffer.alloc(0))])
}

const HOUR = 3_600_000
// The runs every hour, out an hour after: the stub says the newest isn't out yet.
const newest = Math.floor((Date.now() - HOUR) / HOUR) * HOUR
const runOf = (day: string, hh: string) => Date.UTC(+day.slice(0, 4), +day.slice(4, 6) - 1, +day.slice(6, 8), +hh)

const files: Record<string, string> = {
  'wx-gfs': `id = "wx-gfs"
name = "GFS stub"
group = "Weather"
shape = "grid"
tier = "perishable"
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
attribution = "Stub NOMADS"
onboard = ["asset", "operator"]`,
  terrain: `id = "terrain"
name = "Terrain stub"
group = "Terrain"
shape = "grid"
tier = "static"
format = "terrarium"
url = "http://127.0.0.1:${STUB}/terrain/{z}/{x}/{y}.png"
licence = "x"
attribution = "Stub Terrarium"
onboard = ["asset", "operator"]`,
  'wx-ecmwf': `id = "wx-ecmwf"
name = "ECMWF stub"
group = "Weather"
shape = "grid"
tier = "perishable"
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
tier = "perishable"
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
  'wx-hrrr': `id = "wx-hrrr"
name = "HRRR stub"
group = "Weather"
shape = "grid"
tier = "perishable"
format = "hrrr-filter"
model = "HRRR"
url = "http://127.0.0.1:${STUB}/hrrr"
runs = [${[...Array(24).keys()].join(', ')}]
available_after = "1h"
steps = "0-2"
levels = []
step = 0.05
bounds = [22.0, -134.0, 52.0, -61.0]
licence = "Public domain"
attribution = "Stub NOMADS HRRR"`,
  'wx-rtma': `id = "wx-rtma"
name = "RTMA stub"
group = "Weather"
shape = "grid"
tier = "perishable"
format = "rtma-filter"
model = "RTMA"
url = "http://127.0.0.1:${STUB}/rtma"
runs = [${[...Array(24).keys()].join(', ')}]
available_after = "1h"
steps = "0"
levels = []
step = 0.05
bounds = [20.0, -131.0, 53.0, -60.0]
licence = "Public domain"
attribution = "Stub NOMADS RTMA"`,
  'wx-wafs': `id = "wx-wafs"
name = "WAFS"
group = "Weather"
shape = "grid"
tier = "perishable"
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
tier = "perishable"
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
let terrainAsked = 0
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
  const ter = /^\/terrain\/(\d+)\/(\d+)\/(\d+)\.png$/.exec(url.pathname)
  if (ter) {
    terrainAsked++
    return res.writeHead(200, { 'content-type': 'image/png' }).end(terrariumPng(+ter[2], +ter[3]))
  }
  if (url.pathname === '/hrrr' || url.pathname === '/rtma') {
    const dir = url.searchParams.get('dir') ?? ''
    const day = /\.(\d{8})/.exec(dir)?.[1] ?? ''
    const hh = /\.t(\d{2})z/.exec(url.searchParams.get('file') ?? '')?.[1] ?? ''
    if (runOf(day, hh) >= newest) return res.writeHead(404).end('<html>no such file</html>')
    return res.writeHead(200, { 'content-type': 'application/octet-stream' }).end(url.pathname === '/hrrr' ? HRRR : RTMA)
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
// Step 3: leases of 6 s, so a takeover is seen within the check; nodes look at what to hold every 3 s.
process.env.C2_LEASE_S = '6'
process.env.C2_ONBOARD_S = '3'

const mesh = await startMesh([{ ...GW, args: ['--sources', dir] }, OPS, ASSET, { ...GW2, args: ['--sources', dir] }])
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
  // From the hour before now (the run is two hours old: hour 1), six at a time; 13 alone, as 14 failed after it;
  // the hour already past (0) after them; 14 when fetched again.
  check('a run is cut in blocks of six hours, from the hour before now', fine.filter((t) => t.lat0 === 30 && t.lon0 === -10).map((t) => `${t.firstHour}-${t.lastHour}`).sort().join(' ') === '0-0 1-6 13-13 14-14 7-12', fine.filter((t) => t.lat0 === 30 && t.lon0 === -10).map((t) => `${t.firstHour}-${t.lastHour}`).join(' '))
  const world = whole.tiles.filter((t) => t.overview)
  check('the world grid in eight squares an hour', world.length === 32 && world.every((t) => t.sizeDeg === 90 && t.firstHour === t.lastHour), `${world.length}`)
  check('the fields carried, derived ones among them', ['u', 'v', 't', 'rh', 'gh', 'w', 'cc', 'vis', 'gust', 'ceil', 'orog', 'ice', 'edr', 'frz', 'ts'].every((f) => whole.fields.includes(f)), whole.fields.join(','))

  // A tile through the operator node, which gets it from the gateway.
  const fetchTile = async (id: string) => {
    const res = await fetch(`http://localhost:${OPS.port}/objects/${id}`, { headers: { origin: 'http://localhost:5173' } })
    return decodeWxTile(new Uint8Array(await res.arrayBuffer()))
  }
  const ref = fine.find((t) => t.lat0 === 30 && t.lon0 === -10 && t.firstHour === 7)!
  const tile = await fetchTile(ref.objectId)
  // 31° N 8° W is row 4, column 8 of the square at 30° N 10° W. Values from eccodes (reference.txt).
  const near = (a: number, b: number, tol: number) => Math.abs(a - b) <= tol
  const u850 = wxAt(tile, 'u', 0, 0, 4, 8)
  // Each to within half its precision (0.05 m/s, 0.5 m, 10 m, 0.05 hPa).
  check('a tile holds what eccodes reads from the same GRIB2, each to its precision', near(u850, 0.1386, 0.026) && near(wxAt(tile, 'gh', 0, 0, 4, 8), 1521.78, 0.26) && near(wxAt(tile, 'vis', 0, 0, 4, 8), 24135, 5.1) && near(wxAt(tile, 'pmsl', 0, 0, 4, 8), 1018.29, 0.026), `u ${u850.toFixed(4)} gh ${wxAt(tile, 'gh', 0, 0, 4, 8).toFixed(1)}`)
  check('a tile says its model, run and hours', tile.model === 'GFS' && tile.runMs === run && tile.steps.join(',') === '7,8,9,10,11,12' && tile.levels.join(',') === '850,700,500' && tile.nlat === 21)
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
  check("ECMWF's world fields make its world grid too, eight squares an hour", ec.weather!.tiles.filter((t) => t.overview).length === 24, `${ec.weather!.tiles.filter((t) => t.overview).length}`)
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

  // Step 4: the surface over the US. The same view over Colorado fetches HRRR's hours and RTMA's analysis there,
  // on their own 0.05° lattice, surface fields only; WeatherAt answers from each.
  const surfaceHeld = (id: string) => source(id)?.weather?.tiles.some((t) => t.lat0 === 35 && t.lon0 === -105) && source(id)!.weather!
  const hrrr = await until('HRRR over the view', 120_000, () => surfaceHeld('wx-hrrr')).catch(() => source('wx-hrrr')?.weather)
  const rtma = await until('RTMA over the view', 60_000, () => surfaceHeld('wx-rtma')).catch(() => source('wx-rtma')?.weather)
  check('a view over the US fetches HRRR and RTMA there, surface fields only, no levels', !!hrrr && !!rtma && hrrr.levelsHpa.length === 0 && ['u10', 'gust', 't2', 'vis', 'dbz'].every((f) => hrrr.fields.includes(f)) && ['u10', 't2', 'vis', 'ceil', 'tcc'].every((f) => rtma.fields.includes(f)) && asked.some((u) => u.startsWith('/hrrr') && u.includes('subregion=')), `${hrrr?.fields.join(',')} / ${rtma?.fields.join(',')}`)
  const den = { latDeg: 39.5, lonDeg: -104.5, altM: 0, timeMs: BigInt(Number(hrrr?.runTime?.seconds ?? 0) * 1000 + HOUR) }
  const sfc = await client.query({ body: { case: 'weatherAt', value: { points: [den], model: 'HRRR' } } })
  const t2 = sfc.weather[0]?.values.t2 ?? NaN
  check("WeatherAt answers HRRR's surface at Denver", sfc.weather[0]?.why === '' && t2 > 230 && t2 < 320 && Number.isFinite(sfc.weather[0].values.u10), `t2 ${t2} ${sfc.weather[0]?.why}`)

  // Step 3: on board. GOLF-7's node holds the weather and terrain over its own reach, pinned.
  const onboard = (node: string) => held.get(`node-${node}`)?.heldData
  const heldOf = (node: string, src: string) => onboard(node)?.sources.find((s) => s.sourceId === src)
  const terrain = await until('terrain squares made over the assets', 90_000, () => (source('terrain')?.terrain?.tiles.length ?? 0) > 0 && source('terrain')!.terrain!)
  check('terrain is made from Terrarium tiles into 0.25° squares at 3″, round the assets', terrainAsked > 0 && terrain.spacingDeg * 3600 > 2.999 && terrain.tiles.every((t) => t.sizeDeg === 0.25) && terrain.tiles.some((t) => t.lat0 === 31 && t.lon0 === -8), `${terrain.tiles.length} squares, ${terrainAsked} tiles asked`)
  const full = await until("GOLF-7's node holds its weather and terrain", 90_000, () => {
    const g = heldOf(ASSET.id, 'src-wx-gfs')
    const t = heldOf(ASSET.id, 'src-terrain')
    return g && t && g.wanted > 0 && g.held === g.wanted && t.wanted > 0 && t.held === t.wanted && onboard(ASSET.id)
  }).catch(() => onboard(ASSET.id))
  const g = full?.sources.find((s) => s.sourceId === 'src-wx-gfs')
  const t = full?.sources.find((s) => s.sourceId === 'src-terrain')
  check("an asset's node holds every GFS tile and terrain square over its reach, pinned", !!g && g.held === g.wanted && g.wanted > 0 && !!t && t.held === t.wanted && Number(full!.bytes) > 0 && full!.assetIds.includes(idOf('GOLF-7')), `GFS ${g?.held}/${g?.wanted} terrain ${t?.held}/${t?.wanted} ${full?.bytes} B`)
  check('it holds for its own asset only, the operator node for every asset', !!full && full.assetIds.length === 1 && (onboard(OPS.id)?.assetIds.length ?? 0) >= 2, `${full?.assetIds} / ${onboard(OPS.id)?.assetIds}`)
  check('the gateway holds none on board: it fetched them', !onboard(GW.id)?.sources.some((s) => s.sourceId === 'src-wx-gfs'))

  const asset = new NodeClient(`ws://localhost:${ASSET.port}/api`, { role: ClientRole.WORKLOAD, name: 'planner' })
  const gwc = new NodeClient(`ws://localhost:${GW.port}/api`, { role: ClientRole.OPERATOR, name: 'check' })
  await asset.connect()
  await gwc.connect()
  const at = { latDeg: 31.064, lonDeg: -7.921, altM: 2500, timeMs: BigInt(run + 7 * HOUR + 20 * 60_000) }
  const ask = (c: NodeClient) => c.query({ body: { case: 'weatherAt', value: { points: [at], model: 'GFS' } } })
  const [mine, theirs] = await Promise.all([ask(asset), ask(gwc)])
  const a = mine.weather[0]
  const b = theirs.weather[0]
  const same = !!a && !!b && Object.keys(a.values).length > 5 && Object.entries(a.values).every(([k, v]) => b.values[k] === v)
  check("WeatherAt from the asset's node equals the gateway's to the last bit", same && a.why === '', `${Object.keys(a?.values ?? {}).length} fields, u ${a?.values.u} / ${b?.values.u} ${a?.why}`)
  check('an answer says its model and run', a?.model === 'GFS' && Number(a?.runTime?.seconds) * 1000 === run)
  const late = await asset.query({ body: { case: 'weatherAt', value: { points: [{ ...at, timeMs: BigInt(run + 40 * HOUR) }], model: 'GFS' } } })
  check('past the last hour held: No forecast, never the last hour stretched', late.weather[0]?.why === 'No forecast' && Object.keys(late.weather[0].values).length === 0, late.weather[0]?.why)
  const along = await asset.query({ body: { case: 'weatherAlong', value: { path: [at, { ...at, lonDeg: -7.8, timeMs: at.timeMs + BigInt(HOUR) }], spacingM: 2000 } } })
  const gfsAlong = along.weather.filter((w) => w.model === 'GFS')
  check('WeatherAlong samples the path at its spacing, every model', gfsAlong.length === 7 && gfsAlong.every((w, i) => i === 0 || w.alongM > gfsAlong[i - 1].alongM) && along.weather.some((w) => w.model === 'ECMWF'), `${gfsAlong.length} GFS samples, ${along.weather.length} in all`)
  const ground = await asset.query({ body: { case: 'terrainAt', value: { points: [{ latDeg: 31.064, lonDeg: -7.921 }, { latDeg: 31.1, lonDeg: -7.85 }] } } })
  const gw0 = await gwc.query({ body: { case: 'terrainAt', value: { points: [{ latDeg: 31.064, lonDeg: -7.921 }] } } })
  const e0 = groundAt(31.064, -7.921)
  const e1 = groundAt(31.1, -7.85)
  check('TerrainAt reads the ground to within a metre, as the gateway does', ground.terrain.every((x) => x.held) && Math.abs(ground.terrain[0].elevationM - e0) < 1 && Math.abs(ground.terrain[1].elevationM - e1) < 1 && ground.terrain[0].elevationM === gw0.terrain[0]?.elevationM, `${ground.terrain.map((x) => x.elevationM.toFixed(1))} vs ${e0.toFixed(1)}, ${e1.toFixed(1)}`)
  const line = await asset.query({ body: { case: 'terrainAlong', value: { path: [{ latDeg: 31.064, lonDeg: -7.921 }, { latDeg: 31.064, lonDeg: -7.821 }] } } })
  check('TerrainAlong every 90 m by default', line.terrain.length > 100 && line.terrain.every((x) => x.held) && Math.abs(line.terrain[line.terrain.length - 1].alongM - 9_520) < 50, `${line.terrain.length} samples to ${line.terrain[line.terrain.length - 1]?.alongM.toFixed(0)} m`)
  const far = await asset.query({ body: { case: 'terrainAt', value: { points: [{ latDeg: -40, lonDeg: 100 }] } } })
  check('the ground where no square is held says so', far.terrain[0]?.held === false)

  // Switched off on board: what is held stays until the next run; nothing more is fetched.
  await client.request({ case: 'overrideEntity', value: { entityId: 'src-terrain', fieldPath: 'source.onboard_off', value: { source: { onboardOff: true } } } })
  const off = await until('terrain switched off on the asset node', 20_000, () => heldOf(ASSET.id, 'src-terrain')?.off && heldOf(ASSET.id, 'src-terrain')).catch(() => heldOf(ASSET.id, 'src-terrain'))
  check('a source switched off on board is said off on every node, and what is held stays', !!off?.off && off.held === t?.held && source('terrain')?.onboardOff === true, `${off?.held} held, off ${off?.off}`)
  await client.request({ case: 'overrideEntity', value: { entityId: 'src-terrain', fieldPath: 'source.onboard_off', value: { source: { onboardOff: false } } } })

  // Cut off, it keeps answering from what it holds.
  // The link is set by an operator (the harness's setting), not by the planner asking.
  const assetOps = new NodeClient(`ws://localhost:${ASSET.port}/api`, { role: ClientRole.OPERATOR, name: 'check' })
  await assetOps.connect()
  await assetOps.request({ case: 'setLinkImpairment', value: { node: ASSET.id, impairment: { cut: true } } })
  await sleep(4000)
  const cut = await asset.query({ body: { case: 'weatherAt', value: { points: [at], model: 'GFS' } } })
  const cutGround = await asset.query({ body: { case: 'terrainAt', value: { points: [{ latDeg: 31.064, lonDeg: -7.921 }] } } })
  check('cut off, the asset node answers from what it holds, saying the run', cut.weather[0]?.why === '' && cut.weather[0].values.u === a?.values.u && Number(cut.weather[0].runTime?.seconds) * 1000 === run && cutGround.terrain[0]?.held === true)
  await assetOps.request({ case: 'setLinkImpairment', value: { node: ASSET.id, impairment: { cut: false } } })
  assetOps.close()

  // One fetcher at a time: the second stands by while the first holds the lease, and takes over when it stops.
  await mesh.start(GW2.id)
  await sleep(20_000)
  const fetchers = ['wx-gfs', 'wx-ecmwf', 'terrain'].map((id) => source(id)?.fetcher)
  check('a second node with the same files stands by while the first fetches', fetchers.every((f) => f === GW.id), fetchers.join(' '))
  mesh.kill(GW.id)
  const took = await until('the second takes over', 40_000, () => ['wx-gfs', 'terrain'].every((id) => source(id)?.fetcher === GW2.id)).then(() => true, () => false)
  check('when the first stops, the second takes the lease and carries on with its run', took && Number(source('wx-gfs')?.weather?.runTime?.seconds) * 1000 === run && (source('terrain')?.terrain?.tiles.length ?? 0) >= terrain.tiles.length, ['wx-gfs', 'terrain'].map((id) => `${id} ${source(id)?.fetcher}`).join(', '))
  asset.close()
  gwc.close()
  client.close()
  // KEEP=1 leaves the mesh up to look at in a browser (`?node=7216`, ops-w), until stopped.
  if (process.env.KEEP) {
    console.log(`${ok ? 'sim:weather passed' : 'sim:weather FAILED'}; mesh kept up: ops-w on ws://localhost:${OPS.port}/api`)
    await new Promise(() => {})
  }
} catch (e) {
  check('ran to the end', false, String(e))
} finally {
  await mesh.stop()
  stub.close()
}
console.log(ok ? 'sim:weather passed' : 'sim:weather FAILED')
process.exit(ok ? 0 : 1)
