/**
 * How sure a position is (Lattice's `locationUncertainty`): a 2×2 covariance on the ground, in square metres
 * north and east, and the ellipse an operator sees. Flat-earth, like everything else on this map: fine for an
 * area a few tens of kilometres across, and nowhere near the poles or the antimeridian.
 */

/** A position covariance: variance north, the north-east term, variance east (m²). */
export interface Cov {
  nn: number
  ne: number
  ee: number
}

/** The ground a thing is within, with `probability`; the long axis `orientationDeg` clockwise from north. */
export interface Ellipse {
  probability: number
  semiMajorM: number
  semiMinorM: number
  orientationDeg: number
}

/** A sensor's error: one standard deviation along the line of sight (growing with range) and across it. */
export interface SensorError {
  rangeSigmaM: number
  /** Range error added per metre of range: one camera judges distance poorly, a radar well. */
  rangeShare: number
  bearingSigmaDeg: number
}

/** The 95% ellipse is this many standard deviations along each axis (√ of χ² for 2 degrees of freedom). */
const K95 = Math.sqrt(-2 * Math.log(0.05))
/** The squared distance, in standard deviations, inside which two positions could be one (95%). */
export const GATE_95 = K95 * K95
/** An ellipse is never drawn or reckoned smaller than this: no sensor knows a position to the centimetre. */
const MIN_M = 1
/** Nor larger: past this the position is as good as unknown, and an ellipse would cover the map. */
export const MAX_M = 2000

const rad = (deg: number) => (deg * Math.PI) / 180

/** A circle of 1σ `sigmaM`. */
export const round = (sigmaM: number): Cov => ({ nn: sigmaM ** 2, ne: 0, ee: sigmaM ** 2 })

/** What one sensor measures of a thing `rangeM` away on `bearingDeg`: tight across the line of sight or along it. */
export function measured(rangeM: number, bearingDeg: number, e: SensorError): Cov {
  const along = Math.max(MIN_M, e.rangeSigmaM + e.rangeShare * rangeM)
  const across = Math.max(MIN_M, rangeM * rad(e.bearingSigmaDeg))
  return rotate(along ** 2, across ** 2, bearingDeg)
}

/** A covariance with variance `a` along `bearingDeg` and `b` across it. */
function rotate(a: number, b: number, bearingDeg: number): Cov {
  const n = Math.cos(rad(bearingDeg))
  const e = Math.sin(rad(bearingDeg))
  return { nn: a * n * n + b * e * e, ne: (a - b) * n * e, ee: a * e * e + b * n * n }
}

const det = (c: Cov) => c.nn * c.ee - c.ne * c.ne

function inverse(c: Cov): Cov {
  const d = det(c) || 1e-9
  return { nn: c.ee / d, ne: -c.ne / d, ee: c.nn / d }
}

const add = (a: Cov, b: Cov): Cov => ({ nn: a.nn + b.nn, ne: a.ne + b.ne, ee: a.ee + b.ee })
const scale = (c: Cov, k: number): Cov => ({ nn: c.nn * k, ne: c.ne * k, ee: c.ee * k })

/** Two independent measurements of one thing, combined: never less sure than the better of them. */
export const fuse = (a: Cov, b: Cov): Cov => inverse(add(inverse(a), inverse(b)))

/** A covariance grown by `m` metres of 1σ all round, as unseen motion would. */
export const grow = (c: Cov, sigmaM: number): Cov => add(c, round(sigmaM))

/**
 * Two estimates that may share error they don't say (two pictures fed by overlapping sensors), combined by
 * covariance intersection (ARCHITECTURE §4.4): consistent whatever they share, at the cost of being less sure
 * than if they were independent. The weight is the one giving the smallest ellipse.
 */
export function intersect(a: Cov, b: Cov): Cov {
  const ia = inverse(a)
  const ib = inverse(b)
  let best = det(a) <= det(b) ? a : b
  for (let w = 0.05; w < 1; w += 0.05) {
    const c = inverse(add(scale(ia, w), scale(ib, 1 - w)))
    if (det(c) < det(best)) best = c
  }
  return best
}

/** The 95% ellipse of a covariance. */
export function ellipseOf(c: Cov): Ellipse {
  const mid = (c.nn + c.ee) / 2
  const half = Math.sqrt(((c.nn - c.ee) / 2) ** 2 + c.ne ** 2)
  const big = mid + half
  const small = Math.max(0, mid - half)
  // The eigenvector of the larger eigenvalue, as a bearing: atan2 of its east over its north part.
  const orientation = (Math.atan2(2 * c.ne, c.nn - c.ee) * 90) / Math.PI
  return {
    probability: 0.95,
    semiMajorM: clamp(K95 * Math.sqrt(big)),
    semiMinorM: clamp(K95 * Math.sqrt(small)),
    orientationDeg: (orientation + 360) % 180,
  }
}

const clamp = (m: number) => Math.min(MAX_M, Math.max(MIN_M, m))

/** The covariance a 95% ellipse stands for. */
export function covOf(e: Ellipse): Cov {
  const k = e.probability > 0 && e.probability < 1 ? Math.sqrt(-2 * Math.log(1 - e.probability)) : K95
  return rotate((e.semiMajorM / k) ** 2, (e.semiMinorM / k) ** 2, e.orientationDeg)
}

/** An ellipse grown `m` metres along both axes: how far the thing could have gone since it was measured. */
export const widened = (e: Ellipse, m: number): Ellipse =>
  m <= 0 ? e : { ...e, semiMajorM: clamp(e.semiMajorM + m), semiMinorM: clamp(e.semiMinorM + m) }

/** The squared distance between two positions in standard deviations, under the sum of their covariances. */
export function separation(dNorthM: number, dEastM: number, a: Cov, b: Cov): number {
  const i = inverse(add(a, b))
  return dNorthM * dNorthM * i.nn + 2 * dNorthM * dEastM * i.ne + dEastM * dEastM * i.ee
}

/** A lower-triangular L with L·Lᵀ = c, to draw an error with that covariance from two unit normals. */
export function cholesky(c: Cov): { a: number; b: number; d: number } {
  const a = Math.sqrt(Math.max(0, c.nn))
  const b = a > 0 ? c.ne / a : 0
  return { a, b, d: Math.sqrt(Math.max(0, c.ee - b * b)) }
}

/** The ellipse's outline as `n` points round it, metres north and east of its centre. */
export function outlineOf(e: Ellipse, n = 48): { north: number; east: number }[] {
  const o = rad(e.orientationDeg)
  return Array.from({ length: n }, (_, i) => {
    const t = (i / n) * 2 * Math.PI
    const along = e.semiMajorM * Math.cos(t)
    const across = e.semiMinorM * Math.sin(t)
    return { north: along * Math.cos(o) - across * Math.sin(o), east: along * Math.sin(o) + across * Math.cos(o) }
  })
}

/** "±40 m", "±1.2 km": the long semi-axis, rounded as an operator reads it. */
export function plusMinus(e: Ellipse): string {
  const m = e.semiMajorM
  if (m >= 1000) return `±${(m / 1000).toFixed(1)} km`
  return `±${m < 100 ? Math.max(5, Math.round(m / 5) * 5) : Math.round(m / 10) * 10} m`
}

/** The ellipse in full, for a tooltip: "95%: 40 × 12 m, long axis 065°". */
export const ellipseText = (e: Ellipse) =>
  `${Math.round(e.probability * 100)}%: ${Math.round(e.semiMajorM)} × ${Math.round(e.semiMinorM)} m, long axis ${String(Math.round(e.orientationDeg) % 180).padStart(3, '0')}°`
