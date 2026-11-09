//! The terrain floor on a raster in the planner's frame: each cell's highest ground (the most of its corners'),
//! then the highest within `terrain_clearance_radius` by a square max filter (the square holds the circle, so it
//! errs high), plus `terrain_clearance`, or the ground plus `floor` where that is higher.

use crate::geo::{Frame, Sd};
use crate::shape::{Bbox, Metric};

use super::Ground;

/// The terrain's own spacing (3″ ≈ 90 m): the raster is no coarser unless it would pass `MAX_CELLS`.
pub const TERRAIN_CELL_M: f64 = 90.0;
pub const MAX_CELLS: usize = 16_000_000;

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
        let area = area.grow(radius);
        let (w, h) = (area.s1 - area.s0, area.d1 - area.d0);
        // The ground is read every `sample` metres: the terrain's own spacing for a route, coarser for a quick look
        // over a wide disc (the reach), which may then miss a peak between samples.
        let sample = sample.max(TERRAIN_CELL_M);
        let mut cell = sample;
        if (w / cell).ceil() * (h / cell).ceil() > MAX_CELLS as f64 {
            cell = (w * h / MAX_CELLS as f64).sqrt().ceil();
        }
        let nx = (w / cell).ceil().max(1.0) as usize;
        let ny = (h / cell).ceil().max(1.0) as usize;
        // Samples every `cell / sub`, no more than `sample` apart.
        let sub = (cell / sample).ceil().max(1.0) as usize;
        let step = cell / sub as f64;
        let row = |k: usize| -> Vec<f32> {
            let d = area.d0 + k as f64 * step;
            (0..=nx * sub)
                .map(|m| {
                    let p = Sd::new(area.s0 + m as f64 * step, d);
                    ground.ground_msl(frame.to_latlon(p)).map_or(f32::NAN, |g| g as f32)
                })
                .collect()
        };
        let mut highest = vec![f32::NAN; nx * ny];
        let mut below = row(0);
        for y in 0..ny {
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
            highest[y * nx..(y + 1) * nx].copy_from_slice(&best);
        }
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
        let mut dilated = highest.clone();
        let mut scratch = Vec::new();
        for y in 0..ny {
            max_filter(&mut dilated[y * nx..(y + 1) * nx], cells(row_scale[y]), &mut scratch);
        }
        let r = cells(row_scale.iter().copied().fold(f64::INFINITY, f64::min));
        let mut col = vec![0f32; ny];
        for x in 0..nx {
            for y in 0..ny {
                col[y] = dilated[y * nx + x];
            }
            max_filter(&mut col, r, &mut scratch);
            for y in 0..ny {
                dilated[y * nx + x] = col[y];
            }
        }
        let floor = highest
            .iter()
            .zip(&dilated)
            .map(|(&g, &m)| {
                // f32::max takes the number over a NaN: not held must stay not held.
                if g.is_nan() || m.is_nan() {
                    f32::NAN
                } else {
                    (m + clearance as f32).max(g + floor_agl as f32)
                }
            })
            .collect();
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

    /// The lowest floor anywhere held: where the altitude bands start.
    pub fn min_floor(&self) -> Option<f64> {
        self.floor
            .iter()
            .filter(|v| !v.is_nan())
            .fold(None, |m: Option<f32>, &v| Some(m.map_or(v, |m| m.min(v))))
            .map(|v| v as f64)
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
