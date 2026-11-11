//! The corridor mesh (ROUTE_PLANNING_PLAN step 3.1, survey architecture A): the points a route may turn at,
//! round the direct line from A to B, in the frame of that line (`geo::Frame`).
//!
//! - **The corridor** is every point within half its width of the line A–B (a stadium), so the ends have room to
//!   turn too.
//! - **The lattice** is square, aligned on A, at `fine_spacing`. Far from anything the mesh keeps only every
//!   2ⁿ-th point, `fine_spacing` × 2ⁿ the largest that is no more than `lateral_spacing`.
//! - **Refinement.** Within `fine_radius` of A, B and every outline (a zone's edge, a hazard's area, a threat's
//!   ring) the mesh is at `fine_spacing`. Beyond it the spacing is at most half the distance to that radius,
//!   rounded down to the lattice, so it doubles step by step and never jumps. Built as a quadtree over the
//!   coarse cells: a cell splits while the spacing its nearest point needs is finer than itself.
//! - **Neighbours.** Each point is joined to the points at its own spacing and at half it, in sixteen directions
//!   (the eight round it and the eight a knight's move away, headings every 18–27°), and the joins are made both
//!   ways, so where the spacing changes a coarse point and its finer neighbours meet. B, off the lattice, is joined
//!   to the fine points round it.
//!
//! The altitude bands are the compiled constraints' (`compile`): the mesh is the horizontal half of the graph.

use std::collections::HashMap;

use crate::geo::{Frame, LatLon, Sd};
use crate::settings::{Effective, Value};
use crate::shape::{segment_dist, Bbox, Shape};

/// What the mesh is built to.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    /// Metres between points far from anything (`lateral_spacing`).
    pub lateral: f64,
    /// Metres between points near A, B and outlines (`fine_spacing`).
    pub fine: f64,
    /// How far round them the fine spacing reaches, metres (`fine_radius`).
    pub fine_radius: f64,
    /// Metres between points in the open (`Mesh::build_open`): far from every outline, over flat ground, where no
    /// volume reaches; `OPEN_SPACING_M`, and no finer than `lateral`.
    pub open: f64,
    /// The corridor's full width, metres.
    pub width: f64,
    /// Past this many points the mesh is refused: settings that ask for it are named in the error.
    pub max_nodes: usize,
}

/// The most points a mesh may have: about 40 MB with its joins.
pub const MAX_NODES: usize = 1_500_000;

/// The spacing in the open (`Spec::open`), metres: a long route's corridor is mostly sea or plain far from anything,
/// where 2 km between points only multiplied the work (the 5,700 km Atlantic order: 767,000 points at 2 km).
pub const OPEN_SPACING_M: f64 = 16_000.0;

/// Where the mesh may be coarser than `lateral_spacing` (`Mesh::build_open`): whether nothing in a box (in the frame,
/// metres) would be missed by points `open_spacing` apart.
pub trait Open: Sync {
    fn open(&self, b: Bbox) -> bool;
}

/// The narrowest corridor `auto` starts with, metres.
pub const AUTO_MIN_WIDTH: f64 = 20_000.0;
/// The widest corridor, metres.
pub const MAX_WIDTH: f64 = 500_000.0;

fn num(e: &Effective, key: &str) -> Option<f64> {
    match e.get(key) {
        Some(Value::Num(n)) => Some(*n),
        _ => None,
    }
}

/// `lateral_spacing` on a short route, when auto, metres.
pub const LATERAL_M: f64 = 2000.0;
/// `fine_spacing` on a short route, when auto, metres.
pub const FINE_M: f64 = 500.0;
/// When auto, `lateral_spacing` is about the distance over this: a route that long is planned on about as many
/// points as a short one.
pub const LATERAL_PER_LENGTH: f64 = 100.0;
/// When auto, `fine_spacing` is no coarser than `lateral_spacing` over this.
pub const FINE_PER_LATERAL: f64 = 8.0;

/// `lateral_spacing` when auto, for a route `length_m` long: `LATERAL_M` × 2ⁿ, the largest no more than a hundredth
/// of the distance (`LATERAL_PER_LENGTH`), at most `OPEN_SPACING_M`. 2 km to 400 km, 4 km to 800 km, 8 km to 1,600
/// km, then 16 km. Over 900 km of wind the 8 km mesh planned the same route as 2 km in a sixth of the search and
/// cheaper (40.82 kg against 40.89): a finer mesh pays turns to follow a line the coarse one flies in long joins.
pub fn auto_lateral(length_m: f64) -> f64 {
    let mut m = LATERAL_M;
    while m * 2.0 <= (length_m / LATERAL_PER_LENGTH).min(OPEN_SPACING_M) + 1e-6 {
        m *= 2.0;
    }
    m
}

