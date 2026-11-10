/**
 * When an order goes and ends (REWORK_PLAN section 2): what the operator types, read against the node's
 * clock, and how a time is shown. Times are local, with UTC beside them, "14:30 (1330Z)"; a typed time
 * is local unless written with a Z. Every time here is in seconds on the node's clock.
 */

/** How far ahead an order may be given for: the node refuses more (`tasks::MAX_AHEAD_MS`). */
export const MAX_AHEAD_S = 7 * 24 * 3600
/** Closer than this, a start is now. */
const SOON_S = 10

/** When the next order goes: its start (null for now) and its end (null until done), as typed. */
export interface When {
  start: Start
  end: End
}
/** Now; after a while from when it is set; or at a time. */
export type Start = null | { in: number } | { at: number }
/** Until done; for a while from its start; or at a time. */
export type End = null | { for: number } | { at: number }

export const NOW: When = { start: null, end: null }

/** A start as a time on the node's clock, or null for now. */
export function startAt(s: Start, now: number): number | null {
  if (!s) return null
  return 'in' in s ? now + s.in : s.at
}

/** An end as a time on the node's clock, or null until done. */
export function endAt(e: End, start: number): number | null {
  if (!e) return null
  return 'for' in e ? start + e.for : e.at
}

export type Read<T> = { ok: true; value: T } | { ok: false; why: string }

const WEEKDAYS = ['sun', 'mon', 'tue', 'wed', 'thu', 'fri', 'sat']
const MONTHS = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec']

/** "90", "90m", "1h30", "1h 30m", "+1:30", "2h": a duration in seconds, or null if it isn't one. */
function duration(text: string): number | null {
  const signed = text.trim().startsWith('+')
  const t = text.replace(/^\s*\+/, '').replace(/\s+/g, '')
  // A bare number of three or four figures is a time of day ("1430"); minutes say so ("120m", "+120").
  let m = /^(\d+)(m?)$/.exec(t)
  if (m && (m[2] || signed || m[1].length <= 2)) return Number(m[1]) * 60
  m = /^(\d+)h(?:(\d+)m?)?$/.exec(t)
  if (m) return Number(m[1]) * 3600 + Number(m[2] ?? 0) * 60
  if (signed) {
    m = /^(\d+):(\d{2})$/.exec(t)
    if (m) return Number(m[1]) * 3600 + Number(m[2]) * 60
  }
  return null
}

/** "14:30", "1430", "06:30Z", "0630Z": hours and minutes, and whether it is UTC. */
function clock(text: string): { h: number; m: number; utc: boolean } | null {
  const m = /^(\d{1,2}):?(\d{2})(z?)$/i.exec(text.trim())
  if (!m) return null
  const [h, min] = [Number(m[1]), Number(m[2])]
  if (h > 23 || min > 59) return null
  return { h, m: min, utc: m[3] !== '' }
}

/** Seconds for a date and a time of day, in the local zone or UTC. */
function at(y: number, mo: number, d: number, c: { h: number; m: number; utc: boolean }): number {
  const ms = c.utc ? Date.UTC(y, mo, d, c.h, c.m) : new Date(y, mo, d, c.h, c.m).getTime()
  return ms / 1000
}

/** A day, a month and a year as the zone the time is in sees "now". */
function today(now: number, utc: boolean) {
  const d = new Date(now * 1000)
  return utc
    ? { y: d.getUTCFullYear(), mo: d.getUTCMonth(), d: d.getUTCDate(), wd: d.getUTCDay() }
    : { y: d.getFullYear(), mo: d.getMonth(), d: d.getDate(), wd: d.getDay() }
}

/**
 * A point in time as typed: a time of day (the next one), a day and a time ("tomorrow 06:00", "tue
 * 06:00"), or a date and a time ("2 nov 06:00", "11-02 06:00", "2026-11-02 06:00"). Null if it isn't one.
 */
