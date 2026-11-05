/**
 * A weather tile (WEATHER_PLAN.md), as the gateway writes it (`c2-wx`): one model run's grid over a square of the
 * lattice and a block of forecast hours, every field quantised to its precision, each value predicted from its
 * neighbour, deflated. Decoded here with the platform's own inflate, no library.
 */

export interface WxField {
  name: string
  unit: string
  perLevel: boolean
  /** `[step][level][lat][lon]` (one level for a surface field), NaN where missing. */
  values: Float32Array
}

export interface WxTile {
  model: string
  runMs: number
  lat0: number
  lon0: number
  dlat: number
  dlon: number
  nlat: number
  nlon: number
  steps: number[]
  levels: number[]
  fields: WxField[]
}

async function inflateRaw(bytes: Uint8Array): Promise<Uint8Array> {
  const stream = new Blob([bytes as BlobPart]).stream().pipeThrough(new DecompressionStream('deflate-raw'))
  return new Uint8Array(await new Response(stream).arrayBuffer())
}

/**
 * A tile's fields, or only those named in `want` (a map layer reads one or two of its twenty): the rest are skipped
 * without being decoded.
 */
export async function decodeWxTile(bytes: Uint8Array, want?: ReadonlySet<string>): Promise<WxTile> {
  if (bytes.length < 5 || String.fromCharCode(...bytes.slice(0, 4)) !== 'C2WX') throw new Error('not a weather tile')
  if (bytes[4] !== 2) throw new Error(`tile version ${bytes[4]} isn't read here`)
  const body = await inflateRaw(bytes.subarray(5))
  const v = new DataView(body.buffer, body.byteOffset, body.byteLength)
  let at = 0
  const u8 = () => v.getUint8(at++)
  const u16 = () => ((at += 2), v.getUint16(at - 2, true))
  const f32 = () => ((at += 4), v.getFloat32(at - 4, true))
  const str = () => {
    const n = u8()
    const s = new TextDecoder().decode(body.subarray(at, at + n))
    at += n
    return s
  }
  const model = str()
  const runMs = Number(v.getBigInt64(at, true))
  at += 8
  const lat0 = f32(), lon0 = f32(), dlat = f32(), dlon = f32()
  const nlat = u16(), nlon = u16()
  const steps = Array.from({ length: u16() }, u16)
  const levels = Array.from({ length: u16() }, u16)
  const heads = Array.from({ length: u16() }, () => ({ name: str(), unit: str(), perLevel: u8() !== 0, scale: f32(), offset: f32(), missing: u8() !== 0 }))
  const plane = nlat * nlon
  const fields: WxField[] = []
  for (const h of heads) {
    const n = steps.length * (h.perLevel ? levels.length : 1) * nlat * nlon
    const bits = h.missing ? body.subarray(at, (at += Math.ceil(n / 8))) : null
    const lo = body.subarray(at, (at += n))
    const hi = body.subarray(at, (at += n))
    if (want && !want.has(h.name)) continue
    // Each code is zigzag(q − prediction): the q before it in the row, the one above for a row's first, 0 for a
    // plane's first. A missing value's q is its prediction.
    const q = new Int16Array(n)
    const values = new Float32Array(n)
    for (let k = 0; k < n; k++) {
      const p = k % plane
      const pred = p % nlon > 0 ? q[k - 1] : p >= nlon ? q[k - nlon] : 0
      const c = lo[k] | (hi[k] << 8)
      q[k] = pred + ((c >>> 1) ^ -(c & 1))
      values[k] = bits && bits[k >> 3] & (1 << (k & 7)) ? NaN : h.offset + h.scale * q[k]
    }
    fields.push({ name: h.name, unit: h.unit, perLevel: h.perLevel, values })
  }
  if (at !== body.length) throw new Error('tile has trailing bytes')
  return { model, runMs, lat0, lon0, dlat, dlon, nlat, nlon, steps, levels, fields }
}

/** A field's value at a grid point; NaN where missing or not there. */
export function wxAt(t: WxTile, name: string, step: number, level: number, i: number, j: number): number {
  const f = t.fields.find((x) => x.name === name)
  if (!f || i < 0 || j < 0 || i >= t.nlat || j >= t.nlon) return NaN
  const nlev = f.perLevel ? t.levels.length : 1
  return f.values[((step * nlev + (f.perLevel ? level : 0)) * t.nlat + i) * t.nlon + j]
}
