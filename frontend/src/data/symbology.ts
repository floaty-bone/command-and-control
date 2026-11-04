import type { AssetKind } from './assets'
import type { Platform } from './contacts'
import type { Disposition } from './disposition'

/**
 * NATO symbols (IDENTITY_PLAN step 5): the MIL-STD-2525C symbol id for anything on the map, worked out from its
 * identity, domain and platform when its publisher gives none (a TAK user's own marking, a Lattice entity's symbol
 * win). 15 characters: S, affiliation, battle dimension, status P (present), six of function, five of modifiers. The
 * node's `symbology.rs` keeps the same table; `proto/testdata/sidc.json` holds both to it.
 */

const AFFILIATION: Record<Disposition, string> = {
  friendly: 'F',
  assumedFriendly: 'A',
  hostile: 'H',
  suspicious: 'S',
  neutral: 'N',
  unknown: 'U',
  pending: 'P',
}

const DIMENSION: Record<AssetKind, string> = { air: 'A', ground: 'G', sea: 'S' }

/** What a platform is, as 2525C's function id: a UAV, a civil fixed-wing aircraft, a ground vehicle, infantry. */
const FUNCTION: Record<Platform, string> = { uav: 'MFQ', aircraft: 'CF', car: 'EV', vehicle: 'EV', person: 'UCI', animal: '' }

const sidc = (d: Disposition, dimension: string, fn: string) => `S${AFFILIATION[d]}${dimension}P${fn.padEnd(6, '-')}-----`

/** One of ours: a drone in the air, an unmanned vehicle on the ground, a frame alone at sea. */
export const assetSidc = (a: { kind: AssetKind; disposition: Disposition; sidc?: string }) =>
  a.sidc || sidc(a.disposition, DIMENSION[a.kind], a.kind === 'air' ? 'MFQ' : a.kind === 'ground' ? 'EV' : '')

/** A track: in the air or on the ground by its platform. */
export const trackSidc = (t: { platform: Platform; disposition: Disposition; sidc?: string }) =>
  t.sidc || sidc(t.disposition, t.platform === 'uav' || t.platform === 'aircraft' ? 'A' : 'G', FUNCTION[t.platform])
