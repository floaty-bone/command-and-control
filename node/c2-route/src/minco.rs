//! MINCO, the minimum-control trajectory class of Wang, Zhou, Xu & Gao ("Geometrically Constrained Trajectory
//! Optimization for Multicopters", IEEE T-RO 38(5), 2022): a trajectory of `m` polynomial pieces of degree `2s - 1`
//! through `m - 1` intermediate waypoints `q` with durations `T`, with its start and end fixed up to derivative
//! `s - 1`, that minimises `∫ |p⁽ˢ⁾(t)|² dt` (s = 3: jerk, s = 4: snap). The coefficients are the solution of one
//! banded linear system `A(T) c = b(q)`, so they are found in O(m), and the gradient of any cost through the
//! coefficients and durations is carried back to the waypoints and durations in O(m) by the same factorisation
//! (the adjoint): a trajectory optimised in space and time together by a quasi-Newton method (`lbfgs`) on `q` and
//! `T` alone.
//!
//! Plain arithmetic in three dimensions, in whatever units the caller scales to: the route's refinement
//! (`search::refine`) scales time and distance so the durations are near 1, which keeps the system well conditioned.

use std::time::Instant;

pub type V3 = [f64; 3];

fn add(a: V3, b: V3, k: f64) -> V3 {
    [a[0] + k * b[0], a[1] + k * b[1], a[2] + k * b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// k! / (k - r)!, 0 for r > k.
fn falling(k: usize, r: usize) -> f64 {
    if r > k {
        return 0.0;
    }
    ((k - r + 1)..=k).fold(1.0, |acc, x| acc * x as f64)
}

/// The basis of derivative `r` at `t`: `out[k]` = d^r/dt^r t^k = k!/(k-r)! t^(k-r).
pub fn basis(n: usize, r: usize, t: f64, out: &mut [f64]) {
    for (k, o) in out.iter_mut().enumerate().take(n) {
        *o = if k < r { 0.0 } else { falling(k, r) * t.powi((k - r) as i32) };
    }
}

/// A banded matrix (lower bandwidth `p`, upper `q`), factorised in place as L·U without pivoting: MINCO's rows are
/// ordered so every pivot is a nonzero coefficient.
#[derive(Debug, Clone)]
struct Band {
    n: usize,
    p: usize,
    q: usize,
    a: Vec<f64>,
}

impl Band {
    fn new(n: usize, p: usize, q: usize) -> Band {
        Band { n, p, q, a: vec![0.0; n * (p + q + 1)] }
    }

    fn idx(&self, i: usize, j: usize) -> usize {
        debug_assert!(j + self.p >= i && j <= i + self.q, "({i},{j}) outside the band");
        i * (self.p + self.q + 1) + (j + self.p - i)
    }

    fn get(&self, i: usize, j: usize) -> f64 {
        self.a[self.idx(i, j)]
    }

    fn set(&mut self, i: usize, j: usize, v: f64) {
        let k = self.idx(i, j);
        self.a[k] = v;
    }

    fn factorise(&mut self) {
        let n = self.n;
        for k in 0..n {
            let pivot = self.get(k, k);
            for i in (k + 1)..(k + self.p + 1).min(n) {
                let lik = self.get(i, k);
                if lik == 0.0 {
                    continue;
                }
                let f = lik / pivot;
                self.set(i, k, f);
                for j in (k + 1)..(k + self.q + 1).min(n) {
                    let ukj = self.get(k, j);
                    if ukj != 0.0 {
                        let v = self.get(i, j) - f * ukj;
                        self.set(i, j, v);
                    }
                }
            }
        }
    }

    /// Solves A x = b in place.
    fn solve(&self, b: &mut [V3]) {
        let n = self.n;
        for i in 0..n {
            for j in i.saturating_sub(self.p)..i {
                let l = self.get(i, j);
                if l != 0.0 {
                    b[i] = add(b[i], b[j], -l);
                }
            }
        }
        for i in (0..n).rev() {
            for j in (i + 1)..(i + self.q + 1).min(n) {
                let u = self.get(i, j);
                if u != 0.0 {
                    b[i] = add(b[i], b[j], -u);
                }
            }
            let d = self.get(i, i);
            b[i] = [b[i][0] / d, b[i][1] / d, b[i][2] / d];
        }
    }

    /// Solves Aᵀ x = b in place: Uᵀ z = b, then Lᵀ x = z.
    fn solve_t(&self, b: &mut [V3]) {
        let n = self.n;
        for i in 0..n {
            for j in i.saturating_sub(self.q)..i {
                let u = self.get(j, i);
                if u != 0.0 {
                    b[i] = add(b[i], b[j], -u);
                }
            }
            let d = self.get(i, i);
            b[i] = [b[i][0] / d, b[i][1] / d, b[i][2] / d];
        }
        for i in (0..n).rev() {
            for j in (i + 1)..(i + self.p + 1).min(n) {
                let l = self.get(j, i);
                if l != 0.0 {
                    b[i] = add(b[i], b[j], -l);
                }
            }
        }
    }
}

/// A MINCO trajectory: set its waypoints and durations (`set`), then read it (`eval`) and carry a cost's gradient
/// back (`propagate`).
#[derive(Debug, Clone)]
pub struct Minco {
    /// The order: 3 minimises jerk (quintic pieces), 4 snap (septic).
    pub s: usize,
    /// Coefficients a piece.
    pub n: usize,
    head: Vec<V3>,
    tail: Vec<V3>,
    t: Vec<f64>,
    band: Band,
    /// `[piece × n]`: the coefficient of t^k of each piece, t from 0 at its start.
    c: Vec<V3>,
}

impl Minco {
    /// With its start and end fixed: position, velocity, acceleration … up to derivative `s - 1` (missing ones 0).
    pub fn new(s: usize, head: &[V3], tail: &[V3]) -> Minco {
        assert!((2..=4).contains(&s), "MINCO of order 2 to 4");
        let fill = |v: &[V3]| (0..s).map(|i| v.get(i).copied().unwrap_or([0.0; 3])).collect::<Vec<_>>();
        Minco { s, n: 2 * s, head: fill(head), tail: fill(tail), t: Vec::new(), band: Band::new(0, 0, 0), c: Vec::new() }
    }

    pub fn pieces(&self) -> usize {
        self.t.len()
    }

    pub fn durations(&self) -> &[f64] {
        &self.t
    }

    pub fn coefficients(&self) -> &[V3] {
        &self.c
    }

    /// The row of the waypoint constraint between piece `i` and `i + 1`, and of each derivative row evaluating piece
    /// `i` at its end: `(row, derivative)`.
    fn end_rows(&self, i: usize) -> Vec<(usize, usize)> {
        let (s, n, m) = (self.s, self.n, self.t.len());
        if i + 1 == m {
            return (0..s).map(|r| (n * m - s + r, r)).collect();
        }
        (0..n)
            .map(|mrow| {
                let row = s + n * i + mrow;
                let r = if mrow + 1 < s {
                    s + mrow
                } else if mrow + 1 == s {
                    0
                } else {
                    mrow - s
                };
                (row, r)
            })
            .collect()
    }

    /// Sets the intermediate waypoints (`m - 1`) and durations (`m`, each above 0) and solves for the coefficients.
    pub fn set(&mut self, q: &[V3], t: &[f64]) {
        let m = t.len();
        assert!(m >= 1 && q.len() + 1 == m, "m durations and m - 1 waypoints");
        let (s, n) = (self.s, self.n);
        let size = n * m;
        self.t = t.to_vec();
        let mut band = Band::new(size, n, n);
        let mut b = vec![[0.0; 3]; size];
        let mut beta = vec![0.0; n];
        for (r, h) in self.head.iter().enumerate() {
            band.set(r, r, falling(r, r));
            b[r] = *h;
        }
        for i in 0..m {
            let ti = t[i];
            for (row, r) in self.end_rows(i) {
                basis(n, r, ti, &mut beta);
                for (k, &v) in beta.iter().enumerate().skip(r) {
                    band.set(row, n * i + k, v);
                }
                if i + 1 == m {
                    b[row] = self.tail[r];
                } else if row == s + n * i + s - 1 {
                    // The waypoint: piece i ends there (no term of piece i + 1).
                    b[row] = q[i];
                } else {
                    // Continuity of derivative r: piece i + 1 starts where piece i ends.
                    band.set(row, n * (i + 1) + r, -falling(r, r));
                }
            }
        }
        band.factorise();
        band.solve(&mut b);
        self.band = band;
        self.c = b;
    }

    /// Derivative `r` of piece `i` at `t` from its start.
    pub fn eval(&self, i: usize, t: f64, r: usize) -> V3 {
        let n = self.n;
        let mut out = [0.0; 3];
        for k in r..n {
            out = add(out, self.c[n * i + k], falling(k, r) * t.powi((k - r) as i32));
        }
        out
    }

    /// The control effort `∫ |p⁽ˢ⁾|² dt` over every piece.
    pub fn energy(&self) -> f64 {
        let mut e = 0.0;
        for i in 0..self.t.len() {
            e += self.energy_piece(i, None, None);
        }
        e
    }

    /// Adds `w ×` the effort's gradient to `gc` (by coefficient) and `gt` (by duration).
    pub fn add_energy_grad(&self, w: f64, gc: &mut [V3], gt: &mut [f64]) {
        for i in 0..self.t.len() {
            self.energy_piece(i, Some((w, gc)), Some(gt));
        }
    }

    fn energy_piece(&self, i: usize, gc: Option<(f64, &mut [V3])>, gt: Option<&mut [f64]>) -> f64 {
        let (s, n) = (self.s, self.n);
        let ti = self.t[i];
        let c = &self.c[n * i..n * (i + 1)];
        let mut e = 0.0;
        let mut de_dt = 0.0;
        let mut grad = vec![[0.0; 3]; n];
        for k in s..n {
            for l in s..n {
                let w = falling(k, s) * falling(l, s);
                let p = (k + l + 1 - 2 * s) as i32;
                let cc = dot(c[k], c[l]);
                e += cc * w * ti.powi(p) / p as f64;
                de_dt += cc * w * ti.powi(p - 1);
                grad[k] = add(grad[k], c[l], 2.0 * w * ti.powi(p) / p as f64);
            }
        }
        if let Some((w, gc)) = gc {
            for k in s..n {
                gc[n * i + k] = add(gc[n * i + k], grad[k], w);
            }
            if let Some(gt) = gt {
                gt[i] += w * de_dt;
            }
        }
        e
    }

    /// Carries a cost's gradient by coefficient (`gc`) to the waypoints, and adds its part through the coefficients
    /// to `gt`, which holds the explicit gradient by duration: `gq` (`m - 1`) and `gt` (`m`) are then the total.
    pub fn propagate(&self, gc: &[V3], gt: &mut [f64], gq: &mut [V3]) {
        let (s, n, m) = (self.s, self.n, self.t.len());
        let mut lambda = gc.to_vec();
        self.band.solve_t(&mut lambda);
        for (i, g) in gq.iter_mut().enumerate().take(m.saturating_sub(1)) {
            *g = lambda[s + n * i + s - 1];
        }
        for (i, g) in gt.iter_mut().enumerate().take(m) {
            for (row, r) in self.end_rows(i) {
                let d = self.eval(i, self.t[i], r + 1);
                *g -= dot(lambda[row], d);
            }
        }
    }
}

/// GCOPTER's map from a free variable to a duration above 0: smooth, quadratic for long pieces, never 0.
pub fn duration(tau: f64) -> f64 {
    if tau > 0.0 { (0.5 * tau + 1.0) * tau + 1.0 } else { 1.0 / ((0.5 * tau - 1.0) * tau + 1.0) }
}

/// d duration / d tau.
pub fn duration_grad(tau: f64) -> f64 {
    if tau > 0.0 {
        tau + 1.0
    } else {
        let den = (0.5 * tau - 1.0) * tau + 1.0;
        (1.0 - tau) / (den * den)
    }
}

/// The free variable of a duration (the inverse of `duration`).
pub fn tau_of(t: f64) -> f64 {
    if t > 1.0 { (2.0 * t - 1.0).sqrt() - 1.0 } else { 1.0 - (2.0 / t - 1.0).sqrt() }
}

/// How a minimisation ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Minimised {
    pub f: f64,
    pub iterations: usize,
    pub evaluations: usize,
    pub converged: bool,
    pub out_of_time: bool,
}

/// L-BFGS's settings.
#[derive(Debug, Clone, Copy)]
pub struct Lbfgs {
    pub memory: usize,
    pub max_iterations: usize,
    /// Stops where |g| ≤ g_eps × max(1, |x|).
    pub g_eps: f64,
    /// Stops where the cost fell less than this share over the last `past` iterations.
    pub delta: f64,
    pub past: usize,
    pub deadline: Option<Instant>,
}

impl Default for Lbfgs {
    fn default() -> Lbfgs {
        Lbfgs { memory: 12, max_iterations: 300, g_eps: 1e-6, delta: 1e-6, past: 4, deadline: None }
    }
}

fn norm(v: &[f64]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn vdot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Minimises `f` (which writes its gradient into its second argument) from `x`, by limited-memory BFGS with a
/// weak-Wolfe line search (Lewis & Overton's bisection, which also copes with the kinks a penalty has).
pub fn lbfgs(x: &mut [f64], mut f: impl FnMut(&[f64], &mut [f64]) -> f64, o: &Lbfgs) -> Minimised {
    let n = x.len();
    let mut g = vec![0.0; n];
    let mut fx = f(x, &mut g);
    let mut evals = 1;
    let mut s_hist: Vec<Vec<f64>> = Vec::new();
    let mut y_hist: Vec<Vec<f64>> = Vec::new();
    let mut past: Vec<f64> = vec![fx];
    let mut d = vec![0.0; n];
    let mut xt = vec![0.0; n];
    let mut gt = vec![0.0; n];
    let (c1, c2) = (1e-4, 0.9);
    let out_of_time = |o: &Lbfgs| o.deadline.is_some_and(|d| Instant::now() >= d);
    if !fx.is_finite() {
        return Minimised { f: fx, iterations: 0, evaluations: evals, converged: false, out_of_time: false };
    }
    for it in 0..o.max_iterations {
        if norm(&g) <= o.g_eps * norm(x).max(1.0) {
            return Minimised { f: fx, iterations: it, evaluations: evals, converged: true, out_of_time: false };
        }
        if out_of_time(o) {
            return Minimised { f: fx, iterations: it, evaluations: evals, converged: false, out_of_time: true };
        }
        // The two-loop recursion.
        d.copy_from_slice(&g);
        let k = s_hist.len();
        let mut alpha = vec![0.0; k];
        for j in (0..k).rev() {
            let rho = 1.0 / vdot(&y_hist[j], &s_hist[j]);
            alpha[j] = rho * vdot(&s_hist[j], &d);
            for (di, yi) in d.iter_mut().zip(&y_hist[j]) {
                *di -= alpha[j] * yi;
            }
        }
        if k > 0 {
            let gamma = vdot(&s_hist[k - 1], &y_hist[k - 1]) / vdot(&y_hist[k - 1], &y_hist[k - 1]);
            d.iter_mut().for_each(|v| *v *= gamma);
        }
        for j in 0..k {
            let rho = 1.0 / vdot(&y_hist[j], &s_hist[j]);
            let beta = rho * vdot(&y_hist[j], &d);
            for (di, si) in d.iter_mut().zip(&s_hist[j]) {
                *di += (alpha[j] - beta) * si;
            }
        }
        d.iter_mut().for_each(|v| *v = -*v);
        let mut gd = vdot(&g, &d);
        if gd >= 0.0 {
            // Not a descent direction: start again from steepest descent.
            s_hist.clear();
            y_hist.clear();
            d.iter_mut().zip(&g).for_each(|(di, gi)| *di = -gi);
            gd = vdot(&g, &d);
        }
        // The first step scaled to a unit move.
        let mut step = if k == 0 { 1.0 / norm(&d).max(1e-12) } else { 1.0 };
        let (mut lo, mut hi) = (0.0, f64::INFINITY);
        let mut taken = None;
        for _ in 0..40 {
            for i in 0..n {
                xt[i] = x[i] + step * d[i];
            }
            let ft = f(&xt, &mut gt);
            evals += 1;
            if !ft.is_finite() || ft > fx + c1 * step * gd {
                hi = step;
            } else if vdot(&gt, &d) < c2 * gd {
                lo = step;
            } else {
                taken = Some(ft);
                break;
            }
            step = if hi.is_finite() { 0.5 * (lo + hi) } else { 2.0 * step };
            if hi.is_finite() && hi - lo < 1e-14 {
                break;
            }
        }
        let Some(ft) = taken else {
            // No step found: as good as it gets from here.
            return Minimised { f: fx, iterations: it, evaluations: evals, converged: true, out_of_time: out_of_time(o) };
        };
        let sv: Vec<f64> = (0..n).map(|i| xt[i] - x[i]).collect();
        let yv: Vec<f64> = (0..n).map(|i| gt[i] - g[i]).collect();
        x.copy_from_slice(&xt);
        g.copy_from_slice(&gt);
        fx = ft;
        if vdot(&sv, &yv) > 1e-12 * vdot(&yv, &yv).max(1e-300) {
            s_hist.push(sv);
            y_hist.push(yv);
            if s_hist.len() > o.memory {
                s_hist.remove(0);
                y_hist.remove(0);
            }
        }
        past.push(fx);
        if past.len() > o.past {
            let then = past[past.len() - 1 - o.past];
            if (then - fx) / fx.abs().max(1e-12) < o.delta {
                return Minimised { f: fx, iterations: it + 1, evaluations: evals, converged: true, out_of_time: false };
            }
        }
    }
    Minimised { f: fx, iterations: o.max_iterations, evaluations: evals, converged: false, out_of_time: false }
}

#[cfg(test)]
mod tests;
