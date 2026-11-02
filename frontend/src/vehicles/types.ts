import type { Asset, AssetKind, PowerSource } from '../data/assets'
import type { TaskType } from '../data/tasks'
import type { SensorError } from '../data/uncertainty'
import type { VehicleTelemetry } from '../data/vehicleTelemetry'

/** The vehicle types there are. An asset names its own (`Asset.type`), and the wire carries it. */
export type VehicleTypeId = 'delta-vtol' | 'quadcopter' | 'helicopter' | 'ground-robot'

/** How an asset is moving, worked out from its last two reports, for its telemetry model. */
export interface Motion {
  /** Degrees a second, clockwise positive. */
  turn: number
  /** Metres a second, climbing positive. */
  verticalSpeed: number
  /** How hard it is working: 0 standing still, about 1 at cruise. */
  load: number
}

/**
 * Everything particular to one kind of vehicle, in one place. A new vehicle is a new file that exports
 * one of these, registered in `index.ts`: nothing else in the app needs to know it exists.
 */
export interface VehicleType {
  id: VehicleTypeId
  /** What an operator calls it, as the panels show it: "Quadcopter". */
  name: string
  /** The domain it moves in, which decides how it moves and is drawn: aircraft circle, vehicles stop. */
  kind: AssetKind
  /** The firmware it flies when a flight controller flies it (`firmware/vehicles/<name>`). */
  firmware?: string
  power: {
    source: PowerSource
    /** Minutes from full at cruise. Demo-scale: quick enough to watch, slow enough not to empty the fleet. */
    enduranceMin: number
    /** What it draws standing still, as a share of its draw at cruise: a hover costs nearly as much as flight. */
    idleDraw: number
  }
  /** The speed it is given to get somewhere, knots. */
  cruiseKnots: number
  sensor: {
    name: string
    /** Half the field of view; 180 sees all round. */
    halfAngleDeg: number
    rangeM: number
    /** How far off what it sees may be: what each track's ellipse is made of. */
    error: SensorError
  }
  /** Its task catalog: the only orders it can be given. */
  orders: TaskType[]
  /** How wide an ordered orbit is, for one that orbits. */
  orbitRadiusM?: number
  /** What it reports about itself in detail: only the systems it has. */
  telemetry: (asset: Asset, motion: Motion, time: number) => VehicleTelemetry
}
