import { createServer } from 'node:http'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { fromBinary } from '@bufbuild/protobuf'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { FeatureSetSchema, SourceState } from '../src/gen/c2/v1alpha/source_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { featureSetToItems } from '../src/proto/convert'
import { idOf, startMesh, until } from './testMesh'

/**
 * `npm run sim:sources` (DATA_SOURCES_PLAN step 1): a gateway on a mesh of its own, fetching five source files from a
 * stub server on this machine (no internet): airfield weather reports (live GeoJSON), airfields (a CSV snapshot), one whose key
 * isn't set, one whose server fails, and one whose file is wrong. Checks, through an operator node linked to it,
 * that every source arrives in the state it should, live items with their tags and expiry, and a layer's snapshot
 * fetched from the gateway as objects a page on this machine may read and no other. WEATHER_PLAN step 4: the briefing
 * (a SIGMET over BRAVO-2, a PIREP of moderate turbulence, a TAF) arrives as hazards with their volumes, raises a
 * problem on BRAVO-2, and the SIGMET is taken down at once when the feed stops listing it.
 */

declare const process: { env: Record<string, string | undefined>; exit: (code: number) => never }

const GW = { id: 'gw-s', role: 'gateway' as const, port: 7205, zenoh: 7565 }
const OPS = { id: 'ops-s', role: 'operator' as const, port: 7206, zenoh: 7566, assets: ['BRAVO-2'] }
const STUB = 7207

// Weather reports as aviationweather.gov's GeoJSON gives them: one a SPECI, one with no flight category, and one
// that is a forecast point rather than a station (matched by no layer).
const REPORTS = {
  type: 'FeatureCollection',
  features: [
    { type: 'Feature', properties: { id: 'GMMX', site: 'Marrakech/Menara', obsTime: new Date(Date.now() - 1_200_000).toISOString(), fltcat: 'VFR', wspd: 6, wdir: 140, rawOb: 'METAR GMMX 040230Z 14006KT 8000 SCT020 BKN090 16/14 Q1015 NOSIG', type: 'METAR' }, geometry: { type: 'Point', coordinates: [-8.036, 31.607, 466] } },
    { type: 'Feature', properties: { id: 'SCEL', site: 'Santiago/Arturo Merino Benitez', obsTime: new Date(Date.now() - 600_000).toISOString(), fltcat: 'IFR', wspd: 3, wdir: 200, rawOb: 'SPECI SCEL 040340Z 20003KT 2000 BR OVC004 09/08 Q1019', type: 'SPECI' }, geometry: { type: 'Point', coordinates: [-70.785, -33.393, 474] } },
    { type: 'Feature', properties: { id: 'X1', site: 'A grid point', type: 'forecast' }, geometry: { type: 'Point', coordinates: [1, 2, 0] } },
  ],
}
const AIRFIELDS = [
  'id,ident,type,name,latitude_deg,longitude_deg,elevation_ft,iso_country,municipality,icao_code,iata_code,gps_code',
  '1,GMMX,large_airport,"Marrakesh Menara Airport",31.6069,-8.0363,1545,MA,Marrakesh,GMMX,RAK,GMMX',
  '2,KJFK,large_airport,"John F Kennedy International Airport",40.6398,-73.7789,13,US,New York,KJFK,JFK,KJFK',
  '3,MA-0007,heliport,"Hospital Helipad",31.63,-8.01,1500,MA,Marrakesh,,,',
  '4,MA-0099,closed,"Old strip",31.0,-8.0,,MA,,,,',
].join('\n')

// The briefing (WEATHER_PLAN step 4), as aviationweather.gov gives it: a thunderstorm SIGMET over BRAVO-2 (31.05° N
// 7.90° W) from the surface to FL400, in force for the next two hours, until the check withdraws it.
const nowS = Math.floor(Date.now() / 1000)
let sigmetListed = true
const SIGMETS = () =>
  JSON.stringify(
    sigmetListed
      ? [{ icaoId: 'GMMC', firId: 'GMMM', firName: 'GMMM CASABLANCA', validTimeFrom: nowS - 600, validTimeTo: nowS + 7200, seriesId: '4', hazard: 'TS', qualifier: 'EMBD', base: 0, top: 40000, geom: 'AREA', coords: [{ lat: 30.5, lon: -8.5 }, { lat: 30.5, lon: -7.5 }, { lat: 31.5, lon: -7.5 }, { lat: 31.5, lon: -8.5 }, { lat: 30.5, lon: -8.5 }], dir: 'NE', spd: '10', rawSigmet: 'GMMM SIGMET 4 VALID EMBD TS OBS WI ... TOP FL400 MOV NE 10KT NC=' }]
      : [],
  )
