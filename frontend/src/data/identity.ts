/**
 * Who a thing is beyond its name (IDENTITY_PLAN.md): what its transponder answers, the other names it goes by, and
 * the flags on it. The publisher owns all of it; readers work out what follows (search words here; what IFF
 * suggests, and emergencies, in later steps).
 */

/** How it answered an authenticated interrogation: `none` is asked and silent. */
export type IffReply = 'correct' | 'incorrect' | 'none'

/**
 * Lattice's transponder codes, as the app reads them. Mode 3/A is kept as Lattice keeps it, its four octal digits
 * read as a decimal number (7700); the Mode S address as its 24-bit number.
 */
export interface Transponder {
  mode3?: number
  mode5?: { platformId: number; reply?: IffReply }
  modeS?: { address: number; flightId?: string }
  /** When an interrogator last heard it, simulation seconds, and who asked: a track's, never an asset's own. */
  asked?: { at: number; by: string }
}

export type AltIdType = 'icao' | 'flightId' | 'takUid' | 'latticeId' | 'serial' | 'link16'

export interface AltId {
  id: string
  type: AltIdType
}

export const ALT_ID_LABEL: Record<AltIdType, string> = {
  icao: 'ICAO',
  flightId: 'Flight ID',
  takUid: 'TAK UID',
  latticeId: 'Lattice ID',
  serial: 'Serial',
  link16: 'Link 16',
}

/** Lattice's indicators, the four an operator works with. */
export interface Flags {
  simulated?: boolean
  exercise?: boolean
  emergency?: boolean
  starred?: boolean
}

/** A Mode 3/A code is four octal digits: 0000 to 7777 with no 8 or 9. */
export const isSquawk = (n: number) => Number.isInteger(n) && n >= 0 && n <= 7777 && !/[89]/.test(String(n))

/** As it is read out: always four digits. */
export const squawk = (n: number) => String(n).padStart(4, '0')

/** A Mode S address as six hex digits, upper case, as ICAO writes it. */
export const icao = (address: number) => address.toString(16).toUpperCase().padStart(6, '0')

/** The Mode 3/A code `n` places after `first` in octal: 4501, 4502 … 4507, 4510. */
export const nthSquawk = (first: number, n: number) => Number((parseInt(String(first), 8) + n).toString(8))

/** Every word a search for it should find it by: its codes and its other names, lower case. */
export function identityWords(e: { transponder?: Transponder; altIds?: AltId[] }): string[] {
  const t = e.transponder
  return [
    // `squawk 4521` finds it as well as `4521`.
    ...(t?.mode3 !== undefined ? ['squawk', squawk(t.mode3)] : []),
    ...(t?.modeS ? [icao(t.modeS.address), t.modeS.flightId ?? ''] : []),
    ...(e.altIds ?? []).map((a) => a.id),
  ]
    .filter(Boolean)
    .map((w) => w.toLowerCase())
}

/** A small stable number from a string, for codes the demo makes up from an id. */
function hash(s: string) {
  let h = 2166136261
  for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619)
  return h >>> 0
}

/**
 * The transponder one of our aircraft is fitted with: its Mode 3/A code from the fleet's block, and a Mode S address
 * and Mode 5 platform id made up from its id. It says what it is; nobody has asked it anything, so no reply.
 */
export function ownTransponder(id: string, mode3: number): Transponder {
  const h = hash(id)
  // 0x3C… is a block real military aircraft are given; any 24-bit number would do here.
  return { mode3, modeS: { address: 0x3c0000 | (h & 0xffff) }, mode5: { platformId: (h >>> 16) & 0x3fff } }
}