function moment(text: string, now: number): number | null {
  const t = text.trim().toLowerCase().replace(/\s+/g, ' ')
  const parts = t.split(' ')
  const c = clock(parts[parts.length - 1])
  if (!c) return null
  const day = parts.slice(0, -1).join(' ')
  const base = today(now, c.utc)
  if (!day) {
    const s = at(base.y, base.mo, base.d, c)
    return s > now ? s : at(base.y, base.mo, base.d + 1, c)
  }
  if (day === 'today') return at(base.y, base.mo, base.d, c)
  if (day === 'tomorrow') return at(base.y, base.mo, base.d + 1, c)
  const wd = WEEKDAYS.indexOf(day.slice(0, 3))
  if (wd >= 0 && WEEKDAYS.some((w) => day.startsWith(w))) {
    const ahead = (wd - base.wd + 7) % 7
    const s = at(base.y, base.mo, base.d + ahead, c)
    return s > now ? s : at(base.y, base.mo, base.d + ahead + 7, c)
  }
  // "2 nov", "nov 2", "11-02", "2026-11-02".
  let m = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(day)
  if (m) return at(Number(m[1]), Number(m[2]) - 1, Number(m[3]), c)
  let mo = -1
  let d = 0
  m = /^(\d{1,2})-(\d{1,2})$/.exec(day)
  if (m) [mo, d] = [Number(m[1]) - 1, Number(m[2])]
  m = /^(\d{1,2}) ([a-z]+)$/.exec(day) ?? null
  if (m && MONTHS.indexOf(m[2].slice(0, 3)) >= 0) [mo, d] = [MONTHS.indexOf(m[2].slice(0, 3)), Number(m[1])]
  m = /^([a-z]+) (\d{1,2})$/.exec(day) ?? null
  if (m && MONTHS.indexOf(m[1].slice(0, 3)) >= 0) [mo, d] = [MONTHS.indexOf(m[1].slice(0, 3)), Number(m[2])]
  if (mo < 0 || d < 1 || d > 31) return null
  // A date without its year is the next one: this year's, or next year's once it has gone.
  const s = at(base.y, mo, d, c)
  return s > now - 86400 ? s : at(base.y + 1, mo, d, c)
}

/** What a start field says. Empty or "now" is now. */
export function readStart(text: string, now: number): Read<Start> {
  const t = text.trim().toLowerCase()
  if (!t || t === 'now') return { ok: true, value: null }
  const d = duration(t)
  if (d !== null) {
    if (d > MAX_AHEAD_S) return { ok: false, why: 'More than 7 days ahead' }
    return { ok: true, value: d < SOON_S ? null : { in: d } }
  }
  const s = moment(t, now)
  if (s === null) return { ok: false, why: 'Not a time: try 14:30, 1h30, tomorrow 06:00' }
  if (s <= now) return { ok: false, why: "That's in the past" }
  if (s > now + MAX_AHEAD_S) return { ok: false, why: 'More than 7 days ahead' }
  return { ok: true, value: s - now < SOON_S ? null : { at: s } }
}

/** What an end field says. Empty or "done" is until done; a duration counts from the start. */
export function readEnd(text: string, now: number, start: number): Read<End> {
  const t = text.trim().toLowerCase()
  if (!t || t === 'done') return { ok: true, value: null }
  const d = duration(t)
  if (d !== null) return d > 0 ? { ok: true, value: { for: d } } : { ok: false, why: 'Ends before it starts' }
  const s = moment(t, start > now ? start : now)
  if (s === null) return { ok: false, why: 'Not a time: try 16:00, 45m, done' }
  if (s <= start) return { ok: false, why: 'Ends before it starts' }
  return { ok: true, value: { at: s } }
}

const pad = (n: number) => String(n).padStart(2, '0')

/** "1330Z". */
export function zulu(t: number): string {
  const d = new Date(t * 1000)
  return `${pad(d.getUTCHours())}${pad(d.getUTCMinutes())}Z`
}

// One formatter each, made once: `toLocaleDateString` builds a new one on every call (about a millisecond each in
// Chrome), and the inspector formats every line of an asset's activity on every tick.
const WEEKDAY = new Intl.DateTimeFormat('en-GB', { weekday: 'short' })
const DAY_MONTH = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short' })
const FULL_DAY = new Intl.DateTimeFormat('en-GB', { weekday: 'short', day: 'numeric', month: 'short' })
/** Whether two moments fall on the same local day. */
const sameDay = (a: Date, b: Date) => a.getDate() === b.getDate() && a.getMonth() === b.getMonth() && a.getFullYear() === b.getFullYear()
/** The local day before a time of day when it isn't today's: "Tue ". */
const dayBefore = (d: Date, now: number) => (sameDay(d, new Date(now * 1000)) ? '' : `${WEEKDAY.format(d)} `)

