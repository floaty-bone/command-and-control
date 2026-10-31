import { formatRuntime, runtimeS, type Asset } from './assets'
import { componentsOf } from './health'
import { ago } from './tracks'
import { bandOf } from './vehicleTelemetry'

/** Something wrong with the machine itself, fused to one short line: what, and how bad. */
export interface Problem {
  id: string
  level: 'caution' | 'warning'
  /** What has the problem: "Battery", "Engine EGT", "Link". */
  what: string
  /** How it stands: "Low: 21% · 14 min left", "812 °C". */
  detail: string
}

/** Silence this long, short of the link timing out, is worth knowing about: a few missed reports. */
const LATE_S = 10

/**
 * What about this asset needs the operator, and nothing else: the system runs itself, so a healthy
 * asset has no problems to show and the panel stays quiet. Fused from its link, its health components
 * and any of its telemetry past a limit, warnings first.
 *
 * With the link down that is the only problem: everything else is the last thing it said, and the
 * thing to deal with is that nobody is hearing it.
 */
export function problemsOf(asset: Asset, time: number): Problem[] {
  if (asset.link === 'offline') return [{ id: 'link', level: 'warning', what: 'No contact', detail: `Last heard ${ago(time, asset.lastHeard)}` }]
  const problems: Problem[] = []
  if (time - asset.lastHeard >= LATE_S) problems.push({ id: 'link', level: 'caution', what: 'Link', detail: `Late: last heard ${ago(time, asset.lastHeard)}` })

  let powerFlagged = false
  for (const c of componentsOf(asset)) {
    if (c.health === 'healthy' || c.id === 'datalink') continue
    const level = c.health === 'warn' ? 'caution' : 'warning'
    // Low power is the one an operator acts on by how long is left.
    const detail = c.id === 'battery' ? `${c.message} · ${formatRuntime(runtimeS(asset))} left` : c.message
    if (c.id === 'battery') powerFlagged = true
    problems.push({ id: c.id, level, what: c.name, detail })
  }

  for (const r of asset.telemetry?.readings ?? []) {
    const band = bandOf(r)
    if (band === 'normal') continue
    // A low pack's voltage or a low tank's quantity is the power problem already said above.
    if (powerFlagged && (r.group === 'Battery' || r.group === 'Fuel')) continue
    const value = r.value.toFixed(Math.abs(r.value) < 10 ? 1 : 0).replace('-', '−')
    problems.push({ id: r.id, level: band, what: `${r.group} ${r.name}`, detail: `${value}${r.unit ? ` ${r.unit}` : ''}` })
  }
  return problems.sort((a, b) => (a.level === b.level ? 0 : a.level === 'warning' ? -1 : 1))
}
