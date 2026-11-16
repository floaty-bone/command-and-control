//! The wind and temperature the search prices its joins through (step 4.1): the forecast (`reach::Winds`) sampled
//! once per corridor on a grid in the planner's frame, every `CELL_M` across, every `band_step` from sea level to
//! the ceiling, every hour of the window, and read back bilinear in space, linear in height and in time.
//!
//! A join is priced thousands of times a second, so the forecast is not asked there. And because every value read is
//! a weighted mean of the grid's samples, the strongest wind sampled bounds every wind the search can meet: the
//! heuristic's tailwind (`Heuristic`) is that, and stays admissible.

use crate::compile::Window;
use crate::geo::{Frame, Sd};
use crate::perf::{air, Wind};
use crate::reach::{Aloft, Winds};
use crate::shape::Bbox;

/// The grid's spacing across the ground, metres. The global models a node holds are 13–25 km apart; the finest
/// (HRRR, 3 km) is surface only.
pub const CELL_M: f64 = 10_000.0;
pub const HOUR_MS: i64 = 3_600_000;
/// The width of the course bins the tailwind bound is kept in, degrees.
pub const BIN_DEG: f64 = 5.0;
const BINS: usize = (360.0 / BIN_DEG) as usize;
/// A grid point the forecast wasn't asked at (`AirGrid::slot`).
const UNREAD: u32 = u32::MAX;

#[derive(Debug, Clone)]
pub struct AirGrid {
    s0: f64,
    d0: f64,
    cell: f64,
    nx: usize,
    ny: usize,
    alt_step: f64,
    nz: usize,
    t0: i64,
    nt: usize,
    /// `[y][x]`: each grid point's place among the points the forecast was asked at, `UNREAD` where it wasn't (off a
    /// bent tube: most of its box). Only those are held: over 5,800 km a tube's box held three times its points.
    slot: std::sync::Arc<Vec<u32>>,
    /// The points the forecast was asked at.
    read: usize,
    /// `[t][z][slot]`: east, north (m/s), temperature (°C, NaN where not given). NaN wind where not held.
    cells: std::sync::Arc<Vec<[f32; 3]>>,
    /// `[slot][z][bin]`: the most tailwind any hour at that grid point and height gives a course in each `BIN_DEG`
    /// bin, m/s (never below 0): every hour held, or those to its horizon (`until`). Shared by the copies a search
    /// with the same hours makes.
    tails: std::sync::Arc<Vec<f32>>,
    /// The hours the tails are taken over, from `t0`.
    pub tail_hours: usize,
    /// The strongest wind sampled, m/s.
    pub max_wind_mps: f64,
    /// The coldest and warmest departure from the standard atmosphere sampled, K.
    pub deviation_k: (f64, f64),
    /// Whether any sample was held.
    pub held: bool,
}

impl AirGrid {
    /// Samples `winds` over `area` (the compile's corridor box) from sea level to `ceiling`, over `window`.
    pub fn build(frame: &Frame, area: Bbox, winds: &dyn Winds, ceiling: f64, alt_step: f64, window: Window) -> AirGrid {
        let tube = crate::tube::Tube::straight(frame.length, 0.0);
        AirGrid::build_in(frame, area, &tube, winds, ceiling, alt_step, window, CELL_M)
    }

