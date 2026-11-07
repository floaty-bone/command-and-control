import type { Asset } from './assets'
import { vehicleOf } from '../vehicles'
import type { Load } from '../vehicles/types'

/**
 * What an asset carries to fire (Lattice's `supplies`, munitions only: fuel is its power). The node judges with
 * the same rules (`capable.rs`), so the panel, the menus and the node agree on what it would fire.
 */
export interface Munition extends Load {
  quantity: number
}

/** A vehicle type's full load, as a fresh asset of it carries. */
export const fullLoad = (loads: Load[] = []): Munition[] => loads.map((l) => ({ ...l, quantity: l.capacity }))

/** What one engagement spends of it: never less than one. */
const spend = (m: Munition) => Math.max(1, m.perEngage)

/** Enough left of it for an engagement. */
export const canFire = (m: Munition) => m.quantity >= spend(m)

/**
 * What an Engage would fire: the first in the load with an engagement left, a one-way attack only when nothing
 * else is left. Null when it has nothing.
 */
export function munitionFor(a: Asset): Munition | null {
  const left = (a.munitions ?? []).filter(canFire)
  return left.find((m) => !m.oneWay) ?? left.find((m) => m.oneWay) ?? null
}

/** The load after one engagement with `m`. */
export const fired = (load: Munition[], m: Munition): Munition[] =>
  load.map((x) => (x.id === m.id ? { ...x, quantity: Math.max(0, x.quantity - spend(x)) } : x))

/** Being refuelled or recharged and rearmed at home: it takes no order but Hold or Return to base. */
export const isRearming = (a: Asset, time: number) => (a.rearmUntil ?? 0) > time

/** How many engagements it has left of everything but a one-way attack. */
export const engagementsLeft = (a: Asset) =>
  (a.munitions ?? []).filter((m) => !m.oneWay).reduce((n, m) => n + Math.floor(m.quantity / spend(m)), 0)

/** "1 Drop, one-way", "180 Rounds": what it has left, for a line of text. */
export function munitionsText(a: Asset): string {
  return (a.munitions ?? [])
    .filter((m) => m.quantity > 0)
    .map((m) => (m.oneWay ? 'one-way' : `${m.quantity} ${m.name}`))
    .join(', ')
}

/** Whether its type engages in sorties: deliver, home to reload, back. */
export const fliesSorties = (a: Asset) => vehicleOf(a).engage === 'sorties'
