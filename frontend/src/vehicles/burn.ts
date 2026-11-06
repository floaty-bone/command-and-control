import type { BurnTable } from '../gen/c2/v1alpha/api_pb'

/**
 * What a simulated vehicle burns (ROUTE_PLANNING_PLAN step 2.3): its node's performance model, as a table of the
 * share of its usable fuel or charge an hour by fuel or charge left, stores carried, the day's temperature off the
 * standard, altitude, airspeed and climb (`BurnTableQuery`). The simulator asks its node at start for each
 * airframe's: its type's model with that airframe's own performance factor (`airframeOf`), what the node's refit
 * finds. So the fuel it reports is what the node's model predicts along the track it flew.
 *
 * Until an airframe's table arrives, its asset burns at the demo's old flat rate (`power.enduranceMin`).
 */

const byAsset = new Map<string, BurnTable>()
const airframes = new Map<string, number>()

/** An airframe's table, from its node. */
export function setBurnTable(assetId: string, t: BurnTable) {
  byAsset.set(assetId, t)
}

export const burnTableOf = (assetId: string) => byAsset.get(assetId)

/** How an airframe burns against its type's model: its performance factor, 1.04 for 4% more fuel flow or power. */
export function setAirframe(assetId: string, factor: number) {
  airframes.set(assetId, factor)
}

export const airframeOf = (assetId: string) => airframes.get(assetId) ?? 1

export interface Flying {
  altM: number
  tempDevK: number
  airspeedMps: number
  vsMps: number
}

/** Where `x` falls on a rising axis: the lower index and the fraction to the next, held to its ends. */
function locate(axis: number[], x: number): [number, number] {
  if (axis.length < 2 || x <= axis[0]) return [0, 0]
  const last = axis.length - 1
  if (x >= axis[last]) return [last - 1, 1]
  let i = 0
  while (i < last - 1 && axis[i + 1] <= x) i++
  return [i, (x - axis[i]) / (axis[i + 1] - axis[i])]
}

/** Share of usable an hour, read as the node's `BurnTable::lookup` reads it. */
export function lookup(t: BurnTable, share: number, stores: number, f: Flying): number {
  // A jet between its hover and its minimum is held to its minimum.
  const v = t.heldMinMps > 0 ? (f.airspeedMps < 0.5 ? 0 : Math.max(f.airspeedMps, t.heldMinMps)) : f.airspeedMps
  const axes = [t.shares, t.stores, t.tempDevsK, t.altsM, t.airspeedsMps, t.vsMps]
  const at = [share, stores, f.tempDevK, f.altM, v, f.vsMps]
  const located = axes.map((a, k) => locate(a, at[k]))
  const strides = [1, 1, 1, 1, 1, 1]
  for (let k = 4; k >= 0; k--) strides[k] = strides[k + 1] * axes[k + 1].length
  let sum = 0
  for (let corner = 0; corner < 64; corner++) {
    let w = 1
    let idx = 0
    for (let k = 0; k < 6; k++) {
      const up = (corner >> k) & 1
      if (axes[k].length < 2) {
        if (up) w = 0
        continue
      }
      const [i, frac] = located[k]
      w *= up ? frac : 1 - frac
      idx += (i + up) * strides[k]
    }
    if (w > 0) sum += w * t.rates[idx]
  }
  return sum
}
