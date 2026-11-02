import type { Asset } from './assets'
import { keyed, type Contact } from './contacts'
import { bearingTo, metresBetween } from './geo'
import { ellipseOf, type Ellipse } from './uncertainty'
import { M_PER_DEG } from './geo'
import { vehicleOf } from '../vehicles'

/**
 * An emitter heard (Lattice's `TEMPLATE_SIGNAL_OF_INTEREST`), perhaps never seen: one frequency, and the lines
 * of bearing the assets that hear it take on it. Where it is comes only from those lines crossing (step 5).
 */
export interface Signal {
  id: string
  /** SIG-001 and so on. */
  name: string
  freqMHz: number
  /** The strongest it has been heard lately, dBm. */
  rssiDbm: number
  /** What each asset has heard of it lately, oldest first. */
  lines: Bearing[]
  /** Simulation seconds when first and last heard. */
  firstHeard: number
  lastHeard: number
  /** Located from its lines: `lat`, `lon` and `uncertainty` say where. */
  fixed: boolean
  lat?: number
  lon?: number
  uncertainty?: Ellipse
  uncertaintyAt?: number
  /** The track an operator made from it. */
  trackId?: string
  /** The simulator's own: each receiver's slowly wandering bearing error on it, in standard deviations, and when. */
  wander?: Record<string, { w: number; at: number }>
}

/** One asset's bearing to an emitter, as heard at one moment. */
export interface Bearing {
  assetId: string
  /** Where the asset was. */
  origin: { lat: number; lon: number }
  bearingDeg: number
  /** One standard deviation, degrees. */
  sigmaDeg: number
  /** The line ends here: as far as the receiver hears. */
  maxRangeM: number
  /** Simulation seconds. */
  at: number
  rssiDbm: number
}

/** Unheard this long, a signal is stale: its lines still shown, faded. */
export const SIGNAL_STALE_S = 30
/** Unheard this long, it is dropped: emitters key on and off, so it is remembered far longer than a track. */
export const SIGNAL_DROP_S = 300
/** A line is kept this long: an emitter that stays put is still where an old line points. */
export const LINE_KEEP_S = 60
/** A receiver adds a line at most this often, so a minute of hearing is a dozen lines, not sixty. */
const LINE_EVERY_S = 5
/** Detections this close in frequency are taken as one signal: the receivers can't tell more. */
const SAME_MHZ = 0.05
/** Fainter than this, nothing is heard. */
const FLOOR_DBM = -100
/** A bearing's error wanders with this time constant, like a track's position. */
const WANDER_S = 20

export const isSignalStale = (s: Signal, time: number) => time - s.lastHeard > SIGNAL_STALE_S

/** Received power over free space, dBm: what is left of `powerDbm` `metres` away at `freqMHz`. */
export const received = (powerDbm: number, metres: number, freqMHz: number) =>
  powerDbm - 20 * Math.log10(Math.max(metres, 1) / 1000) - 20 * Math.log10(freqMHz) - 32.44

/** "433.9 MHz", "2.437 GHz". */
export const frequencyText = (mhz: number) => (mhz >= 1000 ? `${(mhz / 1000).toFixed(3)} GHz` : `${mhz.toFixed(1)} MHz`)

const normal = () => Math.sqrt(-2 * Math.log(1 - Math.random())) * Math.cos(2 * Math.PI * Math.random())

/**
 * One listen: every receiver hears every keyed emitter in its band, in range and above the floor, and takes a
 * bearing on it, the true one off by an error that wanders and widens as the signal weakens. Detections are put
 * to a signal by frequency alone, since that is all a receiver knows: two emitters on one frequency are one
 * signal. Lines older than a minute are let go; a signal unheard for five minutes is dropped.
 */