const iso = (s: number) => new Date(s * 1000).toISOString()
const REPORT_HEAD = 'receipt_time,observation_time,mid_point_assumed,no_time_stamp,flt_lvl_range,above_ground_level_indicated,no_flt_lvl,bad_location,aircraft_ref,latitude,longitude,altitude_ft_msl,sky_cover,cloud_base_ft_msl,cloud_top_ft_msl,sky_cover,cloud_base_ft_msl,cloud_top_ft_msl,turbulence_type,turbulence_intensity,turbulence_base_ft_msl,turbulence_top_ft_msl,turbulence_freq,turbulence_type,turbulence_intensity,turbulence_base_ft_msl,turbulence_top_ft_msl,turbulence_freq,icing_type,icing_intensity,icing_base_ft_msl,icing_top_ft_msl,icing_type,icing_intensity,icing_base_ft_msl,icing_top_ft_msl,visibility_statute_mi,wx_string,temp_c,wind_dir_degrees,wind_speed_kt,vert_gust_kt,report_type,raw_text'
const REPORTS_CSV = `${REPORT_HEAD}\n${iso(nowS)},${iso(nowS - 300)},,,,,,,B738,31.6,-8.0,12000${','.repeat(8)}MOD${','.repeat(23)}PIREP,UA /OV GMMX/TM 1700/FL120/TP B738/TB MOD\n`
const TAFS = `<?xml version="1.0"?><response><data><TAF><raw_text><![CDATA[TAF GMMX 051700Z 0518/0618 24012KT 9999 FEW030 TEMPO 0520/0524 4000 TSRA BKN020CB]]></raw_text><station_id>GMMX</station_id><issue_time>${iso(nowS)}</issue_time><latitude>31.607</latitude><longitude>-8.036</longitude><forecast><fcst_time_from>2026-11-05T18:00:00Z</fcst_time_from><fcst_time_to>2026-11-06T18:00:00Z</fcst_time_to><wind_dir_degrees>240</wind_dir_degrees><wind_speed_kt>12</wind_speed_kt><visibility_statute_mi>6+</visibility_statute_mi><sky_condition sky_cover="FEW" cloud_base_ft_agl="3000"/></forecast><forecast><fcst_time_from>2026-11-05T20:00:00Z</fcst_time_from><fcst_time_to>2026-11-06T00:00:00Z</fcst_time_to><change_indicator>TEMPO</change_indicator><visibility_statute_mi>2.49</visibility_statute_mi><wx_string>TSRA</wx_string><sky_condition sky_cover="BKN" cloud_base_ft_agl="2000"/></forecast></TAF></data></response>`
const briefing = (id: string, format: string, path: string, layer: string, style: string) =>
  `id = "${id}"\nname = "${id}"\ngroup = "Flight weather"\nshape = "live"\ntier = "perishable"\nformat = "${format}"\nurl = "http://127.0.0.1:${STUB}/${path}"\nevery = "30s"\nlicence = "x"\nattribution = "Stub AWC"\nonboard = ["asset", "operator"]\n[[layers]]\nid = "${layer}"\nname = "${layer}"\nstyle = "${style}"`

const file = (id: string, body: string) => [`id = "${id}"`, body].join('\n')
const FILES: Record<string, string> = {
  metar: file(
    'metar',
    `name = "Airfield weather"
group = "Flight weather"
shape = "live"
tier = "perishable"
format = "geojson"
url = "http://127.0.0.1:${STUB}/metar.geojson"
every = "30s"
licence = "Public domain"
attribution = "Stub AWC"
[fields]
id = "properties.id"
name = "properties.id"
kind = "properties.fltcat"
time = "properties.obsTime"
[[layers]]
id = "metar"
name = "METAR"
style = "point"
match = { "properties.type" = ["METAR", "SPECI"] }
tags = [["Report", "properties.rawOb"], ["Wind kt", "properties.wspd"], ["Elevation m", "geometry.coordinates.2"], ["Site", "properties.site"]]`,
  ),
  airfields: file(
    'airfields',
    `name = "Airfields"\ngroup = "Air"\nshape = "reference"\ntier = "updated"\nformat = "csv"\nurl = "http://127.0.0.1:${STUB}/redirect"\nevery = "7d"\nlicence = "Public domain"\nattribution = "Stub OurAirports"
[fields]\nid = "ident"\nname = "name"\nkind = "type"\nlat = "latitude_deg"\nlon = "longitude_deg"
[[layers]]\nid = "airports"\nname = "Airports"\nstyle = "point"\nmatch = { type = ["large_airport", "medium_airport"] }\ntags = [["IATA", "iata_code"]]
[[layers]]\nid = "heliports"\nname = "Heliports"\nstyle = "point"\nmatch = { type = ["heliport"] }`,
  ),
  keyed: file(
    'keyed',
    `name = "Ships"\ngroup = "Sea"\nshape = "live"\ntier = "perishable"\nformat = "geojson"\nurl = "http://127.0.0.1:${STUB}/ships?key={key}"\nkey_env = "C2_SIM_SOURCES_NO_SUCH_KEY"\nlicence = "x"\nattribution = "x"
[[layers]]\nid = "ships"\nname = "Ships"\nstyle = "point"`,
  ),
  broken: file(
    'broken',
    `name = "Broken"\ngroup = "Hazards"\nshape = "live"\ntier = "perishable"\nformat = "geojson"\nurl = "http://127.0.0.1:${STUB}/busy"\nevery = "30s"\nlicence = "x"\nattribution = "x"
[[layers]]\nid = "b"\nname = "Broken"\nstyle = "point"`,
  ),
  wrong: 'id = "wrong"\nname = "Wrong"\nformat = "shapefile"\n',
  sigmet: briefing('sigmet', 'awc-isigmet', 'isigmet', 'sigmets', 'area'),
  pirep: briefing('pirep', 'awc-aircraftreports', 'reports.csv', 'pireps', 'point'),
  taf: briefing('taf', 'awc-taf', 'tafs.xml', 'tafs', 'point'),
}

