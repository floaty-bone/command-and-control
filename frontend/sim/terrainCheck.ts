import { inflateSync } from 'node:zlib'
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { fromBinary } from '@bufbuild/protobuf'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import type { Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { EditionSchema, SheetListSchema } from '../src/gen/c2/v1alpha/source_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { sleep, startMesh } from './testMesh'

/**
 * One terrain, checked (TERRAIN_PLAN.md step 5), the map's half: `npm run check:terrain` (after the planner's half,
 * `node/c2-node/examples/terrain_check.rs`). At the same 100 seeded points in the High Atlas:
 *
 * - every zoom the map draws comes from the node: zoom 0–14 tiles over the points are served whole;
 * - a zoom-14 tile's pixel is the node's TerrainAt at that pixel, within the encoding's step (1/256 m);
 * - the map's `heightAt` (the tile resampled to Cesium's 129 samples as the browser's worker does, then read between
 *   them) is TerrainAt at the point within its mesh: the mesh's vertices are every ~16 m at zoom 14, read linearly
 *   between, so a few metres on steep ground (TERRAIN_PLAN step 4 measured 1.6 m at worst).
 *
 * And the terrain is signed (CRITICAL_DATA_PLAN.md step 2): the source carries an edition its node signed, whose
 * sheets, fetched by their hashes, list exactly the squares served, made from GLO-30 files named with their MD5.
 *
 * On a node of its own with the terrain store (port 7240; needs geodesy/egm2008-1.pgm and node/terrain-store), or on a
 * running one with `C2_TERRAIN_PORT=7070`. `C2_NODE_BIN` uses another build.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

const BOX = { south: 30.9, north: 31.3, west: -8.2, east: -7.6 }
const Z = 14
const SIZE = 256
const SAMPLES = 129
/** heightAt within its mesh: the most it may stand off the ground at a point, m. */
const MESH_M = 5

/** The same points as the planner's half (xorshift, same seed). */
function points(n: number): [number, number][] {
  let s = 0x9e3779b97f4a7c15n
  const mask = (1n << 64n) - 1n
  const next = () => {
    s ^= (s << 13n) & mask
    s ^= s >> 7n
    s ^= (s << 17n) & mask
    return Number(s >> 11n) / 2 ** 53
  }
  return Array.from({ length: n }, () => {
    const lat = BOX.south + (BOX.north - BOX.south) * next()
    const lon = BOX.west + (BOX.east - BOX.west) * next()
    return [lat, lon] as [number, number]
  })
}

/** A PNG's 8-bit RGB pixels, as the node writes them (non-interlaced; any of the five filters). */
function decodePng(buf: Uint8Array): Uint8Array {
  const view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength)
  let at = 8
  let width = 0
  let height = 0
  const idat: Uint8Array[] = []
  while (at < buf.length) {
    const len = view.getUint32(at)
    const type = String.fromCharCode(...buf.subarray(at + 4, at + 8))
    const data = buf.subarray(at + 8, at + 8 + len)
    if (type === 'IHDR') {
      width = view.getUint32(at + 8)
      height = view.getUint32(at + 12)
      if (data[8] !== 8 || data[9] !== 2 || data[12] !== 0) throw new Error('not 8-bit RGB, non-interlaced')
    } else if (type === 'IDAT') idat.push(data)
    at += 12 + len
  }
  const raw = inflateSync(Buffer.concat(idat))
  const bpp = 3
  const stride = width * bpp
  const out = new Uint8Array(stride * height)
  for (let y = 0; y < height; y++) {
    const f = raw[y * (stride + 1)]
    const line = raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1))
    for (let x = 0; x < stride; x++) {
      const a = x >= bpp ? out[y * stride + x - bpp] : 0
      const b = y > 0 ? out[(y - 1) * stride + x] : 0
      const c = x >= bpp && y > 0 ? out[(y - 1) * stride + x - bpp] : 0
      const p = a + b - c
      const pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c)
      const pred = f === 0 ? 0 : f === 1 ? a : f === 2 ? b : f === 3 ? (a + b) >> 1 : pa <= pb && pa <= pc ? a : pb <= pc ? b : c
      out[y * stride + x] = (line[x] + pred) & 255
    }
  }
  return out
}

