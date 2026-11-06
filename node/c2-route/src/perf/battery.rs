//! A lithium-ion pack as a one-RC Thevenin model: open-circuit voltage against charge, a series resistance and
//! one RC pair, both resistance and capacity worse in the cold. The current for a power demand is solved from the
//! terminal voltage, so a cold or nearly empty pack sags, draws more current and runs down faster.

use super::figures::Figures;
use super::{Refused, State, refuse};

#[derive(Debug, Clone)]
pub struct Battery {
    pub cells: f64,
    pub capacity_ah: f64,
    /// Per cell: (state of charge, open-circuit volts), rising.
    pub ocv: Vec<(f64, f64)>,
    pub r0_ohm: f64,
    pub r1_ohm: f64,
    pub c1_f: f64,
    pub resistance_0c: f64,
    pub resistance_m10c: f64,
    pub capacity_0c: f64,
    pub capacity_m10c: f64,
    pub cutoff_cell_v: f64,
    pub soc_max: f64,
    pub soc_min: f64,
    pub temp_min_c: f64,
    pub temp_max_c: f64,
    pub discharge_max_c: f64,
    pub pack_temp_rise_c: f64,
}

/// Linear between (−10, m10), (0, zero) and (25, 1), held beyond.
fn by_temp(t: f64, m10: f64, zero: f64) -> f64 {
    if t >= 25.0 {
        1.0
    } else if t >= 0.0 {
        zero + (1.0 - zero) * t / 25.0
    } else if t >= -10.0 {
        m10 + (zero - m10) * (t + 10.0) / 10.0
    } else {
        m10
    }
}

impl Battery {
    pub fn from(f: &Figures) -> Result<Battery, String> {
        let n = |k: &str| f.num(k);
        let soc = f.list("battery.ocv_soc")?;
        let v = f.list("battery.ocv_v")?;
        if soc.len() != v.len() || soc.len() < 2 || soc.windows(2).any(|w| w[1] <= w[0]) {
            return Err(format!("{}: battery.ocv_soc and ocv_v must be the same length, rising", f.vehicle));
        }
        Ok(Battery {
            cells: n("battery.cells")?,
            capacity_ah: n("battery.capacity_ah")?,
            ocv: soc.into_iter().zip(v).collect(),
            r0_ohm: n("battery.r0_mohm")? / 1000.0,
            r1_ohm: n("battery.r1_mohm")? / 1000.0,
            c1_f: n("battery.c1_f")?,
            resistance_0c: n("battery.resistance_0c")?,
            resistance_m10c: n("battery.resistance_m10c")?,
            capacity_0c: n("battery.capacity_0c")?,
            capacity_m10c: n("battery.capacity_m10c")?,
            cutoff_cell_v: n("battery.cutoff_cell_v")?,
            soc_max: n("battery.soc_max")?,
            soc_min: n("battery.soc_min")?,
            temp_min_c: n("battery.temp_min_c")?,
            temp_max_c: n("battery.temp_max_c")?,
            discharge_max_c: n("battery.discharge_max_c")?,
            pack_temp_rise_c: n("battery.pack_temp_rise_c")?,
        })
    }

    /// Open-circuit volts per cell at a state of charge.
    pub fn ocv_cell(&self, soc: f64) -> f64 {
        let t = &self.ocv;
        if soc <= t[0].0 {
            return t[0].1;
        }
        let i = t.iter().position(|p| p.0 >= soc).unwrap_or(t.len() - 1).max(1);
        let (a, b) = (t[i - 1], t[i]);
        a.1 + (b.1 - a.1) * ((soc - a.0) / (b.0 - a.0)).min(1.0)
    }

    fn pack_temp(&self, ambient_c: f64) -> f64 {
        ambient_c + self.pack_temp_rise_c
    }

    pub fn capacity_at(&self, pack_c: f64) -> f64 {
        self.capacity_ah * by_temp(pack_c, self.capacity_m10c, self.capacity_0c)
    }

    fn resistance_factor(&self, pack_c: f64) -> f64 {
        by_temp(pack_c, self.resistance_m10c, self.resistance_0c)
    }

