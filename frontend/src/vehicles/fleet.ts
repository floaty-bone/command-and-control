import type { Asset } from '../data/assets'
import { fullLoad, type Munition } from '../data/supplies'
import { VEHICLES, type VehicleTypeId } from './index'

/**
 * One asset of a type: what the type says (its domain, what it runs on, its sensor's reach), and the
 * asset's own callsign, place and state. `sensorRange` overrides the type's for one fitted differently.
 */
export function vehicle(
  type: VehicleTypeId,
  own: Pick<Asset, 'id' | 'callsign' | 'status' | 'lat' | 'lon' | 'alt' | 'heading' | 'speed' | 'battery'> & {
    sensorRange?: number
    /** What it carries, when not its type's full load. */
    munitions?: Munition[]
  },
): Asset {
  const t = VEHICLES[type]
  return {
    disposition: 'friendly',
    lastHeard: 0,
    link: 'online',
    ...own,
    type,
    kind: t.kind,
    power: t.power.source,
    sensorRange: own.sensorRange ?? t.sensor.rangeM,
    ...(t.munitions ? { munitions: own.munitions ?? fullLoad(t.munitions) } : {}),
    ...(t.expendable ? { expendable: true } : {}),
  }
}

/** A type's full load with some quantities changed, by munition id. */
const loaded = (type: VehicleTypeId, quantities: Record<string, number>) =>
  fullLoad(VEHICLES[type].munitions).map((m) => (m.id in quantities ? { ...m, quantity: quantities[m.id] } : m))

// Cluster near Imlil, in the High Atlas south of Marrakech — all within ~1 km of each other. Ground
// altitudes match the terrain there (~3000-3950 m on the slopes of the Toubkal massif); the map
// re-samples them from the elevation data as the vehicles move, so these are a starting point rather
// than the source of truth.
export const INITIAL_ASSETS: Asset[] = [
  vehicle('delta-vtol', { id: 'a1', callsign: 'ALPHA-1', status: 'active', lat: 31.0509, lon: -7.9123, alt: 5800, heading: 70, speed: 90, battery: 82 }),
  // Flown through its flight controller (`npm run dev` starts quadcopter's firmware for it).
  // Its airframe is the firmware's, not the simulator's to spend: no one-way attack.
  vehicle('quadcopter', {
    id: 'a2', callsign: 'BRAVO-2', status: 'active', lat: 31.0536, lon: -7.9018, alt: 5300, heading: 200, speed: 40, battery: 64,
    munitions: fullLoad(VEHICLES.quadcopter.munitions).filter((m) => !m.oneWay),
  }),
  vehicle('helicopter', { id: 'h7', callsign: 'GOLF-7', status: 'active', lat: 31.0552, lon: -7.9148, alt: 4600, heading: 30, speed: 55, battery: 77 }),
  vehicle('ground-robot', { id: 'g3', callsign: 'CHARLIE-3', status: 'active', lat: 31.0599, lon: -7.907, alt: 3597, heading: 130, speed: 14, battery: 91, sensorRange: 800 }),
  vehicle('ground-robot', { id: 'g4', callsign: 'DELTA-4', status: 'idle', lat: 31.0563, lon: -7.9196, alt: 3939, heading: 0, speed: 0, battery: 76, sensorRange: 500 }),
  // One engagement left, so its problem shows from the start.
  vehicle('ground-robot', {
    id: 'g5', callsign: 'ECHO-5', status: 'alert', lat: 31.0464, lon: -7.9228, alt: 3095, heading: 310, speed: 9, battery: 23, sensorRange: 600,
    munitions: loaded('ground-robot', { rounds: 20 }),
  }),
  vehicle('ground-robot', { id: 'g6', callsign: 'FOXTROT-6', status: 'active', lat: 31.0419, lon: -7.9091, alt: 3062, heading: 250, speed: 28, battery: 58 }),
  // Two cheap quadcopters, simulated rather than flown, to spend where there is risk.
  vehicle('quadcopter', { id: 'q8', callsign: 'HOTEL-8', status: 'idle', lat: 31.048, lon: -7.915, alt: 4500, heading: 90, speed: 30, battery: 95 }),
  vehicle('quadcopter', { id: 'q9', callsign: 'INDIA-9', status: 'idle', lat: 31.0575, lon: -7.908, alt: 4600, heading: 270, speed: 30, battery: 88 }),
]
