/// <reference lib="webworker" />
import type { WeatherRun } from '../../data/sources'
import { setObjectBase, WxFrame } from './wxData'
import { fieldById, scaled, windAt, type FieldId } from './wxFields'

/**
 * The weather's worker: it holds the tiles and the frames read from them, and does all the work of drawing them,
 * so the map keeps moving while a layer comes in or the time is stepped. Fetching and decoding a layer (radar is
 * some 70 squares of 501 × 501) and turning it into the pictures the globe's shader draws (a million points read)
 * took seconds on the page's thread, in slices between the globe's frames; here it runs without stopping, and the
 * page only puts the finished picture on the globe. The page asks by message (`WxAsk`) and is answered by its `seq`.
 */

export type WxAsk =
  | { kind: 'frame'; seq: number; base: string; run: WeatherRun; timeMs: number; overlays: WeatherRun[]; names: string[]; previous: number | null; keep: number[] }
  | { kind: 'prefetch'; run: WeatherRun; timeMs: number; overlays: WeatherRun[]; names: string[] }
  | { kind: 'picture'; seq: number; gen: number; frame: number; field: FieldId; levelM: number; box: [number, number, number, number]; res: number; view: [number, number, number, number] | null }
  | { kind: 'cancel'; gen: number }
  | {
      kind: 'prepare'
      run: WeatherRun
      /** The times to make pictures for, nearest first. */
      times: number[]
      overlays: WeatherRun[]
      names: string[]
      field: FieldId
      levelM: number
      pictures: { box: [number, number, number, number]; res: number; view: [number, number, number, number] | null }[]
    }
  | { kind: 'wind'; seq: number; frame: number; levelM: number; lats: Float32Array; lons: Float32Array; view: [number, number, number, number] | null }
  | { kind: 'probe'; seq: number; frame: number; field: FieldId | null; wind: boolean; levelM: number; lat: number; lon: number; view: [number, number, number, number] | null }

/** What the page knows of a frame: its id, to ask about it, and what the strip says of it. */
export interface FrameInfo {
  id: number
  model: string
  runMs: number
  timeMs: number
  hour: number
}

export interface Picture {
  width: number
  height: number
  /** RGBA: red (and green, blue) the value on the field's 0–1 scale, alpha whether there is one. */
  data: Uint8ClampedArray
}

export interface ProbeAnswer {
  wind: [number, number] | null
  value: number
  /** Which grid the field's value is from: a regional one's name, or the model's. */
  source: string
  /** The surface where the pointer is (WEATHER_PLAN.md step 4): 10 m wind, gust, ceiling and visibility, and the
   *  grid they are from (RTMA's analysis, HRRR, or the model). */
  surface: { u: number; v: number; gust: number; ceilM: number; visM: number; source: string } | null
}

const frames = new Map<number, WxFrame>()
/** What each frame was read from, so a picture of it made ahead is found again. */
const specs = new Map<number, string>()
/** Pictures asked for under an older drawing than this are dropped. */
let current = 0

/**
 * Pictures made ahead for the hours either side of the one shown, as the camera stands: stepping to one puts it on
 * the globe at once. By what the frame is read from, the field, the height and the box.
 */
const prepared = new Map<string, Picture | null>()
const MAX_PREPARED = 8
/** Asks the page is waiting on: making pictures ahead stops for them, and is dropped. */
let waitingOn = 0
let prepareGen = 0

const specOf = (run: WeatherRun, timeMs: number, overlays: WeatherRun[], names: string[]) =>
  [run, ...overlays].map((r) => `${r.model}|${r.runMs}|${r.tiles.length}|${r.pending}`).join(';') + `|${timeMs}|${[...names].sort().join(',')}`
const pictureKey = (spec: string, field: string, levelM: number, box: number[], res: number, view: number[] | null) =>
  `${spec}|${field}|${levelM}|${box.join(',')}|${res}|${view ? view.join(',') : 'world'}`