    /// `build`, every `cell` metres, asking the forecast only at points a bent tube (`tube::Tube::reads`) reaches
    /// within two cells: the rest are not held (NaN), which every read already passes over. A straight tube is
    /// sampled over its whole box, as `build`.
    #[allow(clippy::too_many_arguments)]
    pub fn build_in(
        frame: &Frame,
        area: Bbox,
        tube: &crate::tube::Tube,
        winds: &dyn Winds,
        ceiling: f64,
        alt_step: f64,
        window: Window,
        cell: f64,
    ) -> AirGrid {
        let nx = ((area.s1 - area.s0) / cell).ceil().max(1.0) as usize + 1;
        let ny = ((area.d1 - area.d0) / cell).ceil().max(1.0) as usize + 1;
        let alt_step = alt_step.max(100.0);
        let nz = (ceiling.max(0.0) / alt_step).ceil() as usize + 1;
        let t0 = window.from_ms.div_euclid(HOUR_MS) * HOUR_MS;
        let nt = ((window.to_ms - t0).max(0) as f64 / HOUR_MS as f64).ceil() as usize + 1;
        let points: Vec<_> = (0..ny)
            .flat_map(|y| (0..nx).map(move |x| (x, y)))
            .map(|(x, y)| Sd::new(area.s0 + x as f64 * cell, area.d0 + y as f64 * cell))
            .map(|p| tube.reads(p, 2.0 * cell).then(|| frame.to_latlon(p)))
            .collect();
        let mut slot = vec![UNREAD; points.len()];
        let mut asked = Vec::new();
        for (k, p) in points.iter().enumerate() {
            if let Some(p) = p {
                slot[k] = asked.len() as u32;
                asked.push(*p);
            }
        }
        let read = asked.len();
        // Every hour and height on its own core (a 5,700 km corridor over 48 hours asks the forecast ~40 M times).
        let slices = crate::par::map(nt * nz, |tz| {
            let (t, z) = (tz / nz, tz % nz);
            let when = t0 + t as i64 * HOUR_MS;
            let alt = z as f64 * alt_step;
            let (mut max_wind, mut lo, mut hi, mut held) = (0.0f64, f64::INFINITY, f64::NEG_INFINITY, false);
            let mut cells = Vec::with_capacity(read);
            for &p in &asked {
                match winds.wind_and_temp(p, alt, when) {
                    Some(a) => {
                        held = true;
                        max_wind = max_wind.max(a.wind.speed());
                        if let Some(c) = a.temp_c {
                            let dev = c + 273.15 - air::isa_temp_k(alt);
                            lo = lo.min(dev);
                            hi = hi.max(dev);
                        }
                        cells.push([a.wind.east_mps as f32, a.wind.north_mps as f32, a.temp_c.map_or(f32::NAN, |c| c as f32)]);
                    }
                    None => cells.push([f32::NAN; 3]),
                }
            }
            (cells, max_wind, lo, hi, held)
        });
        let (mut max_wind, mut lo, mut hi, mut held) = (0.0f64, f64::INFINITY, f64::NEG_INFINITY, false);
        let mut cells = Vec::with_capacity(nt * nz * read);
        for (c, w, l, h, any) in slices {
            cells.extend(c);
            max_wind = max_wind.max(w);
            lo = lo.min(l);
            hi = hi.max(h);
            held |= any;
        }
        let tails = tails(&cells, nt, nt, nz, read);
        AirGrid {
            slot: std::sync::Arc::new(slot),
            read,
            s0: area.s0,
            d0: area.d0,
            cell,
            nx,
            ny,
            alt_step,
            nz,
            t0,
            nt,
            cells: std::sync::Arc::new(cells),
            tails: std::sync::Arc::new(tails),
            tail_hours: nt,
            max_wind_mps: max_wind,
            deviation_k: if lo.is_finite() { (lo, hi) } else { (0.0, 0.0) },
            held,
        }
    }

    /// Calm air at the standard temperature everywhere: no forecast held.
    pub fn calm() -> AirGrid {
        AirGrid {
            s0: 0.0,
            d0: 0.0,
            cell: CELL_M,
            nx: 1,
            ny: 1,
            alt_step: 1000.0,
            nz: 1,
            t0: 0,
            nt: 1,
            slot: std::sync::Arc::new(vec![0]),
            read: 1,
            cells: std::sync::Arc::new(vec![[f32::NAN; 3]]),
            tails: std::sync::Arc::new(vec![0.0; BINS]),
            tail_hours: 1,
            max_wind_mps: 0.0,
            deviation_k: (0.0, 0.0),
            held: false,
        }
    }

    /// The same air, its tailwind bound taken only over the hours to `until_ms` (and the hour after, which the hours
    /// before it are read against): for a search that knows no route worth having is still flying after then
    /// (`search::plan::horizon`). The samples are shared, not copied.
    pub fn until(&self, until_ms: i64) -> AirGrid {
        let hours = ((until_ms - self.t0).max(0) as f64 / HOUR_MS as f64).ceil() as usize + 1;
        let hours = hours.clamp(1, self.nt);
        if hours >= self.tail_hours {
            return self.clone();
        }
        AirGrid { tails: std::sync::Arc::new(tails(&self.cells, self.nt, hours, self.nz, self.read)), tail_hours: hours, ..self.clone() }
    }