impl Spec {
    /// The mesh a plan's settings ask for, at a corridor width (metres) the caller picks (the plan's
    /// `corridor_width`, or one of `auto_widths`), for a route `length_m` long (for the spacings when auto).
    pub fn from_settings(e: &Effective, width_m: f64, length_m: f64) -> Spec {
        let lateral = num(e, "lateral_spacing").unwrap_or_else(|| auto_lateral(length_m));
        Spec {
            lateral,
            fine: num(e, "fine_spacing").unwrap_or((lateral / FINE_PER_LATERAL).max(FINE_M)),
            fine_radius: num(e, "fine_radius").unwrap_or(4_000.0),
            open: OPEN_SPACING_M,
            width: width_m,
            max_nodes: MAX_NODES,
        }
    }
}

/// The plan's corridor width, metres, when it sets one.
pub fn corridor_width(e: &Effective) -> Option<f64> {
    num(e, "corridor_width").map(|km| km * 1000.0)
}

/// The widths `corridor_width = auto` tries in turn, metres: a quarter of the distance (at least 20 km), doubling
/// to 500 km. The search (step 4.1) moves on to the next while no route is found and the reach isn't spent.
pub fn auto_widths(length_m: f64) -> Vec<f64> {
    let mut w = (length_m / 4.0).clamp(AUTO_MIN_WIDTH, MAX_WIDTH);
    let mut out = vec![w];
    while w < MAX_WIDTH {
        w = (w * 2.0).min(MAX_WIDTH);
        out.push(w);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub at: Sd,
    pub ll: LatLon,
    /// The spacing of the cells it is a corner of (the finest), metres.
    pub spacing: f64,
}

#[derive(Debug, Clone)]
pub struct Mesh {
    pub frame: Frame,
    pub spec: Spec,
    /// The spacing far from anything, metres: `fine` × 2ⁿ.
    pub coarse: f64,
    pub nodes: Vec<Node>,
    /// Lattice coordinates, in fine steps, to the node there.
    index: HashMap<(i64, i64), u32>,
    adj_start: Vec<u32>,
    adj: Vec<u32>,
    pub a: u32,
    pub b: u32,
}

const DIRS: [(i64, i64); 16] = [
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
    (1, 2),
    (2, 1),
    (-1, 2),
    (-2, 1),
    (1, -2),
    (2, -1),
    (-1, -2),
    (-2, -1),
];

struct Builder<'a> {
    fine: f64,
    radius: f64,
    /// The largest cell, in fine steps: `open_spacing`'s where an `Open` is given, else `lateral_spacing`'s.
    top: i64,
    /// The largest cell outside the open, in fine steps.
    lateral_top: i64,
    open: Option<&'a dyn Open>,
    length: f64,
    half_width: f64,
    max_nodes: usize,
    features: &'a [Shape],
    found: HashMap<(i64, i64), i64>,
}

