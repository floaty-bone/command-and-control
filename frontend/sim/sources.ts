import { createServer } from 'node:http'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fromBinary } from '@bufbuild/protobuf'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { FeatureSetSchema, SourceState } from '../src/gen/c2/v1alpha/source_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { featureSetToItems } from '../src/proto/convert'
import { startMesh, until } from './testMesh'

/**
 * `npm run sim:sources` (DATA_SOURCES_PLAN step 1): a gateway on a mesh of its own, fetching five source files from a
 * stub server on this machine (no internet): airfield weather reports (live GeoJSON), airfields (a CSV snapshot), one whose key
 * isn't set, one whose server fails, and one whose file is wrong. Checks, through an operator node linked to it,
 * that every source arrives in the state it should, live items with their tags and expiry, and a layer's snapshot
 * fetched from the gateway as objects a page on this machine may read and no other.
 */

declare const process: { env: Record<string, string | undefined>; exit: (code: number) => never }

const GW = { id: 'gw-s', role: 'gateway' as const, port: 7205, zenoh: 7565 }
const OPS = { id: 'ops-s', role: 'operator' as const, port: 7206, zenoh: 7566 }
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

const file = (id: string, body: string) => [`id = "${id}"`, body].join('\n')
const FILES: Record<string, string> = {
  metar: file(
    'metar',
    `name = "Airfield weather"
group = "Flight weather"
shape = "live"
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
    `name = "Airfields"\ngroup = "Air"\nshape = "reference"\nformat = "csv"\nurl = "http://127.0.0.1:${STUB}/redirect"\nevery = "7d"\nlicence = "Public domain"\nattribution = "Stub OurAirports"
[fields]\nid = "ident"\nname = "name"\nkind = "type"\nlat = "latitude_deg"\nlon = "longitude_deg"
[[layers]]\nid = "airports"\nname = "Airports"\nstyle = "point"\nmatch = { type = ["large_airport", "medium_airport"] }\ntags = [["IATA", "iata_code"]]
[[layers]]\nid = "heliports"\nname = "Heliports"\nstyle = "point"\nmatch = { type = ["heliport"] }`,
  ),
  keyed: file(
    'keyed',
    `name = "Ships"\ngroup = "Sea"\nshape = "live"\nformat = "geojson"\nurl = "http://127.0.0.1:${STUB}/ships?key={key}"\nkey_env = "C2_SIM_SOURCES_NO_SUCH_KEY"\nlicence = "x"\nattribution = "x"
[[layers]]\nid = "ships"\nname = "Ships"\nstyle = "point"`,
  ),
  broken: file(
    'broken',
    `name = "Broken"\ngroup = "Hazards"\nshape = "live"\nformat = "geojson"\nurl = "http://127.0.0.1:${STUB}/busy"\nevery = "30s"\nlicence = "x"\nattribution = "x"
[[layers]]\nid = "b"\nname = "Broken"\nstyle = "point"`,
  ),
  wrong: 'id = "wrong"\nname = "Wrong"\nformat = "shapefile"\n',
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

  const features = () => [...held.values()].filter((e) => e.ontology?.template === Template.FEATURE)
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
  client.close()
} catch (e) {
  check('ran to the end', false, String(e))
} finally {
  await mesh.stop()
  stub.close()
}
console.log(ok ? 'sim:sources passed' : 'sim:sources FAILED')
process.exit(ok ? 0 : 1)
