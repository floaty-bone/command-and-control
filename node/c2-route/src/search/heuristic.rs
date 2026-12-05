//! The search's heuristic (step 4.1): a lower bound on what is left to pay from any state to B, so that A* stays
//! optimal on the mesh at `heuristic_inflation` 1. It has to be close too. Built first as the least any metre could
//! cost times the distance, it bounded 57% of a 50 km route in calm air and 46% in wind, and the search expanded
//! nearly every state of its twenty levels.
//!
//! - **A backward search from B over the same graph** (the survey's reach as the heuristic): every mesh point at
//!   every level, joins and level changes as the search has them, with lower bounds for costs that need neither the
//!   performance model nor the compile's walk, and the states closed at every time left out (points closed at every
//!   height, `Constraints::closed_always`, and levels under the terrain floor).
//! - **Joins closed at every time** (`always`, `Constraints::always_along`): read at the samples the search's check
//!   reads, a join through a keep-out from the ground up is left out, and a cruise level under the terrain floor
//!   anywhere along it. Without them the bound flew over ridges and across keep-outs' corners the search can't.
//! - **A join's bound** is its length times the least a still-air metre costs at its height (or any lower one) at
//!   the run's share of fuel or charge, times the most the tailwind it can meet at that height (along its own
//!   course, at any hour: `AirGrid::tail_near`) takes off a metre there (`ratio`). Pairing each height's wind with
//!   its own airspeeds matters: the strongest wind is high up, where the airspeed is high too. Following the floor,
//!   its climb is added and what its descent could give back is taken off, never below nothing. The share of it in
//!   a zone's soft band at every height adds `zone_soft_cost` for the least time it can take, at the most airspeed.
//! - **A level change's bound** is its climb's least cost over its cruise with `level_change_cost`, or for a descent
//!   `level_change_cost` less what it could give back, never below nothing. Climbs and descents are summed every
//!   `FINE_M` and taken at the same shares, so a climb and the descent back nearly cancel, as in the search.
//! - **The state.** A lighter jet costs less a metre, and a route burns as it goes. The backward search is run at
//!   the reserve's share (the lightest a route that keeps it can be) and, side by side, at each share from the
//!   lightest the route could plausibly end at up to the start's, each pricing every metre and climb at the shares
//!   between it and the start, so each bounds a route that never gets lighter than it. Whatever a route uses, `U`,
//!   its cost is at least `U` and at least the bound of the heaviest of those shares it stays above; the bound is the
//!   least of the larger of the two, found by bisection on `U`.
//!
//! Over thirteen orders dumped from the live stack (2026-11-09) the search expands 2–30 times fewer labels with the
//! same routes: the climbs on the tables' 250 m pieces had let floor-following over rough ground look nearly free.
//!
//! The 1% taken off a metre's cost covers what falls between the samples of height and temperature.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use super::{level_change, AirGrid, Settings};
use crate::compile::{Always, Block, Constraints};
use crate::geo::short_leg;
use crate::mesh::Mesh;
use crate::perf::tables::{self, Tables};
use crate::perf::{air, Model, State};

/// What is taken off the least cost of a metre for what falls between its samples.
pub const MARGIN: f64 = 0.99;
/// What is taken off a cruise level's least cost of a metre, worked out at its own height every 1 K: for what falls
/// between the temperatures and the shares sampled. Measured (2026-11-10, every vehicle, cost index 0–5, every
/// 250 m, headwind −30 to +10 m/s): at most 0.016% between 1 K samples (the quadcopter), 0.011% between shares (the
/// jet's tailwind ratio); `a_level_metre_is_bounded_between_its_samples` holds it.
pub const LEVEL_MARGIN: f64 = 0.999;
/// Shares of fuel or charge the bound is tabulated at, from empty to full.
const SHARES: usize = 11;
/// The steps of tailwind the wind's weight is tabulated at, m/s.
const TAIL_STEP: f64 = 2.0;
/// The finest piece of climb or descent the bound sums, m.
const FINE_M: f64 = 25.0;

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

