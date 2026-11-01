import { endAt, localTimes, readEnd, readStart, startAt, timeText, whenLabel, zulu, type End, type Read, type Start } from './when'

/**
 * The time fields (REWORK_PLAN section 2), checked without a browser: `npm run check:when`. Every row of
 * the design's table, either side of midnight, in the machine's own zone and in UTC, and the refusals.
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
const local = (y: number, mo: number, d: number, h: number, m: number) => new Date(y, mo, d, h, m).getTime() / 1000
const utc = (y: number, mo: number, d: number, h: number, m: number) => Date.UTC(y, mo, d, h, m) / 1000
const start = (text: string, now: number) => {
  const r: Read<Start> = readStart(text, now)
  return r.ok ? startAt(r.value, now) : r.why
}
const end = (text: string, now: number, from: number) => {
  const r: Read<End> = readEnd(text, now, from)
  return r.ok ? endAt(r.value, from) : r.why
}

// Sunday 1 November 2026, 13:18:20 local.
const now = local(2026, 10, 1, 13, 18) + 20

// Now.
eq('empty', start('', now), null)
eq('now', start('now', now), null)
eq('5 s ahead is now', start('0m', now), null)

// After a while.
for (const t of ['15', '15m', '+15', ' 15 m ']) eq(t, start(t, now), now + 900)
for (const t of ['1h30', '1h 30m', '90m', '+1:30', '+90']) eq(t, start(t, now), now + 5400)
eq('2h', start('2h', now), now + 7200)

// A time of day: the next one.
eq('14:30', start('14:30', now), local(2026, 10, 1, 14, 30))
eq('1430', start('1430', now), local(2026, 10, 1, 14, 30))
eq('09:00 has gone: tomorrow', start('09:00', now), local(2026, 10, 2, 9, 0))
eq('0630Z', start('0630Z', now), utc(2026, 10, 1, 6, 30) > now ? utc(2026, 10, 1, 6, 30) : utc(2026, 10, 2, 6, 30))
eq('06:30z', start('06:30z', now), start('0630Z', now))

// A day and a time.
eq('tomorrow 06:00', start('tomorrow 06:00', now), local(2026, 10, 2, 6, 0))
eq('tue 06:00', start('tue 06:00', now), local(2026, 10, 3, 6, 0))
eq('Tuesday 06:00', start('Tuesday 06:00', now), local(2026, 10, 3, 6, 0))
eq('sun 12:00 is next Sunday', start('sun 12:00', now), local(2026, 10, 8, 12, 0))
eq('sun 15:00 is today', start('sun 15:00', now), local(2026, 10, 1, 15, 0))

// A date and a time.
eq('2 nov 06:00', start('2 nov 06:00', now), local(2026, 10, 2, 6, 0))
eq('nov 2 06:00', start('nov 2 06:00', now), local(2026, 10, 2, 6, 0))
eq('11-02 06:00', start('11-02 06:00', now), local(2026, 10, 2, 6, 0))
eq('2026-11-02 06:00', start('2026-11-02 06:00', now), local(2026, 10, 2, 6, 0))
eq('2026-11-02 0600Z', start('2026-11-02 0600Z', now), utc(2026, 10, 2, 6, 0))

// Either side of midnight: at 23:50, "00:10" is ten minutes ahead, tomorrow.
const late = local(2026, 10, 1, 23, 50)
eq('00:10 at 23:50', start('00:10', late), local(2026, 10, 2, 0, 10))
eq('tomorrow 00:10 at 23:50', start('tomorrow 00:10', late), local(2026, 10, 2, 0, 10))

// Refused, with why.
eq('nonsense', start('soon', now), 'Not a time: try 14:30, 1h30, tomorrow 06:00')
eq('25:00', start('25:00', now), 'Not a time: try 14:30, 1h30, tomorrow 06:00')
eq('in the past', start('today 09:00', now), "That's in the past")
eq('8 days', start('2026-11-09 14:00', now), 'More than 7 days ahead')
eq('200h', start('200h', now), 'More than 7 days ahead')

// The end: until done, for a while from the start, or at a time after it.
const from = local(2026, 10, 1, 14, 30)
eq('done', end('done', now, from), null)
eq('empty end', end('', now, from), null)
eq('45m from the start', end('45m', now, from), from + 2700)
eq('16:00', end('16:00', now, from), local(2026, 10, 1, 16, 0))
eq('14:00 is before 14:30: tomorrow', end('14:00', now, from), local(2026, 10, 2, 14, 0))
eq('today 14:00 ends before it starts', end('today 14:00', now, from), 'Ends before it starts')

// What is shown.
eq('zulu', zulu(utc(2026, 10, 1, 13, 30)), '1330Z')
const z = (t: number) => zulu(t)
eq('today', timeText(local(2026, 10, 1, 14, 30), now), `14:30 (${z(local(2026, 10, 1, 14, 30))})`)
eq('another day', timeText(local(2026, 10, 3, 6, 0), now), `Tue 06:00 (${z(local(2026, 10, 3, 6, 0))})`)
eq('label now', whenLabel({ start: null, end: null }, now), 'Now')
eq('label in', whenLabel({ start: { in: 900 }, end: null }, now), 'In 15 min')
eq('label at, to', whenLabel({ start: { at: from }, end: { at: local(2026, 10, 1, 16, 0) } }, now), '14:30–16:00')
eq('label at, for', whenLabel({ start: { at: from }, end: { for: 2700 } }, now), '14:30 · 45 min')
eq('label tomorrow', whenLabel({ start: { at: local(2026, 10, 3, 6, 0) }, end: null }, now), 'Tue 06:00')
eq(
  'history times read locally',
  localTimes('From 2026-11-01T13:30Z, to 2026-11-01T14:00Z', now),
  `From ${timeText(utc(2026, 10, 1, 13, 30), now)}, to ${timeText(utc(2026, 10, 1, 14, 0), now)}`,
)

console.log(failed ? `${failed} of ${n} failed` : `ok ${n} checks`)
process.exit(failed ? 1 : 0)