    /// The most tailwind any hour gives a course in `bin` at grid point `yx` and height `z`; none where unread.
    fn tail(&self, yx: usize, z: usize, bin: usize) -> f32 {
        match self.slot[yx] {
            UNREAD => 0.0,
            k => self.tails[(k as usize * self.nz + z) * BINS + bin],
        }
    }

    /// The course bin a course falls in, for `tail_near`.
    pub fn bin(course_deg: f64) -> usize {
        ((course_deg.rem_euclid(360.0) / BIN_DEG) as usize).min(BINS - 1)
    }

    /// The grid point at the south-west corner of the cell a point is in (clamped to the grid), as an index.
    pub fn cell_of(&self, p: Sd) -> u32 {
        let x = (((p.s - self.s0) / self.cell).floor().max(0.0) as usize).min(self.nx.saturating_sub(2));
        let y = (((p.d - self.d0) / self.cell).floor().max(0.0) as usize).min(self.ny.saturating_sub(2));
        (y * self.nx + x) as u32
    }

    /// The most tailwind any hour gives a course in `bin` at height `z`, round the cells `a` and `b` (`cell_of`)
    /// together: the bound for a join shorter than half a cell from one to the other.
    pub fn tail_near(&self, a: u32, b: u32, z: usize, bin: usize) -> f32 {
        // Every grid point of every cell in the box from one cell to the other: a join between diagonal cells may
        // cut a third.
        let (a, b) = (a as usize, b as usize);
        let (ax, ay, bx, by) = (a % self.nx, a / self.nx, b % self.nx, b / self.nx);
        let mut most = 0.0f32;
        for y in ay.min(by)..=(ay.max(by) + 1).min(self.ny - 1) {
            for x in ax.min(bx)..=(ax.max(bx) + 1).min(self.nx - 1) {
                most = most.max(self.tail(y * self.nx + x, z, bin));
            }
        }
        most
    }

    /// The grid's spacing across the ground, metres.
    pub fn cell_m(&self) -> f64 {
        self.cell
    }

    /// The heights the grid holds, m MSL, lowest first.
    pub fn heights(&self) -> Vec<f64> {
        (0..self.nz).map(|z| z as f64 * self.alt_step).collect()
    }

    /// The most tailwind a straight join from `p0` to `p1` on `course_deg` can meet at each of the grid's heights
    /// (and so between the two either side of it), at any hour, m/s, into `out`: the most of the grid points round
    /// every cell it passes through (looked at every quarter cell along it), whose winds every value read along it
    /// is a weighted mean of.
    pub fn max_tail(&self, p0: Sd, p1: Sd, course_deg: f64, out: &mut Vec<f64>) {
        out.clear();
        out.resize(self.nz, 0.0);
        let bin = ((course_deg.rem_euclid(360.0) / BIN_DEG) as usize).min(BINS - 1);
        let n = (p0.dist(p1) / (self.cell / 4.0)).ceil().max(1.0) as usize;
        let mut last = usize::MAX;
        for k in 0..=n {
            let f = k as f64 / n as f64;
            let p = Sd::new(p0.s + (p1.s - p0.s) * f, p0.d + (p1.d - p0.d) * f);
            let fx = ((p.s - self.s0) / self.cell).clamp(0.0, (self.nx - 1) as f64);
            let fy = ((p.d - self.d0) / self.cell).clamp(0.0, (self.ny - 1) as f64);
            let cell = fy.floor() as usize * self.nx + fx.floor() as usize;
            if cell == last {
                continue;
            }
            last = cell;
            for x in [fx.floor() as usize, (fx.ceil() as usize).min(self.nx - 1)] {
                for y in [fy.floor() as usize, (fy.ceil() as usize).min(self.ny - 1)] {
                    for (z, o) in out.iter_mut().enumerate() {
                        *o = o.max(self.tail(y * self.nx + x, z, bin) as f64);
                    }
                }
            }
        }
    }

