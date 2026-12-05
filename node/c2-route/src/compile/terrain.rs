//! The terrain floor on a raster in the planner's frame: each cell's highest ground, then the highest within
//! `terrain_clearance_radius` by a square max filter (the square holds the circle, so it errs high), plus
//! `terrain_clearance`, or the ground plus `floor` where that is higher.
//!
//! A cell's highest ground: where the ground is held as posts (GLO-30, TERRAIN_PLAN.md), the highest post in or round
//! the cell's box of latitude and longitude, read from the posts themselves (`Ground::highest_in`), cells as small as
//! the posts are apart; otherwise the most of samples at its corners and between them.

use crate::geo::{Frame, LatLon, Sd};
use crate::shape::{Bbox, Metric};

use super::Ground;

/// The spacing sampled where the ground isn't held as posts (3″ ≈ 90 m, the old terrain's): the raster is no coarser
/// unless it would pass `MAX_CELLS`.
pub const TERRAIN_CELL_M: f64 = 90.0;
/// Enough for a 250 km reach, or a 1,000 km corridor 30 km wide, at GLO-30's 1″ (30 m) cells.
pub const MAX_CELLS: usize = 40_000_000;
/// The side of the blocks of cells the raster asks `Ground::may_hold` about, in cells.
const BLOCK: usize = 32;
/// The width of the bands along the route the raster reads posts in, metres: about a GLO-30 square's side (0.25°).
const BAND_M: f64 = 25_000.0;
/// Cells at least this many blocks of posts across (`Ground::block_m`) read the blocks' maxima, so the posts need not
/// be decoded (the track pass's 8 km cells over 1,900 squares took 130 s): a cell's height is then at most a block
/// (~1 km) further round it, never lower, against a clearance radius that already reaches a whole cell round.
const COARSE_BLOCKS: f64 = 4.0;

/// How much of a box's terrain floor is held (`Raster::floor_range`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Held {
    /// Every cell, its lowest and highest floor, m MSL.
    All(f64, f64),
    /// Some cells and not others.
    Part,
    None,
}

#[derive(Debug, Clone)]
pub struct Raster {
    pub s0: f64,
    pub d0: f64,
    pub cell: f64,
    pub nx: usize,
    pub ny: usize,
    /// Each cell's highest ground, m MSL; NaN where not held.
    ground: Vec<f32>,
    /// Each cell's floor, m MSL; NaN where any ground it depends on is not held.
    floor: Vec<f32>,
}

/// The most over `[i − r, i + r]` of each element, NaN (not held) winning: a monotonic queue, O(n).
fn max_filter(line: &mut [f32], r: usize, scratch: &mut Vec<f32>) {
    let n = line.len();
    if r == 0 || n == 0 {
        return;
    }
    scratch.clear();
    scratch.extend(line.iter().map(|v| if v.is_nan() { f32::INFINITY } else { *v }));
    let mut q: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    let mut next = 0;
    for (i, out) in line.iter_mut().enumerate() {
        let hi = (i + r).min(n - 1);
        while next <= hi {
            while q.back().is_some_and(|&k| scratch[k] <= scratch[next]) {
                q.pop_back();
            }
            q.push_back(next);
            next += 1;
        }
        while q.front().is_some_and(|&k| k + r < i) {
            q.pop_front();
        }
        let m = scratch[*q.front().unwrap()];
        *out = if m.is_infinite() { f32::NAN } else { m };
    }
}

impl Raster {
    pub fn build(
        frame: &Frame,
        area: Bbox,
        ground: &dyn Ground,
        floor_agl: f64,
        clearance: f64,
        radius: f64,
        sample: f64,
    ) -> Raster {
        let tube = crate::tube::Tube::straight(frame.length, 0.0);
        Raster::build_in(frame, area, &tube, ground, floor_agl, clearance, radius, sample)
    }