/// Every join into each mesh point (in `Mesh::neighbours` order, point by point) as the search flies it, at every
/// height and time: what closes it (a keep-out from the ground up, the terrain floor at the levels under it) and the
/// least its soft bands cost, read where the search's check reads it, so the bound refuses no join the search would
/// fly. On every core: it reads every join.
pub fn always(mesh: &Mesh, c: &Constraints) -> Vec<Always> {
    crate::par::chunks(mesh.len(), |us| {
        let mut out = Vec::new();
        for u in us {
            let pu = mesh.nodes[u].at;
            for &v in mesh.neighbours(u as u32) {
                out.push(c.always_along(mesh.nodes[v as usize].at, pu));
            }
        }
        out
    })
}

impl Heuristic {
    pub fn build(mesh: &Mesh, c: &Constraints, m: &Model, t: &Tables, grid: &AirGrid, start: &State, s: &Settings) -> Heuristic {
        Heuristic::build_with(mesh, c, m, t, grid, start, s, &always(mesh, c))
    }

    /// `build`, with every join's `always` (the same for every search across a corridor) already worked out.
    #[allow(clippy::too_many_arguments)]
    pub fn build_with(
        mesh: &Mesh,
        c: &Constraints,
        m: &Model,
        t: &Tables,
        grid: &AirGrid,
        start: &State,
        s: &Settings,
        always: &[Always],
    ) -> Heuristic {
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
        // The shares the backward search may be run at: the reserve's, then every one from the lightest a route
        // could plausibly end at up to the start's (chosen below, once the reserve's has said how far B is). A run
        // at a share bounds routes that never get lighter than it, and no route gets heavier than its start: its
        // states lie between that share and the next one over the start's.
        let start_share = tables::share_of(m, start);
        let k_start = share_index(start_share).max(k0);
        let k_max = (k_start + 1).min(SHARES - 1);
        let shares: Vec<usize> = (k0..=k_start).collect();
        // Each cruise level's metre at its own height, at every share a run may be made at (the start's alone for a
        // vehicle that never runs down) and the heavier ones up to the next over the start's, through every
        // temperature the air can give it (the grid's coldest and warmest departure, and the standard day where
        // none is held, 5 K either side) every 1 K: what a join along the level costs at the least. The general
        // table above takes the least of every lower height and of three temperatures, and so needs its 1% for what
        // falls between them; this needs only `LEVEL_MARGIN`. Over the Atlantic order the 1% left the search
        // expanding 400,000 labels to prove its route; at 0.1%, a few thousand.
        let first_share = if m.endless { k_start } else { k0 };
        let (t_lo, t_hi) = (lo.min(0.0) - 5.0, hi.max(0.0) + 5.0);
        let temps: Vec<f64> = (0..=((t_hi - t_lo).ceil() as usize)).map(|i| (t_lo + i as f64).min(t_hi)).collect();
        let level_cost: Vec<f64> = crate::par::map(c.levels.len(), |i| {
            let alt = c.levels[i];
            let mut row = vec![0.0f64; SHARES];
            let mut heavier = f64::INFINITY;
            for k in (first_share..=k_max).rev() {
                let here = states(m, share_at(k), start)
                    .iter()
                    .flat_map(|st| {
                        temps.iter().filter_map(move |&d| tables::best_speed(m, st, &air::isa_dev(alt, d), 0.0, ci).map(|b| b.1))
                    })
                    .fold(f64::INFINITY, f64::min);
                heavier = heavier.min(here);
                // Never under the general table's (both bound it; the larger is the closer).
                let general = cost[axis.up(alt) * SHARES + k];
                row[k] = if heavier.is_finite() { (heavier * LEVEL_MARGIN).max(general) } else { general };
            }
            row
        })
        .concat();
        // The climbs and descents, piece by piece on the axis, for each run: the least a climb costs over its cruise
        // and the most a descent gives back, at the shares its states lie between. Taken from the same shares, a
        // climb and the descent back nearly cancel, as they do in the search (a descent never gives back more than
        // climbing the same piece costs there). Taken a descent at the heaviest share and a climb at the lightest,
        // up and down over rough ground looked nearly free, and the bound under it fell to 60% of the route's cost.
        //
        // They are summed on a finer axis than the tables' (every `FINE_M`, and each of the tables' heights): a join
        // following the floor rises or falls a few tens of metres, and on the tables' 250 m pieces a dip of 20 m
        // across a piece's edge was given back two whole pieces while the climb back cost none.
        let mut fine: Vec<f64> = Vec::new();
        for w in alts.windows(2) {
            let steps = ((w[1] - w[0]) / FINE_M).ceil().max(1.0) as usize;
            fine.extend((0..steps).map(|j| w[0] + (w[1] - w[0]) * j as f64 / steps as f64));
        }
        fine.push(*alts.last().unwrap_or(&0.0));
        let nf = fine.len();
        let fine_axis = Axis { alts: &fine };
        let mut give_fuel = vec![0.0; nf];
        let mut climbs: Vec<Vec<f64>> = vec![vec![0.0; nf]; shares.len()];
        let mut gives: Vec<Vec<f64>> = vec![vec![0.0; nf]; shares.len()];
        for i in 1..nf {
            let (a, b) = (fine[i - 1], fine[i]);
            // By share: the climb's cost, and what the descent gives back in cost and in fuel.
            let mut up = [f64::INFINITY; SHARES];
            let mut down = [0.0f64; SHARES];
            let mut down_fuel = 0.0f64;
            for k in 0..=k_max {
                for st in states(m, share_at(k), start) {
                    if let Some(x) = level_change(m, t, &st, a, b, s) {
                        up[k] = up[k].min(x.cost(ci));
                    }
                    if let Some(x) = level_change(m, t, &st, b, a, s) {
                        down[k] = down[k].max(-x.cost(ci));
                        down_fuel = down_fuel.max(-x.used);
                    }
                }
            }
            for (q, &k) in shares.iter().enumerate() {
                let up = up[k..=k_max].iter().copied().fold(f64::INFINITY, f64::min);
                let down = down[k..=k_max].iter().copied().fold(0.0, f64::max);
                climbs[q][i] = climbs[q][i - 1] + if up.is_finite() { up.max(0.0) } else { 0.0 };
                gives[q][i] = gives[q][i - 1] + down / MARGIN;
            }
            give_fuel[i] = give_fuel[i - 1] + down_fuel / MARGIN;
        }
        // The points closed at every time.
        let mut closers: HashMap<Block, usize> = HashMap::new();
        let open: Vec<bool> = crate::par::map(mesh.len(), |u| c.closed_always(mesh.nodes[u].at))
            .into_iter()
            .map(|b| match b {
                Some(b) => {
                    *closers.entry(b).or_default() += 1;
                    false
                }
                None => true,
            })
            .collect();
        // And those the mesh left out for it (`Mesh::left_out`), as they were counted when the mesh held them.
        for b in crate::par::map(mesh.left_out.len(), |k| c.closed_always(mesh.left_out[k])).into_iter().flatten() {
            *closers.entry(b).or_default() += 1;
        }
        // Every join flown into each point: its length and course bin, worked out once.
        let mut first: Vec<u32> = Vec::with_capacity(mesh.len() + 1);
        for u in 0..mesh.len() as u32 {
            first.push(mesh.first_join(u) as u32);
        }
        first.push(mesh.joins() as u32);
        let (back_len, back_bin): (Vec<f32>, Vec<u8>) = crate::par::chunks(mesh.len(), |us| {
            let mut out = Vec::new();
            for u in us {
                let pu = &mesh.nodes[u];
                for &v in mesh.neighbours(u as u32) {
                    let pv = &mesh.nodes[v as usize];
                    // As the search measures the join (`short_leg`, symmetric), so the bound stays under it.
                    let (len, course) = short_leg(pv.ll, pu.ll);
                    out.push((len as f32, AirGrid::bin(course) as u8));
                }
            }
            out
        })
        .into_iter()
        .unzip();
        for a in always {
            if let Some(b) = a.closed {
                *closers.entry(b).or_default() += 1;
            }
        }
        // A second of soft band costs this, kg or Wh, flown at the most airspeed (its tailwind added per join).
        let zone_per_s = c.params.costs.zone / 60.0 * MARGIN;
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
                if !open[v as usize] || always[first[u as usize] as usize + e].closed.is_some() {
                    continue;
                }
                let nd = d + back_len[first[u as usize] as usize + e] as f64;
                if nd < dist[v as usize] {
                    dist[v as usize] = nd;
                    heap.push(Open(nd, v));
                }
            }
        }
        let nc = c.levels.len();
        let nl = nc + c.floor_level as usize;
        // B out of reach of A on the ground: no bound to work out, and the search ends at once saying why.
        if !dist[mesh.a as usize].is_finite() {
            return Heuristic {
                dist,
                closed_by: closers.into_iter().max_by_key(|(b, k)| (*k, b.vol)).map(|(b, _)| b),
                fuel_per_m,
                least_ratio,
                nl,
                to_b: vec![vec![f32::INFINITY; mesh.len() * nl.max(1)]],
                shares: vec![k0],
                saving_fuel: give_fuel.last().copied().unwrap_or(0.0),
                full,
            };
        }
        // The backward search over points and levels.
        let floors: Vec<Option<f64>> = crate::par::map(mesh.len(), |u| c.floor(mesh.nodes[u].at));
        let cells: Vec<u32> = crate::par::map(mesh.len(), |u| grid.cell_of(mesh.nodes[u].at));
        let caps: Vec<f64> = crate::par::map(mesh.len(), |u| c.fine_cap(mesh.nodes[u].at));
        let level_alt = |u: usize, k: usize| -> Option<f64> {
            if !open[u] {
                return None;
            }
            let floor = floors[u];
            if k < nc {
                if !c.has_level(k, caps[u]) {
                    return None;
                }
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
        let join_tail: Vec<u8> = crate::par::chunks(mesh.len(), |us| {
            let mut out = Vec::new();
            let mut tails = Vec::new();
            for u in us {
                for (i, &v) in mesh.neighbours(u as u32).iter().enumerate() {
                    let (e, v) = (first[u] as usize + i, v as usize);
                    if back_len[e] as f64 <= half_cell {
                        let bin = back_bin[e] as usize;
                        out.extend((0..nz).map(|z| (grid.tail_near(cells[v], cells[u], z, bin) * 4.0).ceil().clamp(0.0, 255.0) as u8));
                    } else {
                        let (pv, pu) = (&mesh.nodes[v], &mesh.nodes[u]);
                        grid.max_tail(pv.at, pu.at, short_leg(pv.ll, pu.ll).1, &mut tails);
                        out.extend((0..nz).map(|z| (tails[z.min(tails.len() - 1)] * 4.0).ceil().clamp(0.0, 255.0) as u8));
                    }
                }
            }
            out
        });
        let backward = |k_share: usize, climb: &[f64], give: &[f64]| -> Vec<f32> {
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
                let al = &always[e];
                // Closed at every height, or a cruise level under the floor somewhere along it.
                if al.closed.is_some() || (k < nc && alt_u < al.floor - 1e-3) {
                    continue;
                }
                let len = back_len[e] as f64;
                let (lo_alt, hi_alt) = (alt_u.min(alt_v), alt_u.max(alt_v));
                let (z0, z1) = (z_of(lo_alt), (z_of(hi_alt) + 1).min(nz - 1));
                let row = &join_tail[e * nz..(e + 1) * nz];
                let w = row[z0..=z1].iter().copied().max().unwrap_or(0) as f32 / 4.0;
                let r = (z0..=z1).map(|z| ratio_at(z, w)).fold(1.0, f64::min);
                let per_m = if k < nc { level_cost[k * SHARES + k_share] } else { cost[axis.up(hi_alt) * SHARES + k_share] };
                let mut cost = len * per_m * r;
                if al.zone_share > 0.0 {
                    cost += zone_per_s * al.zone_share * len / (s.airspeed_max + w as f64).max(1.0);
                }
                if alt_u > alt_v + 1.0 {
                    cost += fine_axis.at_least(climb, alt_v, alt_u);
                } else if alt_v > alt_u + 1.0 {
                    cost -= fine_axis.at_most(give, alt_u, alt_v);
                }
                relax(v * nl + k, cost, &mut heap);
            }
            // Level changes made at u into level k: from the levels the search changes into it from (the next the
            // point has under and over it, as `Search::next_level`).
            let mut from_levels: [Option<usize>; 3] = [None; 3];
            if k < nc {
                let under = (0..k).rev().find(|&j| level_alt(u, j).is_some());
                from_levels[0] = under;
                from_levels[1] = (k + 1..nc).find(|&j| level_alt(u, j).is_some());
                // From the floor, when k is the first level over it.
                if c.floor_level && floors[u].is_some() && under.is_none() {
                    from_levels[2] = Some(nc);
                }
            } else if let Some(j) = (0..nc).find(|&j| level_alt(u, j).is_some()) {
                // Into the floor, from the lowest level a point has.
                from_levels[0] = Some(j);
            }
            for j in from_levels.into_iter().flatten() {
                let Some(alt_j) = level_alt(u, j) else { continue };
                // As the search charges it (`levels_crossed`).
                let charge = s.level_change_cost * super::levels_crossed(alt_j, alt_u, c.params.band_step);
                let cost = if alt_u > alt_j {
                    fine_axis.at_least(climb, alt_j, alt_u) + charge
                } else {
                    charge - fine_axis.at_most(give, alt_u, alt_j)
                };
                relax(u * nl + j, cost, &mut heap);
            }
        }
        to_b
        };
        // The reserve's first: a bound for every label, and the least B costs from A. A label is priced at the
        // heaviest share it can't get lighter than before B, so the shares that tighten it lie between the start's
        // and what is left at B; a route seldom uses more than half again its bound. Those are run side by side.
        // A vehicle that never runs down (`Model::endless`, fuel limits off) flies every metre at its start's weight:
        // the run at the start's share bounds every label, and is much closer than the reserve's (an empty jet's
        // metre, priced under a route flown full all the way: 21% under the Atlantic order's route, whose search
        // then filled in every level for 500 s). One backward search, not eleven.
        if m.endless {
            let only = backward(k_start, &climbs[k_start - k0], &gives[k_start - k0]);
            return Heuristic {
                dist,
                closed_by: closers.into_iter().max_by_key(|(b, k)| (*k, b.vol)).map(|(b, _)| b),
                fuel_per_m,
                least_ratio,
                nl,
                to_b: vec![only],
                shares: vec![k_start],
                saving_fuel: give_fuel.last().copied().unwrap_or(0.0),
                full,
            };
        }
        let reserve = backward(k0, &climbs[0], &gives[0]);
        let a = mesh.a as usize;
        let h_a = (0..nl).map(|k| reserve[a * nl + k] as f64).fold(f64::INFINITY, f64::min);
        // What the route may use: half again its bound, which with a cost index counts its minutes too, so no more
        // than twice the least fuel the distance takes.
        let fuel_a = fuel_per_m * least_ratio * dist[a];
        let uses = (1.5 * h_a).min(2.0 * fuel_a);
        let k_lo = if uses.is_finite() && full > 0.0 {
            share_index(start_share - uses / full).saturating_sub(1).max(k0 + 1)
        } else {
            k_start + 1
        };
        let heavier: Vec<usize> = (k_lo..=k_start).collect();
        let backward = &backward;
        let (climbs, gives) = (&climbs, &gives);
        let more: Vec<Vec<f32>> = std::thread::scope(|sc| {
            let runs: Vec<_> = heavier.iter().map(|&k| sc.spawn(move || backward(k, &climbs[k - k0], &gives[k - k0]))).collect();
            runs.into_iter().map(|h| h.join().expect("a backward search")).collect()
        });
        let shares: Vec<usize> = std::iter::once(k0).chain(heavier.iter().copied()).collect();
        let to_b: Vec<Vec<f32>> = std::iter::once(reserve).chain(more).collect();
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