    fn get(&self, t: usize, z: usize, y: usize, x: usize) -> [f32; 3] {
        match self.slot[y * self.nx + x] {
            UNREAD => [f32::NAN; 3],
            k => self.cells[(t * self.nz + z) * self.read + k as usize],
        }
    }

    /// The air at a point, height (m MSL) and time: the wind and the day's temperature, calm and standard where
    /// nothing round it is held. Outside the grid, its edge.
    pub fn at(&self, p: Sd, alt: f64, t_ms: i64) -> Aloft {
        let axis = |v: f64, n: usize| -> (usize, usize, f64) {
            if n < 2 {
                return (0, 0, 0.0);
            }
            let v = v.clamp(0.0, (n - 1) as f64);
            let i = (v.floor() as usize).min(n - 2);
            (i, i + 1, v - i as f64)
        };
        let (x0, x1, fx) = axis((p.s - self.s0) / self.cell, self.nx);
        let (y0, y1, fy) = axis((p.d - self.d0) / self.cell, self.ny);
        let (z0, z1, fz) = axis(alt / self.alt_step, self.nz);
        let (t0, t1, ft) = axis((t_ms - self.t0) as f64 / HOUR_MS as f64, self.nt);
        let (mut w, mut sum, mut tw, mut tsum) = (0.0, [0.0f64; 2], 0.0, 0.0);
        for (t, a) in [(t0, 1.0 - ft), (t1, ft)] {
            for (z, b) in [(z0, 1.0 - fz), (z1, fz)] {
                for (y, c) in [(y0, 1.0 - fy), (y1, fy)] {
                    for (x, d) in [(x0, 1.0 - fx), (x1, fx)] {
                        let k = a * b * c * d;
                        if k == 0.0 {
                            continue;
                        }
                        let v = self.get(t, z, y, x);
                        if v[0].is_finite() {
                            w += k;
                            sum[0] += k * v[0] as f64;
                            sum[1] += k * v[1] as f64;
                        }
                        if v[2].is_finite() {
                            // The departure from standard is what is interpolated in height.
                            let dev = v[2] as f64 + 273.15 - air::isa_temp_k(z as f64 * self.alt_step);
                            tw += k;
                            tsum += k * dev;
                        }
                    }
                }
            }
        }
        Aloft {
            wind: if w > 1e-9 { Wind { east_mps: sum[0] / w, north_mps: sum[1] / w } } else { Wind::default() },
            temp_c: (tw > 1e-9).then(|| air::isa_temp_k(alt) + tsum / tw - 273.15),
            gust_mps: None,
        }
    }
}

/// The tailwind bound (`AirGrid::tails`) over the first `hours` of `nt`: for a course anywhere in a bin, a wind's
/// along-track part is at most its part along the bin's middle plus its speed times the chord to the bin's edge.
fn tails(cells: &[[f32; 3]], nt: usize, hours: usize, nz: usize, points: usize) -> Vec<f32> {
    let slack = 2.0 * (BIN_DEG / 2.0 / 2.0).to_radians().sin();
    let bins: Vec<(f64, f64)> = (0..BINS).map(|bin| ((bin as f64 + 0.5) * BIN_DEG).to_radians().sin_cos()).collect();
    let bins = &bins;
    let hours = hours.min(nt);
    crate::par::chunks(points, |yxs| {
        let mut out = Vec::with_capacity(yxs.len() * nz * BINS);
        // Each point and height's winds over the hours gathered once (they lie a slice apart), then every bin.
        let mut winds: Vec<(f64, f64, f64)> = Vec::with_capacity(hours);
        for yx in yxs {
            for z in 0..nz {
                winds.clear();
                winds.extend((0..hours).map(|t| cells[(t * nz + z) * points + yx]).filter(|w| w[0].is_finite()).map(|w| {
                    let (e, n) = (w[0] as f64, w[1] as f64);
                    (e, n, e.hypot(n) * slack)
                }));
                for &(s, c) in bins.iter() {
                    let most = winds.iter().fold(0.0f64, |m, &(e, n, k)| m.max(e * s + n * c + k));
                    out.push(most as f32);
                }
            }
        }
        out
    })
}
