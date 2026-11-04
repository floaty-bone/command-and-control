/**
 * Who a thing is beyond its name (IDENTITY_PLAN.md): what its transponder answers, the other names it goes by, and
 * the flags on it. The publisher owns all of it; readers work out what follows (search words here; what IFF
 * suggests, and emergencies, in later steps).
 */

/** How it answered an authenticated interrogation: `none` is asked and silent. */
import type { Disposition } from './disposition'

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

/** The flags an operator sets on anything (IDENTITY_PLAN step 4), each its own override. */
export type FlagDecision = 'starred' | 'exercise' | 'emergency'
export const FLAG_DECISIONS: FlagDecision[] = ['starred', 'exercise', 'emergency']
export const FLAG_PATH: Record<FlagDecision, string> = {
  starred: 'indicators.starred',
  exercise: 'indicators.exercise',
  emergency: 'indicators.emergency',
}

/** What each emergency Mode 3/A code means. */
export const SQUAWK_MEANING: Record<number, string> = { 7500: 'unlawful interference', 7600: 'radio failure', 7700: 'emergency' }

/** An emergency, and where it comes from: the code it squawks, or an operator's declaration. */
export interface Emergency {
  code?: number
  declared: boolean
}

/**
 * Whether it is in an emergency (IDENTITY_PLAN step 4). An operator's word on it, either way, stands; else the
 * publisher's flag, or an emergency squawk in what was last heard, however old. The node's `identity.rs` keeps the
 * same rule.
 */
export function emergencyOf(x: { transponder?: Transponder; flags?: Flags; decisions?: { emergency?: unknown } }): Emergency | null {
  const mode3 = x.transponder?.mode3
  const code = mode3 !== undefined && SQUAWK_MEANING[mode3] ? mode3 : undefined
  if (x.decisions?.emergency) return x.flags?.emergency ? { code, declared: true } : null
  if (x.flags?.emergency) return { code, declared: false }
  return code !== undefined ? { code, declared: false } : null
}

/** As a cell says it: `Emergency · 7700`, or `Emergency`. */
export const emergencyText = (e: Emergency) => (e.code !== undefined ? `Emergency · ${squawk(e.code)}` : 'Emergency')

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

/**
 * A transponder as fitted to a contact: what it answers when asked. `mode5` is its Mode 5 platform id, for one with
 * Mode 5 keyed. `squawks` are codes it sets for a while in place of its own Mode 3/A, such as 7700.
 */
export interface Fitted {
  mode3?: number
  mode5?: number
  modeS?: { address: number; flightId?: string }
  squawks?: { code: number; fromS: number; toS: number }[]
}

/** How long a reply is fresh: older, it is shown as stale and no longer refuses anything. */
export const IFF_FRESH_S = 30
/** How long a Mode 5 verdict means anything at all: older, the codes stay but the verdict reads as unknown. */
export const IFF_FORGET_S = 300

/**
 * What an interrogator hears from `fitted` at `time`, asked by `by`. Mode 5 authenticates only for a friend: a
 * Mode 5 reply from anything else fails. Nothing fitted, or no Mode 5, is no Mode 5 reply.
 */
export function replyOf(fitted: Fitted | undefined, friendly: boolean, time: number, by: string): Transponder {
  const mode3 = fitted?.squawks?.find((s) => time >= s.fromS && time < s.toS)?.code ?? fitted?.mode3
  return {
    ...(mode3 !== undefined ? { mode3 } : {}),
    mode5: fitted?.mode5 !== undefined ? { platformId: fitted.mode5, reply: friendly ? 'correct' : 'incorrect' } : { platformId: 0, reply: 'none' },
    ...(fitted?.modeS ? { modeS: { ...fitted.modeS } } : {}),
    asked: { at: time, by },
  }
}

/** What the IFF cell says of a track's reply, and whether it is stale; null when it was never asked. */
export function iffOf(t: Transponder | undefined, time: number): { text: string; stale: boolean } | null {
  if (!t?.asked) return null
  const age = time - t.asked.at
  const stale = age > IFF_FRESH_S
  const verdict = age <= IFF_FORGET_S ? t.mode5?.reply : undefined
  if (verdict === 'correct') return { text: 'M5 ✓', stale }
  if (verdict === 'incorrect') return { text: 'M5 ✗', stale }
  if (t.mode3 !== undefined) return { text: `3/A ${squawk(t.mode3)}`, stale }
  return { text: age <= IFF_FORGET_S ? 'None' : '—', stale }
}

/** Whether a track answers a valid Mode 5 that is still fresh: the one reply that says "friend". */
export const friendlyReply = (t: Transponder | undefined, time: number) =>
  t?.mode5?.reply === 'correct' && !!t.asked && time - t.asked.at <= IFF_FRESH_S

/**
 * What IFF suggests a track is, when that differs from what it is called (IDENTITY_PLAN step 3): a fresh valid
 * Mode 5 says assumed friendly, a fresh failed one suspicious. A code without Mode 5, or no reply, says nothing
 * about allegiance. The node's `identity.rs` keeps the same rules; `proto/testdata/iff_suggestions.json` holds both.
 */
export function suggestionOf(t: { transponder?: Transponder; disposition: Disposition }, time: number): Disposition | null {
  const r = t.transponder
  if (!r?.asked || time - r.asked.at > IFF_FRESH_S) return null
  if (r.mode5?.reply === 'correct' && t.disposition !== 'friendly' && t.disposition !== 'assumedFriendly') return 'assumedFriendly'
  if (r.mode5?.reply === 'incorrect' && t.disposition !== 'suspicious' && t.disposition !== 'hostile') return 'suspicious'
  return null
}

/** A friend's reply on something called hostile or suspicious: the case that needs a person now. */
export const mismatch = (t: { transponder?: Transponder; disposition: Disposition }, time: number) =>
  (t.disposition === 'hostile' || t.disposition === 'suspicious') && friendlyReply(t.transponder, time)

/** Every word a search for it should find it by: its codes, its other names and its flags, lower case. */
export function identityWords(e: { transponder?: Transponder; altIds?: AltId[]; flags?: Flags; decisions?: { emergency?: unknown } }): string[] {
  const t = e.transponder
  return [
    // `starred` lists only what is starred; so do `exercise` and `emergency`.
    ...(e.flags?.starred ? ['starred'] : []),
    ...(e.flags?.exercise ? ['exercise'] : []),
    ...(emergencyOf(e) ? ['emergency'] : []),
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