/** "14:30 (1330Z)", with the day before it when it isn't today: "Tue 06:00 (0500Z)", or the date past a week. */
export function timeText(t: number, now: number): string {
  const d = new Date(t * 1000)
  const n = new Date(now * 1000)
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())} (${zulu(t)})`
  if (sameDay(d, n)) return hm
  if (Math.abs(t - now) < 6 * 86400) return `${WEEKDAY.format(d)} ${hm}`
  return `${DAY_MONTH.format(d)} ${hm}`
}

/** "Sun 2 Nov 14:30 (1330Z)": a time with its full day, for the field's reading of what was typed. */
export function fullText(t: number): string {
  const d = new Date(t * 1000)
  const day = FULL_DAY.format(d).replace(',', '')
  return `${day} ${pad(d.getHours())}:${pad(d.getMinutes())} (${zulu(t)})`
}

/** "2 h 15 min", "45 min", "3 d 2 h": a while, rounded to the minute. */
export function whileText(s: number): string {
  const m = Math.max(0, Math.round(s / 60))
  if (m < 60) return `${m} min`
  const h = Math.floor(m / 60)
  if (h < 24) return m % 60 ? `${h} h ${pad(m % 60)} min` : `${h} h`
  const d = Math.floor(h / 24)
  return h % 24 ? `${d} d ${h % 24} h` : `${d} d`
}

/** What a field understood, in full: "Sun 2 Nov 14:30 (1330Z) · in 1 h 12 min", "Now", "When done". */
export function startReading(s: Start, now: number): string {
  const t = startAt(s, now)
  return t === null ? 'Now' : `${fullText(t)} · in ${whileText(t - now)}`
}
export function endReading(e: End, start: number): string {
  const t = endAt(e, start)
  return t === null ? 'When done' : `${fullText(t)} · after ${whileText(t - start)}`
}

/** The When tool's label: "Now", "14:30", "In 15 min", "Tue 06:00", with the end: "14:30–16:00", "14:30 · 45 min". */
export function whenLabel(w: When, now: number): string {
  const short = (t: number) => {
    const d = new Date(t * 1000)
    const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`
    return `${dayBefore(d, now)}${hm}`
  }
  const start = !w.start ? 'Now' : 'in' in w.start ? `In ${whileText(w.start.in)}` : short(w.start.at)
  if (!w.end) return start
  if ('for' in w.end) return `${start} · ${whileText(w.end.for)}`
  return `${start}–${short(w.end.at)}`
}

/** The text a field opens with, for an order's times as they stand. */
export function startField(t: number | undefined, now: number): string {
  if (!t || t <= now) return ''
  return localField(t, now)
}
export function endField(t: number | undefined, now: number): string {
  return t ? localField(t, now) : ''
}
function localField(t: number, now: number): string {
  const d = new Date(t * 1000)
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`
  if (sameDay(d, new Date(now * 1000))) return hm
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${hm}`
}

/** A history entry's UTC times ("2026-11-02T06:00Z") read in the display's zone: "Tue 07:00 (0600Z)". */
export function localTimes(text: string, now = Date.now() / 1000): string {
  return text.replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}Z/g, (iso) => timeText(Date.parse(iso) / 1000, now))
}

/** "14:30", or with its day when it isn't today: "Tue 06:00". */
export function shortTime(t: number, now: number): string {
  const d = new Date(t * 1000)
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`
  return `${dayBefore(d, now)}${hm}`
}

/** A start set for a time that has gone by before the order was given. */
export const passed = (w: When, now: number) => !!w.start && 'at' in w.start && w.start.at <= now

/** A moment in a log: "14:30:05", or with its day when it isn't today: "Tue 06:00:00". */
export function clockTime(t: number, now: number): string {
  const d = new Date(t * 1000)
  const hms = `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
  return `${dayBefore(d, now)}${hms}`
}