export function hear(signals: Signal[], opened: number, contacts: Contact[], assets: Asset[], time: number): { signals: Signal[]; signalsOpened: number } {
  const next = signals.map((s) => ({ ...s, lines: s.lines.filter((l) => time - l.at <= LINE_KEEP_S), wander: { ...s.wander } }))
  let count = opened
  for (const a of assets) {
    const rf = vehicleOf(a).rf
    if (!rf || a.link === 'offline' || a.source) continue
    for (const c of contacts) {
      const e = c.emitter
      if (!e || !keyed(e, time) || e.freqMHz < rf.bandMHz[0] || e.freqMHz > rf.bandMHz[1]) continue
      const metres = metresBetween(a.lat, a.lon, c.lat, c.lon)
      const rssi = received(e.powerDbm, metres, e.freqMHz)
      if (metres > rf.rangeM || rssi < FLOOR_DBM) continue
      let s = next.find((x) => Math.abs(x.freqMHz - e.freqMHz) <= SAME_MHZ)
      if (!s) {
        count += 1
        s = { id: `sig-${count}`, name: `SIG-${String(count).padStart(3, '0')}`, freqMHz: e.freqMHz, rssiDbm: rssi, lines: [], firstHeard: time, lastHeard: time, fixed: false, wander: {} }
        next.push(s)
      }
      // A weak signal's bearing is rougher.
      const sigma = rf.bearingSigmaDeg * (rssi < -95 ? 2 : rssi < -85 ? 1.4 : 1)
      // It wanders on by the time since this receiver last heard it, heard or not in between: a minute's silence
      // leaves little of the last burst's error.
      const was = s.wander![a.id]
      const keep = was ? Math.exp(-(time - was.at) / WANDER_S) : 0
      const w = (was?.w ?? 0) * keep + Math.sqrt(1 - keep * keep) * normal()
      s.wander![a.id] = { w, at: time }
      s.lastHeard = time
      // Every receiver takes its bearing in the same slots, as a direction-finding net does, so the bearings a fix
      // is made of were taken together, not up to a slot apart on something moving.
      const last = s.lines.filter((l) => l.assetId === a.id).at(-1)
      if (last && Math.floor(time / LINE_EVERY_S) === Math.floor(last.at / LINE_EVERY_S)) continue
      s.lines.push({
        assetId: a.id,
        origin: { lat: a.lat, lon: a.lon },
        bearingDeg: (bearingTo(a.lat, a.lon, c.lat, c.lon) + sigma * w + 360) % 360,
        sigmaDeg: sigma,
        maxRangeM: rf.rangeM,
        at: time,
        rssiDbm: rssi,
      })
    }
  }
  const kept = next
    .filter((s) => time - s.lastHeard <= SIGNAL_DROP_S)
    .map((s) => ({ ...s, rssiDbm: s.lines.length ? Math.max(...s.lines.map((l) => l.rssiDbm)) : s.rssiDbm, ...located(s, time) }))
  return { signals: kept, signalsOpened: count }
}

/** Lines this fresh make a fix: an emitter that moves is fixed where it is now, not where it was. */
const FIX_FROM_S = 10
/** Bearings from places closer than this together don't cross usefully. */
const MIN_BASE_M = 200
/** Nor do bearings nearly parallel. */
const MIN_CROSS_DEG = 15

/** Where a signal's fresh lines fix it, with the 95% ellipse; its last fix while there are none; or not fixed. */
function located(s: Signal, time: number): Partial<Pick<Signal, 'fixed' | 'lat' | 'lon' | 'uncertainty' | 'uncertaintyAt'>> {
  // Each receiver's newest bearing: its older ones share its error, so they add little but false confidence.
  const fresh = s.lines.filter((l, i) => time - l.at <= FIX_FROM_S && !s.lines.slice(i + 1).some((m) => m.assetId === l.assetId))
  const f = fixOf(fresh)
  // As of when its bearings were taken: where the emitter was then.
  if (f) return { fixed: true, ...f, uncertaintyAt: Math.max(...fresh.map((l) => l.at)) }
  // Nothing fresh to fix it by: its last fix stands, as of when it was made, and fades with the signal.
  return s.fixed ? {} : { fixed: false, lat: undefined, lon: undefined, uncertainty: undefined, uncertaintyAt: undefined }
}