impl Builder<'_> {
    /// The spacing, in fine steps, a point `d` metres from the nearest outline needs.
    fn needs(&self, d: f64) -> i64 {
        if d <= self.radius {
            return 1;
        }
        let steps = ((d - self.radius) / 2.0 / self.fine).floor().max(1.0) as i64;
        let mut p = 1;
        while p * 2 <= steps && p * 2 <= self.top {
            p *= 2;
        }
        p
    }

    fn inside(&self, p: Sd) -> bool {
        segment_dist(p, Sd::new(0.0, 0.0), Sd::new(self.length, 0.0)) <= self.half_width + 1e-6
    }

    fn at(&self, i: i64, j: i64) -> Sd {
        Sd::new(i as f64 * self.fine, j as f64 * self.fine)
    }

    fn cell(&mut self, i0: i64, j0: i64, size: i64, near: &[usize]) -> Result<(), String> {
        let half = size as f64 * self.fine / 2.0;
        let centre = Sd::new(i0 as f64 * self.fine + half, j0 as f64 * self.fine + half);
        let half_diag = half * std::f64::consts::SQRT_2;
        if !self.inside(centre)
            && segment_dist(centre, Sd::new(0.0, 0.0), Sd::new(self.length, 0.0)) - half_diag > self.half_width
        {
            return Ok(());
        }
        if size > 1 {
            let nearest = near
                .iter()
                .map(|&k| self.features[k].edge_dist(centre))
                .fold(f64::INFINITY, f64::min);
            let d = (nearest - half_diag).max(0.0);
            let closed = || {
                size > self.lateral_top
                    && !self.open.is_some_and(|o| {
                        let grow = size as f64 * self.fine;
                        let (s0, d0) = (i0 as f64 * self.fine, j0 as f64 * self.fine);
                        o.open(Bbox { s0: s0 - grow, d0: d0 - grow, s1: s0 + 2.0 * grow, d1: d0 + 2.0 * grow })
                    })
            };
            if self.needs(d) < size || closed() {
                let h = size / 2;
                for (di, dj) in [(0, 0), (h, 0), (0, h), (h, h)] {
                    self.cell(i0 + di, j0 + dj, h, near)?;
                }
                return Ok(());
            }
        }
        for (i, j) in [(i0, j0), (i0 + size, j0), (i0, j0 + size), (i0 + size, j0 + size)] {
            if !self.inside(self.at(i, j)) {
                continue;
            }
            let e = self.found.entry((i, j)).or_insert(size);
            *e = (*e).min(size);
        }
        if self.found.len() > self.max_nodes {
            return Err(format!(
                "The mesh would pass {} points: widen fine_spacing or lateral_spacing, or narrow fine_radius or the corridor",
                self.max_nodes
            ));
        }
        Ok(())
    }
}

impl Mesh {
    /// The mesh round A–B, refined round A, B and every outline in `features` (in `frame`'s coordinates).
    pub fn build(frame: Frame, spec: &Spec, features: &[Shape]) -> Result<Mesh, String> {
        Mesh::build_open(frame, spec, features, None)
    }

