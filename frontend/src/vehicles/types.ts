import type { Asset, AssetKind, PowerSource } from '../data/assets'
import type { TaskType } from '../data/tasks'
import type { SensorError } from '../data/uncertainty'
import type { VehicleTelemetry } from '../data/vehicleTelemetry'

/** The vehicle types there are. An asset names its own (`Asset.type`), and the wire carries it. */
export type VehicleTypeId = 'delta-vtol' | 'quadcopter' | 'helicopter' | 'ground-robot'

/** One kind of munition in a vehicle's full load. */
export interface Load {
  id: string
  /** As an operator calls it: "Guided 20 kg". */
  name: string
  capacity: number
  /** What one engagement spends. */
  perEngage: number
  /** How far from its target it is fired; 0 for directly overhead. */
  rangeM: number
  /** Firing it spends the airframe. */
  oneWay?: boolean
}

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
  /**
   * The weather it can fly in (WEATHER_PLAN.md `WeatherLimits`, the first of them): the steadiest wind and the
   * strongest gust at its level, m/s. The map draws wind past the selected asset's limit in the warning colour.
   */
  weather: { windMs: number; gustMs: number }
  sensor: {
    name: string
    /** Half the field of view; 180 sees all round. */
    halfAngleDeg: number
    rangeM: number
    /** How far off what it sees may be: what each track's ellipse is made of. */
    error: SensorError
  }
  /** A receiver that takes bearings on what it hears, for one that carries one. */
  rf?: {
    name: string
    /** How far it hears a strong emitter: its lines of bearing end here. */
    rangeM: number
    /** One standard deviation of a bearing on a clear signal. */
    bearingSigmaDeg: number
    /** What it can tune to, MHz. */
    bandMHz: [number, number]
  }
  /**
   * An IFF interrogator (IDENTITY_PLAN step 2), for one that carries one: it asks each air track the picture holds
   * within `rangeM` what it is, every `everyS` seconds.
   */
  iff?: { rangeM: number; everyS: number }
  /** Its task catalog: the only orders it can be given. */
  orders: TaskType[]
  /** How wide an ordered orbit is, for one that orbits. */
  orbitRadiusM?: number
  /** What it carries to fire, full, in the order it fires them; none for one that doesn't engage. */
  munitions?: Load[]
  /** Cheap enough to send first where there is risk. */
  expendable?: boolean
  /**
   * How it engages: `once`, one shot and the order is done; `sorties`, deliver, home to reload and back,
   * until stopped (the cargo delta wing's job).
   */
  engage?: 'once' | 'sorties'
  /** What it reports about itself in detail: only the systems it has. */
  telemetry: (asset: Asset, motion: Motion, time: number) => VehicleTelemetry
}
