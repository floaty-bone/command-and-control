import type { Asset } from './assets'
import { ago } from './tracks'

/** Something wrong with the machine itself, fused to one short line: what, and how bad. */
export interface Problem {
  id: string
  level: 'caution' | 'warning'
  /** What has the problem: "Battery", "Engine EGT", "No contact". */
  what: string
  /** How it stands: "Low: 21% · 14 min left", "812 °C". */
  detail: string
  /** For a link problem, when it was last heard (app seconds), read out as time ago. */
  since?: number
}

/**
 * What about this asset needs the operator, and nothing else. The node works it out (its link, its
 * health components, any reading past a limit, warnings first) and serves it on the asset; a healthy
 * asset has none and the panel stays quiet. All that is left here is saying how long ago, live.
 */
export function problemsOf(asset: Asset, time: number): Problem[] {
  return (asset.problems ?? []).map((p) => (p.since === undefined ? p : { ...p, detail: `${p.detail} ${ago(time, p.since)}` }))
}