    /// Usable energy (Wh) between the floor of the window and `soc`, with the pack at `pack_c`.
    pub fn energy_wh(&self, soc: f64, pack_c: f64) -> f64 {
        if soc <= self.soc_min {
            return 0.0;
        }
        let steps = 50;
        let ds = (soc - self.soc_min) / steps as f64;
        let mean: f64 = (0..steps).map(|i| self.ocv_cell(self.soc_min + (i as f64 + 0.5) * ds)).sum::<f64>() / steps as f64;
        mean * self.cells * self.capacity_at(pack_c) * (soc - self.soc_min)
    }

    /// The current that delivers `power` at the terminals, and the open-circuit volts it is drawn against.
    fn current(&self, s: &State, power: f64, ambient_c: f64) -> Result<(f64, f64), Refused> {
        let pack = self.pack_temp(ambient_c);
        let r0 = self.r0_ohm * self.resistance_factor(pack);
        let ocv = self.ocv_cell(s.soc) * self.cells - s.v_rc;
        let disc = ocv * ocv - 4.0 * r0 * power;
        if disc < 0.0 {
            return refuse("power", format!("The pack can't give {power:.0} W at {pack:.0} °C"));
        }
        Ok(((ocv - disc.sqrt()) / (2.0 * r0), ocv + s.v_rc))
    }

    /// The power drawn from the cells' chemistry (terminal power and the losses inside the pack) for `power` at
    /// the terminals, W.
    pub fn chemical_w(&self, s: &State, power: f64, ambient_c: f64) -> Option<f64> {
        let (i, ocv) = self.current(s, power, ambient_c).ok()?;
        Some(ocv * i)
    }

    /// The share of the usable window `power` (W) at the terminals takes a second, in steady flight: the RC pair
    /// charged to its steady sag. A demand past what the pack can give is taken at its open-circuit voltage.
    pub fn share_per_s(&self, s: &State, power: f64, ambient_c: f64) -> f64 {
        let pack = self.pack_temp(ambient_c);
        let r1 = self.r1_ohm * self.resistance_factor(pack);
        let mut at = State { v_rc: 0.0, ..*s };
        let mut i = power / (self.ocv_cell(s.soc) * self.cells).max(1e-9);
        for _ in 0..3 {
            match self.current(&at, power, ambient_c) {
                Ok((now, _)) => i = now,
                Err(_) => break,
            }
            at.v_rc = i * r1;
        }
        i / (3600.0 * self.capacity_at(pack)) / (self.soc_max - self.soc_min).max(1e-9)
    }

    /// Draw `power` (W) at the terminals for `dt` seconds in air at `ambient_c`: the energy taken from the cells,
    /// Wh. Refused at the pack's temperature limits, past its C-rate, below its cut-off under load or at the floor
    /// of its window.
    pub fn draw(&self, s: &mut State, power: f64, dt: f64, ambient_c: f64) -> Result<f64, Refused> {
        let pack = self.pack_temp(ambient_c);
        if pack < self.temp_min_c || pack > self.temp_max_c {
            return refuse(
                "temperature",
                format!("Pack at {pack:.0} °C is outside {:.0} to {:.0} °C", self.temp_min_c, self.temp_max_c),
            );
        }
        let (i, ocv) = self.current(s, power, ambient_c)?;
        if i > self.discharge_max_c * self.capacity_ah {
            return refuse("power", format!("Draws {i:.0} A, past the pack's {:.0}C", self.discharge_max_c));
        }
        let r0 = self.r0_ohm * self.resistance_factor(pack);
        let r1 = self.r1_ohm * self.resistance_factor(pack);
        let terminal = ocv - s.v_rc - i * r0;
        if terminal / self.cells < self.cutoff_cell_v {
            return refuse(
                "energy",
                format!("Cells sag to {:.2} V under load, below the {:.2} V cut-off", terminal / self.cells, self.cutoff_cell_v),
            );
        }
        s.soc -= i * dt / (3600.0 * self.capacity_at(pack));
        let tau = r1 * self.c1_f;
        s.v_rc = i * r1 + (s.v_rc - i * r1) * (-dt / tau).exp();
        if s.soc < self.soc_min {
            return refuse("energy", "The pack is at the floor of its window");
        }
        Ok(ocv * i * dt / 3600.0)
    }
}