const keep = (k: string, p: Picture | null) => {
  prepared.delete(k)
  prepared.set(k, p)
  while (prepared.size > MAX_PREPARED) prepared.delete(prepared.keys().next().value as string)
}

const reply = (msg: object, transfer: Transferable[] = []) => (self as unknown as Worker).postMessage(msg, transfer)

self.onmessage = async (e: MessageEvent<WxAsk>) => {
  const m = e.data
  switch (m.kind) {
    case 'frame': {
      setObjectBase(m.base)
      const names = new Set(m.names)
      waitingOn++
      try {
        const f = await WxFrame.load(m.run, m.timeMs, m.overlays, m.previous === null ? null : (frames.get(m.previous) ?? null), names)
        for (const id of [...frames.keys()]) {
          if (m.keep.includes(id)) continue
          frames.delete(id)
          specs.delete(id)
        }
        if (f) {
          frames.set(m.seq, f)
          specs.set(m.seq, specOf(m.run, m.timeMs, m.overlays, m.names))
        }
        const info: FrameInfo | null = f ? { id: m.seq, model: f.model, runMs: f.runMs, timeMs: f.timeMs, hour: f.hour } : null
        reply({ seq: m.seq, info })
      } catch (err) {
        reply({ seq: m.seq, error: String(err) })
      } finally {
        waitingOn--
      }
      return
    }
    case 'prepare': {
      // Made only while the page waits on nothing, and dropped the moment it asks for something.
      const gen = ++prepareGen
      const alive = () => gen === prepareGen && waitingOn === 0
      const def = fieldById(m.field)
      if (!def) return
      for (const timeMs of m.times) {
        const spec = specOf(m.run, timeMs, m.overlays, m.names)
        const todo = m.pictures.filter((p) => !prepared.has(pictureKey(spec, m.field, m.levelM, p.box, p.res, p.view)))
        if (!todo.length) continue
        if (!alive()) return
        const f = await WxFrame.load(m.run, timeMs, m.overlays, null, new Set(m.names)).catch(() => null)
        if (!alive()) return
        if (!f) continue
        for (const p of todo) {
          const [s, w, n, east] = p.box
          const r = f.reader(p.view)
          const pic = await picture(def, s, w, n, east, p.res, (lat, lon) => def.value(r, lat, lon, m.levelM), alive)
          if (pic === undefined) return
          keep(pictureKey(spec, m.field, m.levelM, p.box, p.res, p.view), pic)
        }
      }
      return
    }
    case 'prefetch':
      WxFrame.prefetch(m.run, m.timeMs, m.overlays, new Set(m.names))
      return
    case 'cancel':
      current = Math.max(current, m.gen)
      return
    case 'picture': {
      current = Math.max(current, m.gen)
      const f = frames.get(m.frame)
      const def = fieldById(m.field)
      if (!f || !def) return reply({ seq: m.seq, picture: null })
      const k = pictureKey(specs.get(m.frame) ?? '', m.field, m.levelM, m.box, m.res, m.view)
      const ready = prepared.get(k)
      if (ready !== undefined) {
        // Made ahead: a copy goes, the kept one stays for stepping back.
        const pic = ready ? { ...ready, data: ready.data.slice() } : null
        return reply({ seq: m.seq, picture: pic }, pic ? [pic.data.buffer as ArrayBuffer] : [])
      }
      const [s, w, n, east] = m.box
      waitingOn++
      const r = f.reader(m.view)
      const pic = await picture(def, s, w, n, east, m.res, (lat, lon) => def.value(r, lat, lon, m.levelM), () => m.gen >= current).finally(() => waitingOn--)
      if (pic === undefined) return reply({ seq: m.seq, cancelled: true })
      // Kept too, for stepping back to it.
      keep(k, pic ? { ...pic, data: pic.data.slice() } : null)
      return reply({ seq: m.seq, picture: pic }, pic ? [pic.data.buffer as ArrayBuffer] : [])
    }
    case 'wind': {
      const f = frames.get(m.frame)
      const u = new Float32Array(m.lats.length).fill(NaN)
      const v = new Float32Array(m.lats.length).fill(NaN)
      if (f) {
        const r = f.reader(m.view)
        for (let k = 0; k < m.lats.length; k++) {
          if (Number.isNaN(m.lats[k])) continue
          const [a, b] = windAt(r, m.lats[k], m.lons[k], m.levelM)
          u[k] = a
          v[k] = b
        }
      }
      return reply({ seq: m.seq, u, v }, [u.buffer, v.buffer])
    }
    case 'probe': {
      const f = frames.get(m.frame)
      if (!f) return reply({ seq: m.seq, answer: null })
      const def = fieldById(m.field)
      const r = f.reader(m.view)
      const wind = m.wind ? windAt(r, m.lat, m.lon, m.levelM) : null
      const value = def ? def.value(r, m.lat, m.lon, m.levelM) : NaN
      // Where it comes from, for what is drawn from a regional grid or derived from the model.
      let source = f.model
      if (def?.id === 'radar') source = r.sourceAt('dbz', m.lat, m.lon, 0)
      else if (def?.id === 'tops') source = Number.isNaN(r.value('etop', m.lat, m.lon, 0)) ? f.model : r.sourceAt('etop', m.lat, m.lon, 0)
      else if (def?.derived) source = r.sourceAt(def.id === 'icing' ? 'ice' : 'edr', m.lat, m.lon, Math.max(m.levelM, 1))
      const u = r.value('u10', m.lat, m.lon, 0)
      const surface = Number.isNaN(u)
        ? null
        : { u, v: r.value('v10', m.lat, m.lon, 0), gust: r.value('gust', m.lat, m.lon, 0), ceilM: r.value('ceil', m.lat, m.lon, 0), visM: r.value('vis', m.lat, m.lon, 0), source: r.sourceAt('u10', m.lat, m.lon, 0) }
      const answer: ProbeAnswer = { wind, value, source, surface }
      return reply({ seq: m.seq, answer })
    }
  }
}

