//! The search's heuristic (step 4.1): a lower bound on what is left to pay from any state to B, so that A* stays
//! optimal on the mesh at `heuristic_inflation` 1. It has to be close too. Built first as the least any metre could
//! cost times the distance, it bounded 57% of a 50 km route in calm air and 46% in wind, and the search expanded
//! nearly every state of its twenty levels.
//!
//! - **A backward search from B over the same graph** (the survey's reach as the heuristic): every mesh point at
//!   every level, joins and level changes as the search has them, with lower bounds for costs that need neither the
//!   performance model nor the compile's walk, and the states closed at every time left out (points closed at every
//!   height, `Constraints::closed_always`, and levels under the terrain floor).
//! - **A join's bound** is its length times the least a still-air metre costs at its height (or any lower one) at
//!   the reserve's share of fuel or charge, times the most the tailwind it can meet at that height (along its own
//!   course, at any hour: `AirGrid::tail_near`) takes off a metre there (`ratio`). Pairing each height's wind with
//!   its own airspeeds matters: the strongest wind is high up, where the airspeed is high too. Following the floor,
//!   its climb is added and what its descent could give back is taken off, never below nothing.
//! - **A level change's bound** is its climb's least cost over its cruise with `level_change_cost`, or for a descent
//!   `level_change_cost` less what it could give back, never below nothing.
//! - **The state.** A lighter jet costs less a metre, and a route burns as it goes. The backward search is run at
//!   two shares of fuel or charge: the reserve's (the lightest a route that keeps it can be) and the start's, each
//!   pricing every metre and climb at that share, so each bounds a route that never gets lighter than it.
//!   Whatever a route uses, `U`, its cost is at least `U` and at least the bound of the heaviest of those shares it
//!   stays above; the bound is the least of the larger of the two, found by bisection on `U`.
//!
//! The 1% taken off a metre's cost covers what falls between the samples of height and temperature.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use super::{level_change, AirGrid, Settings};
use crate::compile::{Block, Constraints};
use crate::geo::{bearing_deg, distance_m};
use crate::mesh::Mesh;
use crate::perf::tables::{self, Tables};
use crate::perf::{air, Model, State};

/// What is taken off the least cost of a metre for what falls between its samples.
pub const MARGIN: f64 = 0.99;
/// Shares of fuel or charge the bound is tabulated at, from empty to full.
const SHARES: usize = 11;
/// The steps of tailwind the wind's weight is tabulated at, m/s.
const TAIL_STEP: f64 = 2.0;

#[derive(Debug, Clone)]
pub struct Heuristic {
    /// Each mesh point's distance to B along the mesh, metres; infinite where B can't be reached.
    pub dist: Vec<f64>,
    /// What closes most of the points left out, for saying why B can't be reached.
    pub closed_by: Option<Block>,
    /// The least fuel (kg) or energy (Wh) a level metre takes anywhere in still air: for the reach.
    pub fuel_per_m: f64,
    /// What the most tailwind held can take off a metre at best, in cost or in fuel.
    pub least_ratio: f64,
    /// Levels a point has: the cruise levels, then the floor's.
    nl: usize,
    /// For each of `shares`, `[point × level]`: the least cost to B of a route that never gets lighter than that
    /// share; infinite where it can't get there.
    to_b: Vec<Vec<f32>>,
    /// The shares (indices of `SHARES` steps) the backward search was run at, lightest first: the reserve's first.
    shares: Vec<usize>,
    /// The most a descent from anywhere could give back in fuel: for the reserve.
    saving_fuel: f64,
    full: f64,
}

#[derive(PartialEq)]
struct Open(f64, u32);

impl Eq for Open {}

impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}

impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

fn share_at(k: usize) -> f64 {
    k as f64 / (SHARES - 1) as f64
}

fn share_index(share: f64) -> usize {
    ((share.clamp(0.0, 1.0) * (SHARES - 1) as f64 + 1e-9).floor() as usize).min(SHARES - 1)
}

/// The states at a share: with the stores the start carries, and without.
fn states(m: &Model, share: f64, start: &State) -> [State; 2] {
    [m.at_share(share, 0), m.at_share(share, start.stores)]
}

/// Cumulative sums on the tables' altitude axis, and bounds between any two heights from them.
struct Axis<'a> {
    alts: &'a [f64],
}

