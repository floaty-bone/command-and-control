/**
 * The geoid: how far mean sea level is above the WGS-84 ellipsoid, N, so that height above sea level = HAE − N
 * (GEODESY_PLAN step 1). The same EGM96 15′ grid the node embeds (`geodesy/egm96-15.pgm`, `c2_route::geoid`), read
 * the same way (bilinear, longitude wrapped, latitude held to ±90°), so the two can never disagree.
 *
 * Inside the app and the simulator every height is above sea level, as the map's terrain is; a `Position` on the wire
 * is HAE. `proto/convert.ts` converts where one crosses. The grid is loaded once before anything converts: the app
 * fetches it (`main.tsx`); in the simulator and the checks it is read from disk the first time it is needed.
 */

interface Grid {
  width: number
  height: number
  offset: number
  scale: number
  data: DataView
}

let grid: Grid | null = null

/** Reads the PGM: its size, the `# Offset` and `# Scale` comments, and the big-endian 16-bit samples after them. */
export function loadGeoid(bytes: ArrayBuffer | Uint8Array) {
  const u8 = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes)
  let pos = 0
  const tokens: string[] = []
  let offset: number | null = null
  let scale: number | null = null
  const ws = (c: number) => c === 0x20 || c === 0x0a || c === 0x0d || c === 0x09
  while (tokens.length < 4) {
    while (ws(u8[pos])) pos++
    if (u8[pos] === 0x23) {
      let end = pos
      while (u8[end] !== 0x0a) end++
      const line = new TextDecoder().decode(u8.subarray(pos + 1, end)).trim()
      if (line.startsWith('Offset')) offset = Number(line.slice(6))
      if (line.startsWith('Scale')) scale = Number(line.slice(5))
      pos = end + 1
      continue
    }
    let end = pos
    while (!ws(u8[end])) end++
    tokens.push(new TextDecoder().decode(u8.subarray(pos, end)))
    pos = end
  }
  const [magic, w, h, max] = tokens
  const width = Number(w)
  const height = Number(h)
  if (magic !== 'P5' || max !== '65535' || offset === null || scale === null) throw new Error('not the geoid PGM')
  const start = pos + 1
  if (u8.length - start !== 2 * width * height) throw new Error('the geoid PGM is cut short')
  grid = { width, height, offset, scale, data: new DataView(u8.buffer, u8.byteOffset + start, 2 * width * height) }
}

export const geoidLoaded = () => grid !== null

function g(): Grid {
  if (!grid) loadFromDisk()
  if (!grid) throw new Error('The geoid is not loaded: load it before converting heights (loadGeoid)')
  return grid
}

/**
 * In Node (the simulator, the checks), the grid is read from disk the first time it is needed: `geodesy/egm96-15.pgm`,
 * looked for upward from where the script runs. In the browser this does nothing; `main.tsx` loads it.
 */
function loadFromDisk() {
  const proc = (globalThis as { process?: { cwd(): string; getBuiltinModule?(id: string): unknown } }).process
  const fs = proc?.getBuiltinModule?.('node:fs') as { existsSync(p: string): boolean; readFileSync(p: string): Uint8Array } | undefined
  const path = proc?.getBuiltinModule?.('node:path') as { join(...p: string[]): string; dirname(p: string): string } | undefined
  if (!proc || !fs || !path) return
  for (let dir = proc.cwd(); ; dir = path.dirname(dir)) {
    const p = path.join(dir, 'geodesy', 'egm96-15.pgm')
    if (fs.existsSync(p)) return loadGeoid(fs.readFileSync(p))
    if (path.dirname(dir) === dir) return
  }
}

const at = (gr: Grid, row: number, col: number) => gr.offset + gr.scale * gr.data.getUint16(2 * (row * gr.width + col), false)

/** The geoid's height above the WGS-84 ellipsoid at a point, metres. */
export function undulation(lat: number, lon: number): number {
  const gr = g()
  const stepX = 360 / gr.width
  const stepY = 180 / (gr.height - 1)
  const fx = (((lon % 360) + 360) % 360) / stepX
  const fy = (90 - Math.max(-90, Math.min(90, lat))) / stepY
  const ix = Math.floor(fx) % gr.width
  const iy = Math.min(Math.floor(fy), gr.height - 2)
  const tx = fx - Math.floor(fx)
  const ty = fy - iy
  const ix1 = (ix + 1) % gr.width
  const top = at(gr, iy, ix) * (1 - tx) + at(gr, iy, ix1) * tx
  const bottom = at(gr, iy + 1, ix) * (1 - tx) + at(gr, iy + 1, ix1) * tx
  return top * (1 - ty) + bottom * ty
}

/** Height above mean sea level of a height above the ellipsoid. */
export const msl = (lat: number, lon: number, hae: number) => hae - undulation(lat, lon)

/** Height above the ellipsoid of a height above mean sea level. */
export const hae = (lat: number, lon: number, msl: number) => msl + undulation(lat, lon)