/** The largest a picture gets, pixels a side. */
const MAX_PX = 2048
/** Milliseconds of drawing before looking for a newer ask that makes this picture unwanted. */
const SLICE_MS = 40

/**
 * A picture of a field's values over a box, one pixel every `res` degrees, north row first; undefined when `alive`
 * says, between slices, that it is no longer wanted; null when there is no value in it.
 */
async function picture(
  def: NonNullable<ReturnType<typeof fieldById>>,
  s: number,
  w: number,
  n: number,
  e: number,
  res: number,
  value: (lat: number, lon: number) => number,
  alive: () => boolean,
): Promise<Picture | null | undefined> {
  let width = Math.round((e - w) / res)
  let height = Math.round((n - s) / res)
  const scale = Math.max(1, width / MAX_PX, height / MAX_PX)
  width = Math.max(1, Math.round(width / scale))
  height = Math.max(1, Math.round(height / scale))
  const dx = (e - w) / width
  const dy = (n - s) / height
  const data = new Uint8ClampedArray(width * height * 4)
  let any = false
  let start = performance.now()
  for (let i = 0; i < height; i++) {
    if (performance.now() - start > SLICE_MS) {
      // Lets a cancel in: the operator has moved on to another hour or view.
      await new Promise((r) => setTimeout(r, 0))
      if (!alive()) return undefined
      start = performance.now()
    }
    const lat = n - (i + 0.5) * dy
    for (let j = 0; j < width; j++) {
      const v = value(lat, w + (j + 0.5) * dx)
      if (Number.isNaN(v)) continue
      const o = (i * width + j) * 4
      const q = Math.round(scaled(def, v) * 255)
      data[o] = q
      data[o + 1] = q
      data[o + 2] = q
      data[o + 3] = 255
      any = true
    }
  }
  if (!alive()) return undefined
  return any ? { width, height, data } : null
}
