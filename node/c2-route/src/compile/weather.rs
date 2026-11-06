//! The forecast's hazards on a grid in the planner's frame: sampled once per compile at every `GRID_M` (or the
//! mesh's coarse spacing, if wider), at every `band_step` from the lowest ground to the ceiling, every hour of the
//! window. A query takes the nearest point and hour and the worse of the two levels either side, so a hazard is
//! never thinned out between levels.

use crate::geo::{Frame, Sd};
use crate::shape::Bbox;

use super::{Weather, Window};

/// The grid's least spacing, metres: HRRR's 3 km, the finest model a node holds.
pub const GRID_M: f64 = 3000.0;
pub const HOUR_MS: i64 = 3_600_000;

/// What the forecast says at a point, as the compile needs it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    /// On the icing scale (`super::ICE_*`).
    pub ice: u8,
    /// On the turbulence scale (`super::TURB_*`).
    pub turb: u8,
    pub wind: f32,
    /// NaN where the forecast gives no gust (above the surface layer).
    pub gust: f32,
    pub precip: f32,
}

#[derive(Debug, Clone)]
pub struct Grid {
    s0: f64,
    d0: f64,
    cell: f64,
    nx: usize,
    ny: usize,
    pub levels: Vec<f64>,
    t0: i64,
    nt: usize,
    /// `[t][level][y][x]`; None where not held.
    cells: Vec<Option<Cell>>,
}

impl Grid {
    pub fn build(frame: &Frame, area: Bbox, spacing: f64, levels: Vec<f64>, window: Window, wx: &dyn Weather) -> Grid {
        let cell = spacing.max(GRID_M);
        let nx = ((area.s1 - area.s0) / cell).ceil() as usize + 1;
        let ny = ((area.d1 - area.d0) / cell).ceil() as usize + 1;
        let t0 = window.from_ms.div_euclid(HOUR_MS) * HOUR_MS;
        let nt = ((window.to_ms - t0).max(0) as f64 / HOUR_MS as f64).ceil() as usize + 1;
        let mut cells = Vec::with_capacity(nt * levels.len() * nx * ny);
        let points: Vec<_> = (0..ny)
            .flat_map(|y| (0..nx).map(move |x| (x, y)))
            .map(|(x, y)| frame.to_latlon(Sd::new(area.s0 + x as f64 * cell, area.d0 + y as f64 * cell)))
            .collect();
        for t in 0..nt {
            let when = t0 + t as i64 * HOUR_MS;
            for &alt in &levels {
                for &p in &points {
                    cells.push(wx.at(p, alt, when).map(|w| Cell {
                        ice: super::ice_of_index(w.icing),
                        turb: super::turb_of_edr(w.edr),
                        wind: w.wind_mps as f32,
                        gust: w.gust_mps.map_or(f32::NAN, |g| g as f32),
                        precip: w.precip_mm_h as f32,
                    }));
                }
            }
        }
        Grid {
            s0: area.s0,
            d0: area.d0,
            cell,
            nx,
            ny,
            levels,
            t0,
            nt,
            cells,
        }
    }

    fn get(&self, t: usize, l: usize, x: usize, y: usize) -> Option<Cell> {
        self.cells[((t * self.levels.len() + l) * self.ny + y) * self.nx + x]
    }

    /// The forecast at a point, height and time: None where not held, or outside the grid or its hours.
    pub fn at(&self, p: Sd, alt: f64, t_ms: i64) -> Option<Cell> {
        if self.levels.is_empty() {
            return None;
        }
        let x = ((p.s - self.s0) / self.cell).round();
        let y = ((p.d - self.d0) / self.cell).round();
        if x < 0.0 || y < 0.0 || x >= self.nx as f64 || y >= self.ny as f64 {
            return None;
        }
        let t = ((t_ms - self.t0) as f64 / HOUR_MS as f64).round();
        if t < 0.0 || t >= self.nt as f64 {
            return None;
        }
        let (x, y, t) = (x as usize, y as usize, t as usize);
        let above = self.levels.partition_point(|&l| l < alt).min(self.levels.len() - 1);
        let below = if self.levels[above] > alt && above > 0 { above - 1 } else { above };
        let a = self.get(t, below, x, y)?;
        let b = self.get(t, above, x, y)?;
        let worse = |p: f32, q: f32| if p.is_nan() { q } else if q.is_nan() { p } else { p.max(q) };
        Some(Cell {
            ice: a.ice.max(b.ice),
            turb: a.turb.max(b.turb),
            wind: a.wind.max(b.wind),
            gust: worse(a.gust, b.gust),
            precip: a.precip.max(b.precip),
        })
    }
}