    /// `build`, reading only the blocks a bent tube (`tube::Tube::reads`) reaches with the radius: the rest of the box
    /// isn't held. A straight tube reads its whole box, as `build`.
    #[allow(clippy::too_many_arguments)]
    pub fn build_in(
        frame: &Frame,
        area: Bbox,
        tube: &crate::tube::Tube,
        ground: &dyn Ground,
        floor_agl: f64,
        clearance: f64,
        radius: f64,
        sample: f64,
    ) -> Raster {
        let area = area.grow(radius);
        let (w, h) = (area.s1 - area.s0, area.d1 - area.d0);
        // Cells of `sample` metres: the terrain's own spacing for a route, coarser for a quick look over a wide disc
        // (the reach). Held as posts, a cell of any size is the highest post in it; sampled, a coarse cell may miss a
        // peak between samples.
        let posts = ground.post_spacing_m();
        let sample = sample.max(posts.unwrap_or(TERRAIN_CELL_M));
        let mut cell = sample;
        if (w / cell).ceil() * (h / cell).ceil() > MAX_CELLS as f64 {
            cell = (w * h / MAX_CELLS as f64).sqrt().ceil();
        }
        let nx = (w / cell).ceil().max(1.0) as usize;
        let ny = (h / cell).ceil().max(1.0) as usize;
        // Samples every `cell / sub`, no more than `sample` apart.
        let sub = (cell / sample).ceil().max(1.0) as usize;
        let step = cell / sub as f64;
        // Blocks of `BLOCK` × `BLOCK` cells where no ground is held (`Ground::may_hold`, asked over a disc holding the
        // block and two cells round it, sheet metres taken 5% long), not read: every sample in them is not held.
        let (bx, by) = (nx.div_ceil(BLOCK), ny.div_ceil(BLOCK));
        let reach = (BLOCK as f64 * cell * std::f64::consts::FRAC_1_SQRT_2 + 2.0 * cell) * 1.05;
        let held = crate::par::map(bx * by, |b| {
            let (i, j) = (b % bx, b / bx);
            let centre = Sd::new(area.s0 + (i as f64 + 0.5) * BLOCK as f64 * cell, area.d0 + (j as f64 + 0.5) * BLOCK as f64 * cell);
            tube.reads(centre, reach + radius) && ground.may_hold(frame.to_latlon(centre), reach)
        });
        let row = |k: usize| -> Vec<f32> {
            let d = area.d0 + k as f64 * step;
            let held_row = &held[((k / sub).min(ny - 1) / BLOCK) * bx..][..bx];
            (0..=nx * sub)
                .map(|m| {
                    if !held_row[(m / sub).min(nx - 1) / BLOCK] {
                        return f32::NAN;
                    }
                    let p = Sd::new(area.s0 + m as f64 * step, d);
                    ground.ground_msl(frame.to_latlon(p)).map_or(f32::NAN, |g| g as f32)
                })
                .collect()
        };
        // Each cell's corners on the ground, a row of them: every eighth exactly (the frame's geodesic), those between
        // along the straight line in latitude and longitude between them (over 8 cells, ~250 m, within micrometres of
        // exact: only where a cell's box falls, never a height).
        const EXACT_EVERY: usize = 8;
        // The corners of cells `xs` (its start a multiple of `EXACT_EVERY`, so each is worked out as across the whole
        // row): `xs.len() + 1` of them.
        let corners = |y: usize, xs: std::ops::Range<usize>| -> Vec<LatLon> {
            let d = area.d0 + y as f64 * cell;
            let at = |x: usize| frame.to_latlon(Sd::new(area.s0 + x as f64 * cell, d));
            let mut out = Vec::with_capacity(xs.len() + 1);
            let mut x0 = xs.start;
            let mut p0 = at(x0);
            out.push(p0);
            while x0 < xs.end {
                let x1 = (x0 + EXACT_EVERY).min(xs.end);
                let p1 = at(x1);
                let dlon = (p1.lon - p0.lon + 180.0).rem_euclid(360.0) - 180.0;
                for x in x0 + 1..x1 {
                    let f = (x - x0) as f64 / (x1 - x0) as f64;
                    out.push(LatLon::new(p0.lat + (p1.lat - p0.lat) * f, p0.lon + dlon * f));
                }
                out.push(p1);
                (x0, p0) = (x1, p1);
            }
            out
        };
        // Cells many blocks of posts across (the coarse looks) read the blocks' maxima, not the posts (`highest_round`).
        let coarse = ground.block_m().is_some_and(|b| cell >= COARSE_BLOCKS * b);
        // Cells `xs` of rows `ys`, row by row.
        let by_posts = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| -> Vec<f32> {
            let mut out = Vec::with_capacity(ys.len() * xs.len());
            let mut below = corners(ys.start, xs.clone());
            for y in ys {
                let above = corners(y + 1, xs.clone());
                let held_row = &held[(y / BLOCK) * bx..][..bx];
                for (i, x) in xs.clone().enumerate() {
                    if !held_row[x / BLOCK] {
                        out.push(f32::NAN);
                        continue;
                    }
                    // The cell's box of latitude and longitude: its four corners', longitudes taken round to the
                    // first's side of the antimeridian.
                    let c = [below[i], below[i + 1], above[i], above[i + 1]];
                    let lon = |p: LatLon| c[0].lon + (p.lon - c[0].lon + 180.0).rem_euclid(360.0) - 180.0;
                    let (mut s, mut n, mut w, mut e) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
                    for p in c {
                        (s, n) = (s.min(p.lat), n.max(p.lat));
                        (w, e) = (w.min(lon(p)), e.max(lon(p)));
                    }
                    let h = if coarse { ground.highest_round(s, n, w, e) } else { ground.highest_in(s, n, w, e) };
                    out.push(h.map_or(f32::NAN, |g| g as f32));
                }
                below = above;
            }
            out
        };
        // From the posts, in bands along the route, each band's rows on every core: the ground's squares are read
        // when first asked for and the oldest let go (the node's `HeldGround`), so the squares held at once are those
        // round one band, not every square the corridor crosses (a long route over held ground: gigabytes).
        let banded = || -> Vec<f32> {
            let band = ((BAND_M / cell).ceil() as usize).max(1).next_multiple_of(EXACT_EVERY);
            let mut out = vec![f32::NAN; nx * ny];
            for x0 in (0..nx).step_by(band) {
                let xs = x0..(x0 + band).min(nx);
                let w = xs.len();
                let part = crate::par::chunks(ny, |ys| by_posts(xs.clone(), ys));
                for (y, row) in part.chunks_exact(w).enumerate() {
                    out[y * nx + x0..][..w].copy_from_slice(row);
                }
            }
            out
        };
        // Sampled, row by row on every core (a 5,700 km corridor reads ~400 M samples): each run of rows reads the
        // sample row under its first again, which its neighbour below also read.
        let highest: Vec<f32> = if posts.is_some() { banded() } else { crate::par::chunks(ny, |ys| {
            let mut out = Vec::with_capacity(ys.len() * nx);
            let mut below = row(ys.start * sub);
            for y in ys {
                let mut best = vec![f32::NEG_INFINITY; nx];
                let mut fold = |r: &[f32]| {
                    for (x, b) in best.iter_mut().enumerate() {
                        for v in &r[x * sub..=(x + 1) * sub] {
                            *b = if v.is_nan() || b.is_nan() { f32::NAN } else { b.max(*v) };
                        }
                    }
                };
                fold(&below);
                for k in 1..=sub {
                    let r = row(y * sub + k);
                    fold(&r);
                    if k == sub {
                        below = r;
                    }
                }
                out.extend_from_slice(&best);
            }
            out
        }) };
        // The radius in cells, as far as it reaches on the ground (GEODESY_PLAN step 6): a sheet metre is less than a
        // true one off the line (the cross-track cosine) and where the sphere's metres are longer than WGS-84's, so
        // each row's along-track radius is taken at the least scale along it (its start, middle and end), and the
        // columns' at the least of all. The square only grows: the floor errs high.
        let scale_at = |d: f64| {
            [area.s0, (area.s0 + area.s1) / 2.0, area.s1]
                .iter()
                .map(|&s| Metric::at(frame, Sd::new(s, d)).min_scale())
                .fold(f64::INFINITY, f64::min)
                .max(1e-3)
        };
        let row_scale: Vec<f64> = (0..ny).map(|y| scale_at(area.d0 + (y as f64 + 0.5) * cell)).collect();
        let cells = |k: f64| (radius / (cell * k)).ceil() as usize;
        let rows: Vec<f32> = crate::par::chunks(ny, |ys| {
            let mut scratch = Vec::new();
            let mut out = Vec::with_capacity(ys.len() * nx);
            for y in ys {
                let mut line = highest[y * nx..(y + 1) * nx].to_vec();
                max_filter(&mut line, cells(row_scale[y]), &mut scratch);
                out.extend_from_slice(&line);
            }
            out
        });
        let r = cells(row_scale.iter().copied().fold(f64::INFINITY, f64::min));
        // The columns, each filtered on its own, then put back row by row.
        let cols: Vec<f32> = crate::par::chunks(nx, |xs| {
            let mut scratch = Vec::new();
            let mut out = Vec::with_capacity(xs.len() * ny);
            for x in xs {
                let mut col: Vec<f32> = (0..ny).map(|y| rows[y * nx + x]).collect();
                max_filter(&mut col, r, &mut scratch);
                out.extend_from_slice(&col);
            }
            out
        });
        // Back row by row, and the floor, on every core (at GLO-30's 30 m cells a corridor is millions of them).
        let floor: Vec<f32> = crate::par::chunks(ny, |ys| {
            let mut out = Vec::with_capacity(ys.len() * nx);
            for y in ys {
                for x in 0..nx {
                    let (g, m) = (highest[y * nx + x], cols[x * ny + y]);
                    // f32::max takes the number over a NaN: not held must stay not held.
                    out.push(if g.is_nan() || m.is_nan() { f32::NAN } else { (m + clearance as f32).max(g + floor_agl as f32) });
                }
            }
            out
        });
        Raster {
            s0: area.s0,
            d0: area.d0,
            cell,
            nx,
            ny,
            ground: highest,
            floor,
        }
    }