    /// `build`, and in the open past `lateral_spacing` up to `open_spacing`: a cell may be coarser than
    /// `lateral_spacing` only where `open` says the cell, grown by its own size, is open (`Open`), and it is as far
    /// from every outline as the doubling rule asks.
    pub fn build_open(frame: Frame, spec: &Spec, features: &[Shape], open: Option<&dyn Open>) -> Result<Mesh, String> {
        if !(spec.fine > 0.0 && spec.lateral >= spec.fine && spec.width > 0.0) {
            return Err("The mesh needs 0 < fine_spacing ≤ lateral_spacing and a corridor".into());
        }
        let fine = spec.fine;
        let steps = |m: f64| {
            let mut top = 1i64;
            while (top * 2) as f64 * fine <= m + 1e-9 {
                top *= 2;
            }
            top
        };
        let lateral_top = steps(spec.lateral);
        let top = match open {
            Some(_) => steps(spec.open.max(spec.lateral)),
            None => lateral_top,
        };
        let length = frame.length;
        let half_width = spec.width / 2.0;
        let mut all: Vec<Shape> = vec![Shape::Point(Sd::new(0.0, 0.0)), Shape::Point(Sd::new(length, 0.0))];
        let corridor = Bbox {
            s0: -half_width,
            d0: -half_width,
            s1: length + half_width,
            d1: half_width,
        };
        let reach = spec.fine_radius + 2.0 * top as f64 * fine;
        all.extend(
            features
                .iter()
                .filter(|f| f.bbox().overlaps(&corridor.grow(reach)))
                .cloned(),
        );
        let mut b = Builder {
            fine,
            radius: spec.fine_radius,
            top,
            lateral_top,
            open,
            length,
            half_width,
            max_nodes: spec.max_nodes,
            features: &all,
            found: HashMap::new(),
        };
        let cell_m = top as f64 * fine;
        let i0 = (corridor.s0 / cell_m).floor() as i64;
        let i1 = (corridor.s1 / cell_m).ceil() as i64;
        let j0 = (corridor.d0 / cell_m).floor() as i64;
        let j1 = (corridor.d1 / cell_m).ceil() as i64;
        let boxes: Vec<Bbox> = all.iter().map(Shape::bbox).collect();
        for ci in i0..i1 {
            for cj in j0..j1 {
                let (si, sj) = (ci * top, cj * top);
                let centre = Sd::new((si as f64 + top as f64 / 2.0) * fine, (sj as f64 + top as f64 / 2.0) * fine);
                let limit = spec.fine_radius + 2.0 * cell_m + cell_m * std::f64::consts::SQRT_2;
                let near: Vec<usize> = (0..all.len()).filter(|&k| boxes[k].dist(centre) < limit).collect();
                b.cell(si, sj, top, &near)?;
            }
        }
        let mut keys: Vec<((i64, i64), i64)> = b.found.into_iter().collect();
        keys.sort_unstable();
        let mut nodes = Vec::with_capacity(keys.len() + 1);
        let mut index = HashMap::with_capacity(keys.len());
        for (k, &((i, j), size)) in keys.iter().enumerate() {
            let at = Sd::new(i as f64 * fine, j as f64 * fine);
            nodes.push(Node {
                at,
                ll: frame.to_latlon(at),
                spacing: size as f64 * fine,
            });
            index.insert((i, j), k as u32);
        }
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        for &((i, j), size) in &keys {
            let me = index[&(i, j)];
            // Twice its spacing would only repeat these headings at double length; the coarser point's own half
            // step joins it back.
            for step in [size / 2, size] {
                if step < 1 {
                    continue;
                }
                for (di, dj) in DIRS {
                    if let Some(&other) = index.get(&(i + di * step, j + dj * step)) {
                        pairs.push((me, other));
                        pairs.push((other, me));
                    }
                }
            }
        }
        let a = *index.get(&(0, 0)).ok_or("A is not on the mesh")?;
        let bi = (length / fine).round() as i64;
        let b_node = match index.get(&(bi, 0)) {
            Some(&k) if (bi as f64 * fine - length).abs() < 1.0 => k,
            _ => {
                let k = nodes.len() as u32;
                let at = Sd::new(length, 0.0);
                nodes.push(Node {
                    at,
                    ll: frame.b,
                    spacing: fine,
                });
                for i in bi - 3..=bi + 3 {
                    for j in -3..=3 {
                        if let Some(&o) = index.get(&(i, j))
                            && nodes[o as usize].at.dist(at) <= 2.3 * fine
                        {
                            pairs.push((k, o));
                            pairs.push((o, k));
                        }
                    }
                }
                k
            }
        };
        pairs.sort_unstable();
        pairs.dedup();
        let mut adj_start = vec![0u32; nodes.len() + 1];
        for &(from, _) in &pairs {
            adj_start[from as usize + 1] += 1;
        }
        for k in 0..nodes.len() {
            adj_start[k + 1] += adj_start[k];
        }
        let adj = pairs.into_iter().map(|(_, to)| to).collect();
        Ok(Mesh {
            frame,
            spec: spec.clone(),
            coarse: top as f64 * fine,
            nodes,
            index,
            adj_start,
            adj,
            a,
            b: b_node,
        })
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn neighbours(&self, n: u32) -> &[u32] {
        let (s, e) = (self.adj_start[n as usize] as usize, self.adj_start[n as usize + 1] as usize);
        &self.adj[s..e]
    }

    /// Where a node's joins start among every node's (`neighbours(n)[i]` is join `first_join(n) + i`): an index for
    /// keeping something about each join, one way.
    pub fn first_join(&self, n: u32) -> usize {
        self.adj_start[n as usize] as usize
    }

    /// Joins, one way each: the index `first_join` counts in.
    pub fn joins(&self) -> usize {
        self.adj.len()
    }

    /// The join from `u` to `v`, where they are neighbours.
    pub fn join_of(&self, u: u32, v: u32) -> Option<usize> {
        self.neighbours(u).iter().position(|&w| w == v).map(|i| self.first_join(u) + i)
    }

    /// Joins, counted one way.
    pub fn edges(&self) -> usize {
        self.adj.len() / 2
    }

    /// The node at a lattice point, in fine steps from A.
    pub fn at_lattice(&self, i: i64, j: i64) -> Option<u32> {
        self.index.get(&(i, j)).copied()
    }

    /// The node nearest a point in the frame.
    pub fn nearest(&self, p: Sd) -> u32 {
        let f = self.spec.fine;
        let (ci, cj) = ((p.s / f).round() as i64, (p.d / f).round() as i64);
        let mut best = (f64::INFINITY, self.a);
        let mut reach = 1;
        while reach <= (self.coarse / f) as i64 * 2 {
            for i in ci - reach..=ci + reach {
                for j in cj - reach..=cj + reach {
                    if let Some(&k) = self.index.get(&(i, j)) {
                        let d = self.nodes[k as usize].at.dist(p);
                        if d < best.0 {
                            best = (d, k);
                        }
                    }
                }
            }
            if best.0.is_finite() {
                break;
            }
            reach *= 2;
        }
        let b = &self.nodes[self.b as usize];
        if b.at.dist(p) < best.0 { self.b } else { best.1 }
    }
}

#[cfg(test)]
mod tests;