let ok = true
const check = (label: string, pass: boolean, detail = '') => {
  console.log(`${pass ? 'pass' : 'FAIL'}  ${label}${detail ? `  ${detail}` : ''}`)
  ok &&= pass
}

const served: string[] = []
const stub = createServer((req, res) => {
  served.push(req.url ?? '')
  if (req.url === '/metar.geojson') return res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(REPORTS))
  if (req.url === '/redirect') return res.writeHead(302, { location: '/airfields.csv' }).end()
  if (req.url === '/airfields.csv') return res.writeHead(200, { 'content-type': 'text/csv' }).end(AIRFIELDS)
  if (req.url === '/busy') return res.writeHead(502).end('busy')
  if (req.url === '/isigmet') return res.writeHead(200, { 'content-type': 'application/json' }).end(SIGMETS())
  if (req.url === '/reports.csv') return res.writeHead(200, { 'content-type': 'text/csv' }).end(REPORTS_CSV)
  if (req.url === '/tafs.xml') return res.writeHead(200, { 'content-type': 'application/xml' }).end(TAFS)
  res.writeHead(404).end()
})
await new Promise<void>((r) => stub.listen(STUB, '127.0.0.1', r))

const dir = mkdtempSync(join(tmpdir(), 'c2-sources-'))
for (const [name, text] of Object.entries(FILES)) writeFileSync(join(dir, `${name}.toml`), text)
delete process.env.C2_SIM_SOURCES_NO_SUCH_KEY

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
  await until('every source on the operator node', 30_000, () => ['metar', 'airfields', 'keyed', 'broken', 'wrong'].every((id) => source(id)))
  await until('weather fetched', 30_000, () => source('metar')?.state === SourceState.OK)
  await until('airfields fetched', 30_000, () => source('airfields')?.state === SourceState.OK && source('airfields')!.layers[0].snapshotParts.length > 0)
  await until('the broken one tried', 30_000, () => source('broken')?.state === SourceState.UNREACHABLE)

  const q = source('metar')!
  check('a live source is working, with its count and licence', q.itemCount === 2 && q.layers[0].count === 2 && q.licence === 'Public domain', `${q.itemCount} items`)
  check('the wrong file is refused, saying why', source('wrong')!.state === SourceState.REFUSED && /missing field|isn't one we read/.test(source('wrong')!.error), source('wrong')!.error)
  check('a source whose key is missing needs it, and nothing was fetched', source('keyed')!.state === SourceState.NEEDS_KEY && !served.some((u) => u.startsWith('/ships')))
  check('a failing server leaves the source unreachable with the reason', /502/.test(source('broken')!.error), source('broken')!.error)

  const features = () => [...held.values()].filter((e) => e.ontology?.template === Template.FEATURE && e.feature?.sourceId === 'src-metar')
  await until('live items on the operator node', 20_000, () => features().length >= 2).catch(() => {})
  const items = features()
  const scel = items.find((e) => e.entityId === 'metar.SCEL')
  const tag = (e: Entity | undefined, k: string) => e?.feature?.tags.find((t) => t.key === k)?.value
  check('live items arrive as features, matched to their layer', items.length === 2 && !items.some((e) => e.entityId === 'metar.X1'), items.map((e) => e.entityId).join(', '))
  check('an item carries its name, kind, time, place and tags', scel?.aliases?.name === 'SCEL' && scel.feature?.kind === 'IFR' && tag(scel, 'Report')?.startsWith('SPECI SCEL') === true && tag(scel, 'Elevation m') === '474' && scel.location?.position?.latDeg === -33.393 && Number(scel.feature?.observedTime?.seconds) > 0)
  const expiresIn = scel?.expiryTime ? Number(scel.expiryTime.seconds) * 1000 - Date.now() : 0
  check('a live item expires unless heard again (at least 15 min)', expiresIn > 14 * 60_000 && expiresIn < 16 * 60_000, `${Math.round(expiresIn / 60_000)} min`)

  // The snapshot, fetched through the operator node, which gets it from the gateway.
  const a = source('airfields')!
  const parts = a.layers.find((l) => l.id === 'airports')!.snapshotParts
  const res = await fetch(`http://localhost:${OPS.port}/objects/${parts[0]}`, { headers: { origin: 'http://localhost:5173' } })
  const body = new Uint8Array(await res.arrayBuffer())
  const shapes = featureSetToItems(fromBinary(FeatureSetSchema, body))
  check('a reference layer is a snapshot, fetched from the gateway through the operator node', res.ok && shapes.length === 2 && shapes.map((s) => s.name).includes('Marrakesh Menara Airport'), shapes.map((s) => s.name).join(', '))
  check('only its own layer is in it', a.layers.find((l) => l.id === 'heliports')!.count === 1 && !shapes.some((s) => s.kind === 'heliport'))
  check('a snapshot item keeps its position to a millionth of a degree', shapes.some((s) => Math.abs(s.coords[0][0] - 31.6069) < 1e-6 && Math.abs(s.coords[0][1] + 8.0363) < 1e-6))
  check('a page on this machine may read it', res.headers.get('access-control-allow-origin') === 'http://localhost:5173')
  const other = await fetch(`http://localhost:${OPS.port}/objects/${parts[0]}`, { headers: { origin: 'https://example.org' } })
  check('a page from anywhere else may not', !other.headers.get('access-control-allow-origin'))

  // The briefing (WEATHER_PLAN step 4).
  const sigmet = await until('the SIGMET on the operator node', 40_000, () => [...held.values()].find((e) => e.feature?.hazard?.product === 'SIGMET'))
  const h = sigmet.feature!.hazard!
  check('a SIGMET arrives as its volume: area, levels, validity and movement', h.kind === 'TS' && h.area.length === 4 && h.baseM === 0 && Math.abs(h.topM - 12_192) < 1 && Math.abs(h.movingToDeg - 45) < 1e-9 && Number(h.validTo?.seconds) === nowS + 7200 && tag(sigmet, 'Report')?.startsWith('GMMM SIGMET') === true, `${h.kind} ${h.area.length} pts ${h.topM.toFixed(0)} m to ${h.movingToDeg}°`)
  const pirep = await until('the PIREP', 30_000, () => [...held.values()].find((e) => e.feature?.hazard?.product === 'PIREP')).catch(() => undefined)
  check('a PIREP of moderate turbulence is a hazard an hour long round its level', pirep?.feature?.hazard?.kind === 'TURB' && pirep.feature.hazard.severity === 'MOD' && Math.abs(pirep.feature.hazard.baseM - 11_000 * 0.3048) < 1, pirep?.aliases?.name)
  const taf = await until('the TAF', 30_000, () => held.get('taf.GMMX')).catch(() => undefined)
  check('a TAF is its raw text, then each change group decoded', tag(taf, 'Report')?.startsWith('TAF GMMX') === true && tag(taf, 'TEMPO 05 20Z–06 00Z') === '2.49 SM · TSRA · BKN 020', taf?.feature?.tags.map((t) => t.key).join(', '))
  const bravo = idOf('BRAVO-2')
  const raised = await until('BRAVO-2 in the SIGMET', 30_000, () => held.get(bravo)?.problems?.problems.find((p) => p.what === 'In SIGMET TS')).catch(() => undefined)
  check("an asset inside a hazard's volume has it as a warning", raised?.level === 2 && /SFC–FL400/.test(raised.detail), `${raised?.what} · ${raised?.detail}`)
  sigmetListed = false
  const gone = await until('the SIGMET withdrawn', 60_000, () => !held.has(sigmet.entityId)).then(() => true, () => false)
  check('a SIGMET the feed stops listing is taken down at once, not left to expire', gone)
  const cleared = await until("BRAVO-2's problem cleared", 15_000, () => !held.get(bravo)?.problems?.problems.some((p) => p.what === 'In SIGMET TS')).then(() => true, () => false)
  check('and the asset no longer has it', cleared)
  client.close()
} catch (e) {
  check('ran to the end', false, String(e))
} finally {
  await mesh.stop()
  stub.close()
}
console.log(ok ? 'sim:sources passed' : 'sim:sources FAILED')
process.exit(ok ? 0 : 1)
