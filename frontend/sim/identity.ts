import { isAirborne } from '../src/data/contacts'
import { metresBetween } from '../src/data/geo'
import { iffOf } from '../src/data/identity'
import { initialWorld, stepWorld } from '../src/data/tasks'
import { vehicleOf } from '../src/vehicles'

/**
 * Identity and IFF (IDENTITY_PLAN.md), checked headless: `npm run sim:identity`. The demo's world runs ten minutes
 * and what interrogation puts on the tracks is held against the truth only the simulator knows.
 */

declare const process: { exit(code?: number): never }

let failed = 0
let n = 0
const check = (what: string, ok: boolean, detail = '') => {
  n++
  if (!ok) {
    failed++
    console.log(`FAIL ${what}${detail ? `: ${detail}` : ''}`)
  } else console.log(`ok   ${what}`)
}

// --- Step 2: interrogation -------------------------------------------------------------------------

let world = initialWorld([])
/** Per air track of the coalition UAV: when an interrogator first had it in reach, until it answered. */
let reachSince: number | null = null
let answered = false
let slowest = 0
let friendAnswers = 0
let hostileAsked = 0
let hostileWrong = 0
let civil = { asked: 0, modeS: 0, flightId: 0, emergency: 0 }
let groundAsked = 0
for (let s = 1; s <= 900; s++) {
  world = stepWorld(world, 1)
  const time = world.time
  const interrogators = world.assets.filter((a) => vehicleOf(a).iff && a.link !== 'offline')
  for (const t of world.tracks) {
    if (!isAirborne(t.platform)) {
      if (t.transponder) groundAsked++
      continue
    }
    const fresh = t.transponder?.asked && time - t.transponder.asked.at < 1
    if (t.contactId === 'c8' && t.picture === 'air') {
      const reach = t.trackedBy.length > 0 && interrogators.some((a) => metresBetween(a.lat, a.lon, t.lat, t.lon) <= vehicleOf(a).iff!.rangeM)
      if (reach && reachSince === null) (reachSince = time), (answered = false)
      if (!reach) reachSince = null
      // The first valid answer after it came into reach: how long that took.
      if (reachSince !== null && !answered && t.transponder?.mode5?.reply === 'correct' && t.transponder.asked!.at >= reachSince) {
        slowest = Math.max(slowest, t.transponder.asked!.at - reachSince)
        answered = true
        friendAnswers++
      }
    }
    if (t.contactId === 'c3' && fresh) {
      hostileAsked++
      if (t.transponder!.mode5?.reply !== 'none' || t.transponder!.mode3 !== undefined) hostileWrong++
    }
    if (t.contactId === 'c9' && fresh) {
      civil.asked++
      if (t.transponder!.modeS?.address === 0x0201a3) civil.modeS++
      if (t.transponder!.modeS?.flightId === 'CNTKA') civil.flightId++
      if (t.transponder!.mode3 === 7700) civil.emergency++
    }
  }
}
check('the coalition UAV answers a valid Mode 5', friendAnswers > 0)
check('within 10 s of an interrogator having it in reach', slowest <= 10, `took ${slowest} s`)
check('the hostile UAV is asked and answers nothing', hostileAsked > 0 && hostileWrong === 0, `${hostileWrong} of ${hostileAsked} wrong`)
check('the civil aircraft carries its Mode S address and flight id', civil.asked > 0 && civil.modeS === civil.asked && civil.flightId === civil.asked)
check('the civil aircraft is heard squawking 7700', civil.emergency > 0)
check('no ground track is ever asked', groundAsked === 0, `${groundAsked} times`)
const last = world.tracks.find((t) => t.contactId === 'c3')
check('a reply reads in the IFF cell', !!last && iffOf(last.transponder, world.time)?.text === 'None', JSON.stringify(last && iffOf(last.transponder, world.time)))

console.log(failed ? `${failed} of ${n} failed` : `identity: ${n} checks pass`)
if (failed) process.exit(1)
