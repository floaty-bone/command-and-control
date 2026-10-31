import type { Asset } from '../data/assets'
import { VEHICLES, type VehicleTypeId } from './index'

/**
 * One asset of a type: what the type says (its domain, what it runs on, its sensor's reach), and the
 * asset's own callsign, place and state. `sensorRange` overrides the type's for one fitted differently.
 */
export function vehicle(
  type: VehicleTypeId,
  own: Pick<Asset, 'id' | 'callsign' | 'status' | 'lat' | 'lon' | 'alt' | 'heading' | 'speed' | 'battery'> & { sensorRange?: number },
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
  }
}

// Cluster near Imlil, in the High Atlas south of Marrakech — all within ~1 km of each other. Ground
// altitudes match the terrain there (~3000-3950 m on the slopes of the Toubkal massif); the map
// re-samples them from the elevation data as the vehicles move, so these are a starting point rather
// than the source of truth.
export const INITIAL_ASSETS: Asset[] = [
  vehicle('delta-vtol', { id: 'a1', callsign: 'ALPHA-1', status: 'active', lat: 31.0509, lon: -7.9123, alt: 5800, heading: 70, speed: 90, battery: 82 }),
  // Flown through its flight controller (`npm run dev` starts quadcopter's firmware for it).
  vehicle('quadcopter', { id: 'a2', callsign: 'BRAVO-2', status: 'active', lat: 31.0536, lon: -7.9018, alt: 5300, heading: 200, speed: 40, battery: 64 }),
  vehicle('helicopter', { id: 'h7', callsign: 'GOLF-7', status: 'active', lat: 31.0552, lon: -7.9148, alt: 4600, heading: 30, speed: 55, battery: 77 }),
  vehicle('ground-robot', { id: 'g3', callsign: 'CHARLIE-3', status: 'active', lat: 31.0599, lon: -7.907, alt: 3597, heading: 130, speed: 14, battery: 91, sensorRange: 800 }),
  vehicle('ground-robot', { id: 'g4', callsign: 'DELTA-4', status: 'idle', lat: 31.0563, lon: -7.9196, alt: 3939, heading: 0, speed: 0, battery: 76, sensorRange: 500 }),
  vehicle('ground-robot', { id: 'g5', callsign: 'ECHO-5', status: 'alert', lat: 31.0464, lon: -7.9228, alt: 3095, heading: 310, speed: 9, battery: 23, sensorRange: 600 }),
  vehicle('ground-robot', { id: 'g6', callsign: 'FOXTROT-6', status: 'active', lat: 31.0419, lon: -7.9091, alt: 3062, heading: 250, speed: 28, battery: 58 }),
]