impl Axis<'_> {
    /// The first point at or over `x`.
    fn up(&self, x: f64) -> usize {
        self.alts.partition_point(|&a| a < x - 1e-6).min(self.alts.len() - 1)
    }

    /// The last point at or under `x`.
    fn down(&self, x: f64) -> usize {
        self.alts.partition_point(|&a| a <= x + 1e-6).saturating_sub(1)
    }

    /// At least what `sum` adds from `lo` to `hi`: the whole pieces between them.
    fn at_least(&self, sum: &[f64], lo: f64, hi: f64) -> f64 {
        let (i, j) = (self.up(lo), self.down(hi));
        if j > i { sum[j] - sum[i] } else { 0.0 }
    }

    /// At most what `sum` adds from `lo` to `hi`: every piece they touch.
    fn at_most(&self, sum: &[f64], lo: f64, hi: f64) -> f64 {
        let (i, j) = (self.down(lo), self.up(hi));
        if j > i { sum[j] - sum[i] } else { 0.0 }
    }
}

impl Heuristic {
    pub fn build(mesh: &Mesh, c: &Constraints, m: &Model, t: &Tables, grid: &AirGrid, start: &State, s: &Settings) -> Heuristic {
        let ci = s.cost_index;
        let (lo, hi) = grid.deviation_k;
        let devs = [lo - 5.0, (lo + hi) / 2.0, hi + 5.0];
        // The heights it may cruise at: to its highest level, or the ceiling where it may follow the floor.
        let top = if c.floor_level { c.params.ceiling } else { c.levels.last().copied().unwrap_or(c.params.ceiling) };
        let mut alts: Vec<f64> = t.alts.iter().copied().filter(|&a| a < top - 1e-6).collect();
        alts.push(top);
        let axis = Axis { alts: &alts };
        let least = |st: &State, alt: f64, tail: f64, ci: f64| {
            devs.iter()
                .filter_map(|&d| tables::best_speed(m, st, &air::isa_dev(alt, d), -tail, ci).map(|b| b.1))
                .fold(f64::INFINITY, f64::min)
        };
        let full = m.left(&m.full(0));
        let k0 = share_index(if full > 0.0 { s.reserve / full } else { 0.0 });
        // A metre's least cost by height and share: then the least of any lower height, and of that share or any
        // heavier one (a route that never gets lighter than a share is at one of them; a pack's cost need not rise
        // with its charge).
        let n = alts.len();
        let mut cost = vec![f64::INFINITY; n * SHARES];
        for (i, &alt) in alts.iter().enumerate() {
            for k in (0..SHARES).rev() {
                let here = states(m, share_at(k), start).iter().map(|st| least(st, alt, 0.0, ci)).fold(f64::INFINITY, f64::min);
                let below = if i > 0 { cost[(i - 1) * SHARES + k] } else { f64::INFINITY };
                let heavier = if k + 1 < SHARES { cost[i * SHARES + k + 1] } else { f64::INFINITY };
                cost[i * SHARES + k] = here.min(below).min(heavier);
            }
        }
        for x in &mut cost {
            *x = if x.is_finite() { *x * MARGIN } else { 0.0 };
        }
        // The least fuel a still-air level metre takes anywhere.
        let mut fuel_per_m = f64::INFINITY;
        // A jet is cheapest empty; a pack's cost need not fall with its charge.
        let fuel_shares = if m.battery().is_none() { 0..1 } else { 0..SHARES };
        for &alt in &alts {
            for k in fuel_shares.clone() {
                for st in states(m, share_at(k), start) {
                    fuel_per_m = fuel_per_m.min(least(&st, alt, 0.0, 0.0));
                }
            }
        }
        let fuel_per_m = if fuel_per_m.is_finite() { fuel_per_m * MARGIN } else { 0.0 };
        // What a tailwind can take off a metre at best, in cost and in fuel, at each of the grid's heights it may
        // fly at, every 2 m/s to the most held: `ratio[z][w]`.
        let tail = grid.max_wind_mps.min(m.limits.wind_mps);
        let step = {
            let h = grid.heights();
            if h.len() > 1 { h[1] - h[0] } else { f64::INFINITY }
        };
        let heights: Vec<f64> = grid.heights().into_iter().take_while(|&h| h <= top + step).collect();
        let nz = heights.len().max(1);
        let nw = (tail / TAIL_STEP).ceil() as usize + 1;
        // At the lightest and the heaviest it will be: what a tailwind takes off changes slowly with mass.
        let probes = [m.at_share(share_at(k0), 0), *start];
        let mut ratio = vec![1.0f64; nz * nw];
        for (z, &h) in heights.iter().enumerate() {
            let alt = h.min(top);
            for st in &probes {
                let (still, still_fuel) = (least(st, alt, 0.0, ci), least(st, alt, 0.0, 0.0));
                for w in 1..nw {
                    let r = &mut ratio[z * nw + w];
                    let (a, b) = (least(st, alt, w as f64 * TAIL_STEP, ci), least(st, alt, w as f64 * TAIL_STEP, 0.0));
                    if still.is_finite() && a.is_finite() {
                        *r = r.min(a / still);
                    }
                    if still_fuel.is_finite() && b.is_finite() {
                        *r = r.min(b / still_fuel);
                    }
                }
            }
        }
        let least_ratio = ratio.iter().copied().fold(1.0, f64::min);
        // The climbs and descents, piece by piece on the axis: the least a climb costs over its cruise at the
        // reserve's share (lighter climbs cheaper), and the most a descent gives back at any share.
        // The shares the backward search is run at: the reserve's and the start's. (A third half way bought 1% of
        // the bound for half again the time.)
        let k_start = share_index(tables::share_of(m, start)).max(k0);
        let mut shares = vec![k0, k_start];
        shares.dedup();
        let (mut give, mut give_fuel) = (vec![0.0; n], vec![0.0; n]);
        let mut climbs: Vec<Vec<f64>> = vec![vec![0.0; n]; shares.len()];
        for i in 1..n {
            let (a, b) = (alts[i - 1], alts[i]);
            for (q, &k) in shares.iter().enumerate() {
                let mut up = f64::INFINITY;
                for st in (k..SHARES).flat_map(|kk| states(m, share_at(kk), start)) {
                    if let Some(x) = level_change(m, t, &st, a, b, s) {
                        up = up.min(x.cost(ci));
                    }
                }
                climbs[q][i] = climbs[q][i - 1] + if up.is_finite() { up.max(0.0) } else { 0.0 };
            }
            let (mut down, mut down_fuel) = (0.0f64, 0.0f64);
            for k in 0..SHARES {
                for st in states(m, share_at(k), start) {
                    if let Some(x) = level_change(m, t, &st, b, a, s) {
                        down = down.max(-x.cost(ci));
                        down_fuel = down_fuel.max(-x.used);
                    }
                }
            }
            give[i] = give[i - 1] + down / MARGIN;
            give_fuel[i] = give_fuel[i - 1] + down_fuel / MARGIN;
        }
        // The points closed at every time.
        let mut closers: HashMap<Block, usize> = HashMap::new();
        let open: Vec<bool> = mesh
            .nodes
            .iter()
            .map(|p| match c.closed_always(p.at) {
                Some(b) => {
                    *closers.entry(b).or_default() += 1;
                    false
                }
                None => true,
            })
            .collect();
        // Every join flown into each point: its length and course bin, worked out once.
        let mut back_len: Vec<f32> = Vec::new();
        let mut back_bin: Vec<u8> = Vec::new();
        let mut first: Vec<u32> = Vec::with_capacity(mesh.len() + 1);
        for u in 0..mesh.len() as u32 {
            first.push(back_len.len() as u32);
            let pu = &mesh.nodes[u as usize];
            for &v in mesh.neighbours(u) {
                let pv = &mesh.nodes[v as usize];
                back_len.push(distance_m(pv.ll, pu.ll) as f32);
                back_bin.push(AirGrid::bin(bearing_deg(pv.ll, pu.ll)) as u8);
            }
        }
        first.push(back_len.len() as u32);
        // The distance on the ground, from B: for the heavier label's share and the reserve.
        let mut dist = vec![f64::INFINITY; mesh.len()];
        let mut heap = BinaryHeap::new();
        dist[mesh.b as usize] = 0.0;
        heap.push(Open(0.0, mesh.b));
        while let Some(Open(d, u)) = heap.pop() {
            if d > dist[u as usize] {
                continue;
            }
            for (e, &v) in mesh.neighbours(u).iter().enumerate() {
                if !open[v as usize] {
                    continue;
                }
                let nd = d + back_len[first[u as usize] as usize + e] as f64;
                if nd < dist[v as usize] {
                    dist[v as usize] = nd;
                    heap.push(Open(nd, v));
                }
            }
        }
        // The backward search over points and levels.
        let nc = c.levels.len();
        let nl = nc + c.floor_level as usize;
        let floors: Vec<Option<f64>> = mesh.nodes.iter().map(|p| c.floor(p.at)).collect();
        let cells: Vec<u32> = mesh.nodes.iter().map(|p| grid.cell_of(p.at)).collect();
        let level_alt = |u: usize, k: usize| -> Option<f64> {
            if !open[u] {
                return None;
            }
            let floor = floors[u];
            if k < nc {
                let a = c.levels[k];
                return floor.is_none_or(|f| a >= f - 1e-6).then_some(a);
            }
            floor.filter(|&f| f <= c.params.ceiling + 1e-6)
        };
        let z_of = |alt: f64| ((alt / step).floor().max(0.0) as usize).min(nz - 1);
        let ratio_at = |z: usize, w: f32| -> f64 {
            if w <= 0.0 {
                return 1.0;
            }
            ratio[z * nw + ((w as f64 / TAIL_STEP).ceil() as usize).min(nw - 1)]
        };
        // Each join's tailwind bound at each of the grid's heights, worked out once for every level and share: in
        // quarter metres a second, rounded up.
        let half_cell = grid.cell_m() / 2.0;
        let mut join_tail = vec![0u8; back_len.len() * nz];
        let mut tails = Vec::new();
        for u in 0..mesh.len() {
            for (i, &v) in mesh.neighbours(u as u32).iter().enumerate() {
                let (e, v) = (first[u] as usize + i, v as usize);
                let row = &mut join_tail[e * nz..(e + 1) * nz];
                if back_len[e] as f64 <= half_cell {
                    let bin = back_bin[e] as usize;
                    for (z, x) in row.iter_mut().enumerate() {
                        *x = (grid.tail_near(cells[v], cells[u], z, bin) * 4.0).ceil().clamp(0.0, 255.0) as u8;
                    }
                } else {
                    let (pv, pu) = (&mesh.nodes[v], &mesh.nodes[u]);
                    grid.max_tail(pv.at, pu.at, bearing_deg(pv.ll, pu.ll), &mut tails);
                    for (z, x) in row.iter_mut().enumerate() {
                        *x = (tails[z.min(tails.len() - 1)] * 4.0).ceil().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        let backward = |k_share: usize, climb: &[f64]| -> Vec<f32> {
        let mut to_b = vec![f32::INFINITY; mesh.len() * nl.max(1)];
        let mut heap = BinaryHeap::new();
        for k in 0..nl {
            if level_alt(mesh.b as usize, k).is_some() {
                let st = mesh.b as usize * nl + k;
                to_b[st] = 0.0;
                heap.push(Open(0.0, st as u32));
            }
        }
        while let Some(Open(d, st)) = heap.pop() {
            if d > to_b[st as usize] as f64 + 1e-9 {
                continue;
            }
            let (u, k) = (st as usize / nl, st as usize % nl);
            let Some(alt_u) = level_alt(u, k) else { continue };
            let mut relax = |from: usize, cost: f64, heap: &mut BinaryHeap<Open>| {
                // Kept as f32, rounded down so it stays a bound, and compared as kept: a value rounded up would
                // look improvable for ever.
                let nd = (d + cost.max(0.0)) as f32;
                let nd = if nd as f64 > d + cost.max(0.0) { f32::from_bits(nd.to_bits().saturating_sub(1)) } else { nd };
                if nd < to_b[from] {
                    to_b[from] = nd;
                    heap.push(Open(nd as f64, from as u32));
                }
            };
            // Joins flown into u at level k.
            for (e, &v) in mesh.neighbours(u as u32).iter().enumerate() {
                let v = v as usize;
                let Some(alt_v) = level_alt(v, k) else { continue };
                let e = first[u] as usize + e;
                let len = back_len[e] as f64;
                let (lo_alt, hi_alt) = (alt_u.min(alt_v), alt_u.max(alt_v));
                let (z0, z1) = (z_of(lo_alt), (z_of(hi_alt) + 1).min(nz - 1));
                let row = &join_tail[e * nz..(e + 1) * nz];
                let w = row[z0..=z1].iter().copied().max().unwrap_or(0) as f32 / 4.0;
                let r = (z0..=z1).map(|z| ratio_at(z, w)).fold(1.0, f64::min);
                let mut cost = len * cost[axis.up(hi_alt) * SHARES + k_share] * r;
                if alt_u > alt_v + 1.0 {
                    cost += axis.at_least(climb, alt_v, alt_u);
                } else if alt_v > alt_u + 1.0 {
                    cost -= axis.at_most(&give, alt_u, alt_v);
                }
                relax(v * nl + k, cost, &mut heap);
            }
            // Level changes made at u into level k: from the levels the search changes into it from.
            let mut from_levels: [Option<usize>; 3] = [None; 3];
            if k < nc {
                if k > 0 {
                    from_levels[0] = Some(k - 1);
                }
                if k + 1 < nc {
                    from_levels[1] = Some(k + 1);
                }
                // From the floor, when k is the first level over it.
                if c.floor_level
                    && let Some(f) = floors[u]
                    && c.levels[k] >= f
                    && (k == 0 || c.levels[k - 1] < f)
                {
                    from_levels[2] = Some(nc);
                }
            } else if let Some(j) = (0..nc).find(|&j| c.levels[j] >= alt_u) {
                // Into the floor, from the lowest level a point has.
                from_levels[0] = Some(j);
            }
            for j in from_levels.into_iter().flatten() {
                let Some(alt_j) = level_alt(u, j) else { continue };
                let cost = if alt_u > alt_j {
                    axis.at_least(climb, alt_j, alt_u) + s.level_change_cost
                } else {
                    s.level_change_cost - axis.at_most(&give, alt_u, alt_j)
                };
                relax(u * nl + j, cost, &mut heap);
            }
        }
        to_b
        };
        let to_b: Vec<Vec<f32>> = shares.iter().zip(&climbs).map(|(&k, cl)| backward(k, cl)).collect();
        Heuristic {
            dist,
            closed_by: closers.into_iter().max_by_key(|(b, k)| (*k, b.vol)).map(|(b, _)| b),
            fuel_per_m,
            least_ratio,
            nl,
            to_b,
            shares,
            saving_fuel: give_fuel.last().copied().unwrap_or(0.0),
            full,
        }
    }

    /// No heuristic: the search becomes Dijkstra's, and no label is dropped for its reserve. For checking that the
    /// heuristic changes nothing but the work.
    pub fn none(nodes: usize, levels: usize) -> Heuristic {
        Heuristic {
            dist: vec![0.0; nodes],
            closed_by: None,
            fuel_per_m: 0.0,
            least_ratio: 1.0,
            nl: levels.max(1),
            to_b: vec![vec![0.0; nodes * levels.max(1)]],
            shares: vec![0],
            saving_fuel: 0.0,
            full: 1.0,
        }
    }

    /// The least cost left from a mesh point at a level, in a state, to B; infinite where B can't be reached.
    pub fn cost(&self, m: &Model, node: u32, level: u16, state: &State) -> f64 {
        let at = node as usize * self.nl + level as usize;
        let base = self.to_b[0][at] as f64;
        if !base.is_finite() {
            return f64::INFINITY;
        }
        if base == 0.0 || self.shares.len() < 2 {
            return base;
        }
        // The bound of the heaviest share the route can't get lighter than.
        let bound = |share: f64| -> f64 {
            let k = share_index(share);
            let q = self.shares.iter().rposition(|&s| s <= k).unwrap_or(0);
            self.to_b[q][at] as f64
        };
        let share = tables::share_of(m, state);
        // Whatever it uses, U, it pays at least U and at least the bound at the share it is left with.
        let (mut lo, mut hi) = (base, bound(share));
        if hi <= lo {
            return lo;
        }
        for _ in 0..8 {
            let u = 0.5 * (lo + hi);
            if u < bound(share - u / self.full.max(1e-9)) {
                lo = u;
            } else {
                hi = u;
            }
        }
        lo
    }

    /// The least fuel (kg) or energy (Wh) left to B: for the reserve.
    pub fn fuel(&self, node: u32) -> f64 {
        let d = self.dist[node as usize];
        if !d.is_finite() {
            return f64::INFINITY;
        }
        (self.fuel_per_m * self.least_ratio * d - self.saving_fuel).max(0.0)
    }
}
