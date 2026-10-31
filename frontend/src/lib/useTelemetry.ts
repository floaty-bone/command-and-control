import { useMemo, useState } from 'react'
import type { Asset } from '../data/assets'

/** How far back the recorded telemetry reaches, in seconds. */
export const TELEMETRY_WINDOW_S = 10 * 60

/** One report from an asset, as it was when it arrived. */
export interface Sample {
  /** When the asset reported it (`lastHeard`), in simulation seconds. */
  t: number
  alt: number
  speed: number
  heading: number
  /** Percent of charge or fuel. */
  level: number
}

/**
 * Every asset's recent reports, kept in the browser from the live picture: one sample each time an
 * asset's `lastHeard` moves on, the last ten minutes of them. It starts empty when the page opens;
 * the gateway's history keeps positions only, so there is nothing further back to ask for.
 *
 * Recorded as each new asset list arrives, so a panel re-rendered by the same update already sees the
 * newest sample. Recording is idempotent (a report is kept once, by its time), and the map is the
 * same object every time.
 */
export function useTelemetry(assets: Asset[]): ReadonlyMap<string, readonly Sample[]> {
  const [store] = useState(() => new Map<string, Sample[]>())
  return useMemo(() => {
    record(store, assets)
    return store
  }, [store, assets])
}

function record(store: Map<string, Sample[]>, assets: Asset[]) {
  for (const a of assets) {
    const samples = store.get(a.id) ?? []
    const last = samples[samples.length - 1]
    if (last && a.lastHeard <= last.t) continue
    samples.push({ t: a.lastHeard, alt: a.alt, speed: a.speed, heading: a.heading, level: a.battery })
    const from = a.lastHeard - TELEMETRY_WINDOW_S
    while (samples.length && samples[0].t < from) samples.shift()
    store.set(a.id, samples)
  }
}

/**
 * Where a chart's time axis starts: ten minutes back, or the first report recorded if that is more
 * recent, so a few seconds of history fill the width rather than a sliver at its end.
 */
export const windowStart = (samples: readonly Sample[], now: number) => Math.max(now - TELEMETRY_WINDOW_S, samples[0]?.t ?? now - TELEMETRY_WINDOW_S)

/** "Last 45 s", "Last 6 min": how far back a chart reaches. */
export const spanLabel = (seconds: number) => `Last ${seconds < 90 ? `${Math.max(1, Math.round(seconds))} s` : `${Math.round(seconds / 60)} min`}`

/** The typical gap between reports, in seconds: the median, so one late report doesn't move it. */
export function reportInterval(samples: readonly Sample[]): number | null {
  if (samples.length < 3) return null
  const gaps = samples.slice(1).map((s, i) => s.t - samples[i].t).sort((a, b) => a - b)
  return gaps[Math.floor(gaps.length / 2)]
}

/** Metres a minute up (positive) or down, over the last half minute of reports. */
export function climbRate(samples: readonly Sample[]): number | null {
  const last = samples[samples.length - 1]
  if (!last) return null
  const first = samples.find((s) => s.t >= last.t - 30)
  if (!first || last.t - first.t < 5) return null
  return ((last.alt - first.alt) / (last.t - first.t)) * 60
}