    fn index(&self, p: Sd) -> Option<usize> {
        let x = ((p.s - self.s0) / self.cell).floor();
        let y = ((p.d - self.d0) / self.cell).floor();
        if x < 0.0 || y < 0.0 || x >= self.nx as f64 || y >= self.ny as f64 {
            return None;
        }
        Some(y as usize * self.nx + x as usize)
    }

    fn val(v: f32) -> Option<f64> {
        if v.is_nan() { None } else { Some(v as f64) }
    }

    /// The highest ground in the point's cell, m MSL.
    pub fn ground(&self, p: Sd) -> Option<f64> {
        self.index(p).and_then(|k| Self::val(self.ground[k]))
    }

    /// The lowest a route may fly at the point, m MSL.
    pub fn floor(&self, p: Sd) -> Option<f64> {
        self.index(p).and_then(|k| Self::val(self.floor[k]))
    }

    /// The highest floor anywhere on the segment from `p0` to `p1`, m MSL, erring high: the most over the cells
    /// round points a quarter of a cell apart along it, so every point of it is in a cell counted. None where none
    /// of it is held.
    pub fn floor_max_along(&self, p0: Sd, p1: Sd) -> Option<f64> {
        let n = ((p0.dist(p1) / (self.cell / 4.0)).ceil() as usize).max(1);
        let mut best = f32::NEG_INFINITY;
        let (mut last_x, mut last_y) = (i64::MIN, i64::MIN);
        for k in 0..=n {
            let f = k as f64 / n as f64;
            let x = ((p0.s + (p1.s - p0.s) * f - self.s0) / self.cell).floor() as i64;
            let y = ((p0.d + (p1.d - p0.d) * f - self.d0) / self.cell).floor() as i64;
            if (x, y) == (last_x, last_y) {
                continue;
            }
            (last_x, last_y) = (x, y);
            for yy in (y - 1).max(0)..=(y + 1).min(self.ny as i64 - 1) {
                for xx in (x - 1).max(0)..=(x + 1).min(self.nx as i64 - 1) {
                    let v = self.floor[yy as usize * self.nx + xx as usize];
                    if v > best {
                        best = v;
                    }
                }
            }
        }
        best.is_finite().then_some(best as f64)
    }