const tileOf = (lat: number, lon: number, z: number) => {
  const n = 2 ** z
  const r = (lat * Math.PI) / 180
  return { fx: ((lon + 180) / 360) * n, fy: ((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * n }
}
const latOf = (my: number, n: number) => (Math.atan(Math.sinh(Math.PI * (1 - (2 * my) / n))) * 180) / Math.PI

async function main() {
  const own = !process.env.C2_TERRAIN_PORT
  const port = Number(process.env.C2_TERRAIN_PORT ?? 7240)
  let stop = async () => {}
  if (own) {
    const sources = mkdtempSync(join(tmpdir(), 'c2-terrain-src-'))
    writeFileSync(join(sources, 'terrain.toml'), readFileSync('../node/sources/terrain.toml'))
    const mesh = await startMesh([
      {
        id: 'ops-c',
        role: 'operator',
        port,
        zenoh: 7670,
        args: ['--sources', sources, '--terrain-store', '../node/terrain-store', '--egm2008', '../geodesy/egm2008-1.pgm'],
      },
    ])
    stop = () => mesh.stop()
  }
  let failed = 0
  const check = (ok: boolean, what: string, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'}  ${what}${detail ? `: ${detail}` : ''}`)
    if (!ok) failed++
  }
  try {
    const client = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name: 'terrain-check' })
    let terrain: Entity | undefined
    client.onEntity = (_, e) => {
      if (e.entityId === 'src-terrain') terrain = e
    }
    await client.connect()
    await client.subscribe({ templates: [], rateLimitMs: 0 })
    const http = `http://localhost:${port}/terrain`
    const startedAt = Date.now()
    /** A tile, waited for while the node makes it (503); its pixels and whether it is whole. */
    const tile = async (z: number, x: number, y: number) => {
      const began = Date.now()
      for (;;) {
        const r = await fetch(`${http}/${z}/${x}/${y}.png?check=${Date.now()}`)
        if (r.ok) return { px: decodePng(new Uint8Array(await r.arrayBuffer())), whole: r.headers.get('x-terrain') !== 'partial' }
        // 404 until the node's terrain source is up: a source starts 10 s after its node (the lease's settle).
        const waiting = r.status === 503 || (r.status === 404 && Date.now() - startedAt < 60_000)
        if (!waiting || Date.now() - began > 600_000) throw new Error(`${r.status} for ${z}/${x}/${y}`)
        await sleep(2_000)
      }
    }
    const height = (px: Uint8Array, i: number) => px[i * 3] * 256 + px[i * 3 + 1] + px[i * 3 + 2] / 256 - 32768
    const pts = points(100)

    // Every zoom from the node, over the Atlas.
    const zooms: string[] = []
    for (let z = 0; z <= Z; z++) {
      const { fx, fy } = tileOf(31.06, -7.92, z)
      const t = await tile(z, Math.floor(fx), Math.floor(fy))
      if (!t.whole) zooms.push(`${z} partial`)
    }
    check(zooms.length === 0, 'every zoom 0–14 over the Atlas is served whole by the node', zooms.join(', '))

    const tiles = new Map<string, Uint8Array>()
    const get = async (x: number, y: number) => {
      const k = `${x}/${y}`
      if (!tiles.has(k)) tiles.set(k, (await tile(Z, x, y)).px)
      return tiles.get(k)!
    }
    const n = 2 ** Z
    // The tiles' pixels against TerrainAt at each pixel.
    const pixelAt: { lat: number; lon: number; got: number }[] = []
    for (const [lat, lon] of pts) {
      const { fx, fy } = tileOf(lat, lon, Z)
      const x = Math.floor(fx), y = Math.floor(fy)
      const px = await get(x, y)
      const col = Math.round((fx - x) * (SIZE - 1)), row = Math.round((fy - y) * (SIZE - 1))
      pixelAt.push({ lat: latOf(y + row / (SIZE - 1), n), lon: ((x + col / (SIZE - 1)) / n) * 360 - 180, got: height(px, row * SIZE + col) })
    }
    const atPixels = await client.query({ body: { case: 'terrainAt', value: { points: pixelAt.map((p) => ({ latDeg: p.lat, lonDeg: p.lon })) } } })
    let worstPixel = 0
    pixelAt.forEach((p, i) => {
      const t = atPixels.terrain[i]
      // As the node draws it: the sea at 0, land kept off it (none of it here, in the Atlas).
      const want = t.waterCode === 1 ? 0 : t.elevationM > -5 && t.elevationM < 1 ? 1 : t.elevationM
      worstPixel = Math.max(worstPixel, t.held ? Math.abs(p.got - want) : Infinity)
    })
    check(worstPixel <= 0.5 / 256 + 1e-4, `zoom ${Z}: 100 pixels are TerrainAt there, within the encoding's step`, `worst ${worstPixel.toFixed(4)} m`)

    // The map's heightAt: the browser worker's resampling (edge to edge, 129 samples), then read between samples.
    const at = await client.query({ body: { case: 'terrainAt', value: { points: pts.map(([latDeg, lonDeg]) => ({ latDeg, lonDeg })) } } })
    const diffs: number[] = []
    for (let k = 0; k < pts.length; k++) {
      const [lat, lon] = pts[k]
      const { fx, fy } = tileOf(lat, lon, Z)
      const x = Math.floor(fx), y = Math.floor(fy)
      const px = await get(x, y)
      const sample = (row: number, col: number) => {
        const step = (SIZE - 1) / (SAMPLES - 1)
        const sy = row * step, sx = col * step
        const r0 = Math.min(SIZE - 2, Math.floor(sy)), c0 = Math.min(SIZE - 2, Math.floor(sx))
        const v = sy - r0, u = sx - c0
        const h = (r: number, c: number) => height(px, r * SIZE + c)
        const top = h(r0, c0) + (h(r0, c0 + 1) - h(r0, c0)) * u
        const bottom = h(r0 + 1, c0) + (h(r0 + 1, c0 + 1) - h(r0 + 1, c0)) * u
        return top + (bottom - top) * v
      }
      const col = (fx - x) * (SAMPLES - 1), row = (fy - y) * (SAMPLES - 1)
      const c0 = Math.min(SAMPLES - 2, Math.floor(col)), r0 = Math.min(SAMPLES - 2, Math.floor(row))
      const u = col - c0, v = row - r0
      const top = sample(r0, c0) + (sample(r0, c0 + 1) - sample(r0, c0)) * u
      const bottom = sample(r0 + 1, c0) + (sample(r0 + 1, c0 + 1) - sample(r0 + 1, c0)) * u
      diffs.push(Math.abs(top + (bottom - top) * v - at.terrain[k].elevationM))
    }
    diffs.sort((a, b) => a - b)
    check(
      diffs[diffs.length - 1] <= MESH_M,
      `the map's heightAt is TerrainAt within its mesh at 100 points (≤ ${MESH_M} m)`,
      `median ${diffs[50].toFixed(2)} m, worst ${diffs[diffs.length - 1].toFixed(2)} m`,
    )

    // The terrain served came in an edition (CRITICAL_DATA_PLAN.md step 2).
    const end = Date.now() + 30_000
    const squares = () => terrain?.source?.terrain?.tiles.length ?? 0
    while (Date.now() < end && !(terrain?.source?.editions.length && squares() > 0)) await sleep(500)
    const signed = terrain?.source?.editions[0]
    if (!signed) check(false, 'the terrain source carries a signed edition')
    else {
      const e = fromBinary(EditionSchema, signed.edition)
      const listed: string[] = []
      for (const sheet of e.sheets) {
        const r = await fetch(`http://localhost:${port}/objects/${sheet.objectId}`, { headers: { origin: 'http://localhost:5173' } })
        const list = fromBinary(SheetListSchema, new Uint8Array(await r.arrayBuffer()))
        if (list.parts.length !== sheet.parts) listed.push('a sheet with another count')
        listed.push(...list.parts.map((p) => p.objectId))
      }
      const served = new Set(terrain!.source!.terrain!.tiles.map((t) => t.objectId))
      const same = listed.length === served.size && listed.every((id) => served.has(id))
      const md5 = e.inputs.filter((i) => /\/DEM\.tif md5:[0-9a-f]{32}$/.test(i))
      check(
        e.madeBy === (own ? 'ops-c' : e.madeBy) && same && md5.length > 0,
        'the terrain is signed: its edition lists every square served, from GLO-30 files named with their MD5',
        `${e.version} r${e.revision} by ${e.madeBy}: ${e.sheets.length} sheets, ${listed.length} squares (${served.size} served), ${md5.length} DEM files`,
      )
    }
    client.close()
  } finally {
    await stop()
  }
  if (failed) {
    console.log(`${failed} failed`)
    process.exit(1)
  }
  console.log('the map draws the terrain the planner reads')
  process.exit(0)
}

main().catch((e) => {
  console.error(e)
  process.exit(1)
})