/**
 * Where lines of bearing cross: weighted least squares on each line's perpendicular miss, each weighted by its
 * bearing error at the distance to the fix, so the result comes with its covariance, and so its ellipse. Lines
 * from one receiver share error, so each receiver counts as one line however many it took. None when the lines
 * come from too few places, cross too shallowly, meet behind a receiver, or meet beyond every receiver's range.
 */
export function fixOf(lines: Bearing[]): { lat: number; lon: number; uncertainty: Ellipse } | null {
  if (lines.length < 2) return null
  const lat0 = lines[0].origin.lat
  const lon0 = lines[0].origin.lon
  const k = Math.cos((lat0 * Math.PI) / 180)
  // Metres north and east of the first origin.
  const ne = (lat: number, lon: number) => ({ n: (lat - lat0) * M_PER_DEG, e: (lon - lon0) * M_PER_DEG * k })
  const ls = lines.map((l) => {
    const t = (l.bearingDeg * Math.PI) / 180
    return { o: ne(l.origin.lat, l.origin.lon), d: { n: Math.cos(t), e: Math.sin(t) }, sigma: (l.sigmaDeg * Math.PI) / 180, max: l.maxRangeM, asset: l.assetId }
  })
  const spread = Math.max(...ls.map((a) => Math.max(...ls.map((b) => Math.hypot(a.o.n - b.o.n, a.o.e - b.o.e)))))
  const crossing = Math.max(...ls.map((a) => Math.max(...ls.map((b) => (Math.acos(Math.min(1, Math.abs(a.d.n * b.d.n + a.d.e * b.d.e))) * 180) / Math.PI))))
  if (spread < MIN_BASE_M || crossing < MIN_CROSS_DEG) return null
  const per = new Map<string, number>()
  for (const l of ls) per.set(l.asset, (per.get(l.asset) ?? 0) + 1)
  // Solve, then weight by the distance found, and solve again.
  let p: { n: number; e: number } | null = null
  let info = { nn: 0, ne: 0, ee: 0 }
  for (let round = 0; round < 4; round++) {
    info = { nn: 0, ne: 0, ee: 0 }
    let bn = 0
    let be = 0
    for (const l of ls) {
      const r = p ? Math.max(100, Math.hypot(p.n - l.o.n, p.e - l.o.e)) : 3000
      const w = 1 / ((r * l.sigma) ** 2 * per.get(l.asset)!)
      // The normal to the line: its miss is n · (x − o).
      const nn = -l.d.e
      const nE = l.d.n
      info.nn += w * nn * nn
      info.ne += w * nn * nE
      info.ee += w * nE * nE
      const proj = nn * l.o.n + nE * l.o.e
      bn += w * nn * proj
      be += w * nE * proj
    }
    const det = info.nn * info.ee - info.ne * info.ne
    if (det <= 0) return null
    p = { n: (info.ee * bn - info.ne * be) / det, e: (info.nn * be - info.ne * bn) / det }
  }
  if (!p) return null
  const at = p
  // In front of every receiver, and within reach of at least one.
  if (ls.some((l) => (at.n - l.o.n) * l.d.n + (at.e - l.o.e) * l.d.e < 0)) return null
  if (!ls.some((l) => Math.hypot(at.n - l.o.n, at.e - l.o.e) <= l.max)) return null
  const det = info.nn * info.ee - info.ne * info.ne
  const cov = { nn: info.ee / det, ne: -info.ne / det, ee: info.nn / det }
  return { lat: lat0 + at.n / M_PER_DEG, lon: lon0 + at.e / (M_PER_DEG * k), uncertainty: ellipseOf(cov) }
}