    /// The lowest and highest floor over a box (the cells it touches, within the raster), m MSL: `Held::None` where
    /// none of it is held, `Held::Part` where only some is.
    pub fn floor_range(&self, b: Bbox) -> Held {
        let span = |lo: f64, hi: f64, o: f64, n: usize| {
            let i0 = ((lo - o) / self.cell).floor().clamp(0.0, (n - 1) as f64) as usize;
            let i1 = ((hi - o) / self.cell).floor().clamp(0.0, (n - 1) as f64) as usize;
            (i0, i1)
        };
        let (x0, x1) = span(b.s0, b.s1, self.s0, self.nx);
        let (y0, y1) = span(b.d0, b.d1, self.d0, self.ny);
        let (mut lo, mut hi, mut gaps, mut n) = (f32::INFINITY, f32::NEG_INFINITY, 0usize, 0usize);
        for y in y0..=y1 {
            for &v in &self.floor[y * self.nx + x0..=y * self.nx + x1] {
                n += 1;
                if v.is_nan() {
                    gaps += 1;
                } else {
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                if gaps > 0 && gaps < n {
                    return Held::Part;
                }
            }
        }
        if gaps == n { Held::None } else { Held::All(lo as f64, hi as f64) }
    }

    /// The lowest floor anywhere held: where the altitude bands start.
    pub fn min_floor(&self) -> Option<f64> {
        self.floor
            .iter()
            .filter(|v| !v.is_nan())
            .fold(None, |m: Option<f32>, &v| Some(m.map_or(v, |m| m.min(v))))
            .map(|v| v as f64)
    }

    /// The highest floor in each block of `block` metres (`Ridges`), for asking how high the ground rises near a point
    /// without reading every cell round it.
    pub fn ridges(&self, block: f64) -> Ridges {
        let k = (block / self.cell).ceil().max(1.0) as usize;
        let (nx, ny) = (self.nx.div_ceil(k), self.ny.div_ceil(k));
        let mut max = vec![f32::NEG_INFINITY; nx * ny];
        for y in 0..self.ny {
            for x in 0..self.nx {
                let v = self.floor[y * self.nx + x];
                if !v.is_nan() {
                    let m = &mut max[(y / k) * nx + x / k];
                    *m = m.max(v);
                }
            }
        }
        Ridges { s0: self.s0, d0: self.d0, cell: k as f64 * self.cell, nx, ny, max }
    }

    /// The highest floor held, m MSL; None where none is.
    pub fn max_floor(&self) -> Option<f64> {
        self.floor
            .iter()
            .filter(|v| !v.is_nan())
            .fold(None, |m: Option<f32>, &v| Some(m.map_or(v, |m| m.max(v))))
            .map(|v| v as f64)
    }
}

/// The terrain floor's highest in blocks of the raster (`Raster::ridges`): how high the ground rises within some
/// distance of a point, erring high by up to a block.
#[derive(Debug, Clone)]
pub struct Ridges {
    s0: f64,
    d0: f64,
    cell: f64,
    nx: usize,
    ny: usize,
    /// Each block's highest floor, m MSL; -inf where none of it is held.
    max: Vec<f32>,
}

impl Ridges {
    /// The highest floor held within `r` of `p` (the blocks the square round it meets), m MSL; None where none is.
    pub fn highest_within(&self, p: Sd, r: f64) -> Option<f64> {
        let span = |lo: f64, hi: f64, o: f64, n: usize| -> Option<(usize, usize)> {
            let (a, b) = (((lo - o) / self.cell).floor(), ((hi - o) / self.cell).floor());
            if b < 0.0 || a > (n - 1) as f64 {
                return None;
            }
            Some((a.max(0.0) as usize, (b as usize).min(n - 1)))
        };
        let (x0, x1) = span(p.s - r, p.s + r, self.s0, self.nx)?;
        let (y0, y1) = span(p.d - r, p.d + r, self.d0, self.ny)?;
        let mut best = f32::NEG_INFINITY;
        for y in y0..=y1 {
            for &v in &self.max[y * self.nx + x0..=y * self.nx + x1] {
                best = best.max(v);
            }
        }
        best.is_finite().then_some(best as f64)
    }
}

/// The highest terrain floor along the great circle from `a` to `b`, m MSL: the height a direct line must hold to
/// clear the ground everywhere on it (the check's own floor: the highest ground within `radius` plus `clearance`, or
/// the ground plus `floor_agl` where that is higher). None where no ground is held along it; ground not held on part
/// of it is left out.
pub fn line_floor(
    a: crate::geo::LatLon,
    b: crate::geo::LatLon,
    ground: &dyn Ground,
    floor_agl: f64,
    clearance: f64,
    radius: f64,
) -> Option<f64> {
    let frame = Frame::new(a, b);
    let line = Bbox { s0: 0.0, d0: 0.0, s1: frame.length, d1: 0.0 };
    let r = Raster::build(&frame, line, ground, floor_agl, clearance, radius, TERRAIN_CELL_M);
    let n = (frame.length / (r.cell / 2.0)).ceil().max(1.0) as usize;
    (0..=n)
        .filter_map(|k| r.floor(Sd::new(frame.length * k as f64 / n as f64, 0.0)))
        .fold(None, |m: Option<f64>, f| Some(m.map_or(f, |m| m.max(f))))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ridge;
    impl Ground for Ridge {
        fn ground_msl(&self, at: crate::geo::LatLon) -> Option<f64> {
            // A ridge 2,000 m high across the line, between 0.20° and 0.22° east.
            Some(if (0.20..0.22).contains(&at.lon) { 2000.0 } else { 100.0 })
        }
    }

    #[test]
    fn a_direct_line_clears_the_ridge_it_crosses() {
        use crate::geo::LatLon;
        let f = line_floor(LatLon::new(0.0, 0.0), LatLon::new(0.0, 0.5), &Ridge, 300.0, 150.0, 1000.0);
        // Over the ridge the floor (the ground plus 300 m) is higher than the clearance (its top plus 150 m).
        assert_eq!(f, Some(2300.0));
        // Stopping 5 km short of it, only the low ground counts.
        let f = line_floor(LatLon::new(0.0, 0.0), LatLon::new(0.0, 0.15), &Ridge, 300.0, 150.0, 1000.0);
        assert_eq!(f, Some(400.0));
    }

    #[test]
    fn the_max_filter_spreads_peaks_and_unknowns() {
        let mut s = Vec::new();
        let mut l = vec![0.0, 0.0, 5.0, 0.0, 0.0, 0.0, 0.0];
        max_filter(&mut l, 1, &mut s);
        assert_eq!(l, vec![0.0, 5.0, 5.0, 5.0, 0.0, 0.0, 0.0]);
        let mut l = vec![1.0, f32::NAN, 1.0, 1.0, 2.0];
        max_filter(&mut l, 1, &mut s);
        assert!(l[0].is_nan() && l[1].is_nan() && l[2].is_nan());
        assert_eq!(&l[3..], &[2.0, 2.0]);
        let mut l = vec![3.0, 1.0, 2.0];
        max_filter(&mut l, 5, &mut s);
        assert_eq!(l, vec![3.0, 3.0, 3.0]);
    }
}
