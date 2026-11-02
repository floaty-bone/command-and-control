import type { Asset } from './assets'
import { keyed, type Contact } from './contacts'
import { bearingTo, metresBetween } from './geo'
import type { Ellipse } from './uncertainty'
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
  /** The simulator's own: each receiver's slowly wandering bearing error on it, in standard deviations. */
  wander?: Record<string, number>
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
      const keep = s.wander![a.id] === undefined ? 0 : Math.exp(-1 / WANDER_S)
      const w = (s.wander![a.id] ?? 0) * keep + Math.sqrt(1 - keep * keep) * normal()
      s.wander![a.id] = w
      s.lastHeard = time
      const last = s.lines.filter((l) => l.assetId === a.id).at(-1)
      if (last && time - last.at < LINE_EVERY_S) continue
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
    .map((s) => ({ ...s, rssiDbm: s.lines.length ? Math.max(...s.lines.map((l) => l.rssiDbm)) : s.rssiDbm }))
  return { signals: kept, signalsOpened: count }
}
