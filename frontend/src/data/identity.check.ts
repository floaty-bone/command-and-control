import { emergencyOf, emergencyText, icao, identityWords, isSquawk, nthSquawk, ownTransponder, squawk, suggestionOf, type IffReply } from './identity'
import type { Disposition } from './disposition'
import table from '../../../proto/testdata/iff_suggestions.json'
import sidcs from '../../../proto/testdata/sidc.json'
import { assetSidc, trackSidc } from './symbology'
import type { Platform } from './contacts'
import type { AssetKind } from './assets'
import { INITIAL_ASSETS } from '../vehicles/fleet'
import { assetMatches } from './search'

/**
 * Who a thing is (IDENTITY_PLAN step 1), checked without a browser: `npm run check:identity`. The octal rule for
 * Mode 3/A, the fleet's codes, and that a code, an address or a serial finds its asset.
 */

declare const process: { exit(code?: number): never }

let failed = 0
let n = 0
const eq = (what: string, got: unknown, want: unknown) => {
  n++
  if (JSON.stringify(got) !== JSON.stringify(want)) {
    failed++
    console.log(`FAIL ${what}: got ${JSON.stringify(got)}, want ${JSON.stringify(want)}`)
  }
}

// Mode 3/A is four octal digits.
for (const [code, ok] of [[0, true], [7700, true], [7777, true], [4521, true], [7778, false], [4581, false], [9000, false], [17000, false], [-1, false], [45.5, false]] as const)
  eq(`isSquawk(${code})`, isSquawk(code), ok)
eq('squawk pads', squawk(17), '0017')
eq('icao pads and upper-cases', icao(0xa1b2c), '0A1B2C')
eq('nthSquawk counts in octal', [0, 1, 6, 7, 8].map((i) => nthSquawk(4501, i)), [4501, 4502, 4507, 4510, 4511])

// Our own transponder: stable for an id, a 24-bit address, no reply (nobody asked it).
const t = ownTransponder('h7', 4502)
eq('ownTransponder is stable', ownTransponder('h7', 4502), t)
eq('ownTransponder address is 24-bit', t.modeS!.address <= 0xffffff, true)
eq('ownTransponder has no reply', t.mode5?.reply, undefined)

// Search words.
eq(
  'identityWords',
  identityWords({ transponder: { mode3: 7700, modeS: { address: 0xa1b2c3, flightId: 'CNM482' } }, altIds: [{ type: 'serial', id: 'C2-X-001' }] }),
  ['emergency', 'squawk', '7700', 'a1b2c3', 'cnm482', 'c2-x-001'],
)
eq('identityWords of nothing', identityWords({}), [])

// The fleet: every aircraft a distinct code in the block, ground robots none, every asset a serial.
const air = INITIAL_ASSETS.filter((a) => a.kind === 'air')
const codes = air.map((a) => a.transponder?.mode3)
eq('every aircraft has a valid code', codes.every((c) => c !== undefined && isSquawk(c)), true)
eq('codes are distinct', new Set(codes).size, codes.length)
eq('ground robots carry none', INITIAL_ASSETS.filter((a) => a.kind !== 'air').some((a) => a.transponder), false)
eq('every asset has a serial', INITIAL_ASSETS.every((a) => a.altIds?.some((x) => x.type === 'serial')), true)

// Finding an asset by what it answers.
const a = air[0]
const found = (q: string) => INITIAL_ASSETS.filter((x) => assetMatches(x, q.toLowerCase().split(/\s+/).filter(Boolean), [])).map((x) => x.id)
eq('by code', found(squawk(a.transponder!.mode3!)), [a.id])
eq('by squawk and code', found(`squawk ${squawk(a.transponder!.mode3!)}`), [a.id])
eq('by Mode S address', found(icao(a.transponder!.modeS!.address).toLowerCase()), [a.id])
eq('by serial, any case', found(a.altIds![0].id.toLowerCase()), [a.id])

// Emergencies: a squawk, however old, or a flag; an operator's word, either way, stands.
const asked = { at: 0, by: 'a1' }
eq('7700 is an emergency', emergencyOf({ transponder: { mode3: 7700, asked } }), { code: 7700, declared: false })
eq('7600 too', emergencyText(emergencyOf({ transponder: { mode3: 7600, asked } })!), 'Emergency · 7600')
eq('7000 is not', emergencyOf({ transponder: { mode3: 7000, asked } }), null)
eq('ended by an operator', emergencyOf({ transponder: { mode3: 7700, asked }, flags: {}, decisions: { emergency: {} } }), null)
eq('declared by one', emergencyOf({ flags: { emergency: true }, decisions: { emergency: {} } }), { declared: true })
eq('flagged by its publisher', emergencyOf({ flags: { emergency: true } }), { declared: false })

// `starred` lists only what is starred.
const starred = { ...INITIAL_ASSETS[0], flags: { starred: true } }
eq('starred finds the starred', [starred, ...INITIAL_ASSETS.slice(1)].filter((x) => assetMatches(x, ['starred'], [])).map((x) => x.id), [starred.id])

// What IFF suggests: the table the node's identity.rs checks too.
for (const row of table.rows) {
  const now = 1000
  const transponder = row.reply ? { mode5: { platformId: 1, reply: row.reply as IffReply }, asked: { at: now - row.ageS, by: 'a1' } } : undefined
  eq(`suggestion ${JSON.stringify(row)}`, suggestionOf({ transponder, disposition: row.disposition as Disposition }, now), row.suggest)
}

// NATO symbol ids: the table the node's symbology.rs checks too.
for (const row of sidcs.rows) {
  const disposition = row.disposition as Disposition
  const got = row.template === 'asset' ? assetSidc({ kind: row.domain as AssetKind, disposition }) : trackSidc({ platform: row.platform as Platform, disposition })
  eq(`sidc ${JSON.stringify(row)}`, got, row.sidc)
}
eq("a publisher's symbol wins", trackSidc({ platform: 'person', disposition: 'friendly', sidc: 'SFGPUC---------' }), 'SFGPUC---------')

console.log(failed ? `${failed} of ${n} failed` : `identity: ${n} checks pass`)
if (failed) process.exit(1)
