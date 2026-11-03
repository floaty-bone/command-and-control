import type { Asset } from '../data/assets'
import { nthSquawk, ownTransponder } from '../data/identity'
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

/**
 * The node each asset is published from, its home, where none is asset-1 (NODE_AGENT_PLAN step 3). In the field every
 * vehicle is its own node; the demo gives one to each vehicle that can carry a model (the helicopter and the delta
 * wing), each running an agent, and keeps the small ones together on asset-1, with none.
 */
export const HOME: Record<string, string> = { h7: 'asset-2', a1: 'asset-3' }

/** The fleet's block of Mode 3/A codes (IDENTITY_PLAN step 1): our aircraft are 4501 on, in fleet order. */
const FIRST_SQUAWK = 4501

// Spread near Imlil, in the High Atlas south of Marrakech: six assets about a kilometre or more apart across AO, so
// their marks stand apart on the map rather than piling into one knot. Ground
// altitudes match the terrain there (~3000-3950 m on the slopes of the Toubkal massif); the map
// re-samples them from the elevation data as the vehicles move, so these are a starting point rather
// than the source of truth.
export const INITIAL_ASSETS: Asset[] = identify([
  // Starts at AO's eastern edge and flies west across it, clipping NO-GO on the way (a keep-out Warning).
  vehicle('delta-vtol', { id: 'a1', callsign: 'ALPHA-1', status: 'active', lat: 31.0545, lon: -7.888, alt: 5800, heading: 280, speed: 90, battery: 82 }),
  // Flown through its flight controller (`npm run dev` starts quadcopter's firmware for it).
  // Its airframe is the firmware's, not the simulator's to spend: no one-way attack.
  vehicle('quadcopter', {
    id: 'a2', callsign: 'BRAVO-2', status: 'active', lat: 31.0536, lon: -7.9018, alt: 5300, heading: 200, speed: 40, battery: 64,
    munitions: fullLoad(VEHICLES.quadcopter.munitions).filter((m) => !m.oneWay),
  }),
  vehicle('helicopter', { id: 'h7', callsign: 'GOLF-7', status: 'active', lat: 31.064, lon: -7.921, alt: 4600, heading: 30, speed: 55, battery: 77 }),
  vehicle('ground-robot', { id: 'g4', callsign: 'DELTA-4', status: 'idle', lat: 31.0563, lon: -7.9196, alt: 3939, heading: 0, speed: 0, battery: 76, sensorRange: 500 }),
  vehicle('ground-robot', { id: 'g6', callsign: 'FOXTROT-6', status: 'active', lat: 31.0419, lon: -7.9091, alt: 3062, heading: 250, speed: 28, battery: 58 }),
  // A cheap quadcopter, simulated rather than flown, to spend where there is risk.
  vehicle('quadcopter', { id: 'q8', callsign: 'HOTEL-8', status: 'idle', lat: 31.041, lon: -7.928, alt: 4500, heading: 90, speed: 30, battery: 95 }),
])

/**
 * Each asset's identity: a serial number for every one, and a transponder for each aircraft, its Mode 3/A code the
 * next in the fleet's block. Ground robots carry none: there is no ground IFF here.
 */
function identify(fleet: Asset[]): Asset[] {
  let aircraft = 0
  return fleet.map((a, i) => ({
    ...a,
    altIds: [{ type: 'serial', id: `C2-${(a.type ?? a.kind).toUpperCase()}-${String(i + 1).padStart(3, '0')}` }],
    ...(a.kind === 'air' ? { transponder: ownTransponder(a.id, nthSquawk(FIRST_SQUAWK, aircraft++)) } : {}),
  }))
}
