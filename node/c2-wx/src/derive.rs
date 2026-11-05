//! What no open source gives worldwide, worked out from a model's own fields (WEATHER_PLAN.md, decision 4):
//! icing potential, clear-air turbulence (as EDR) and thunderstorm risk, and the freezing level. Each is labelled
//! *derived* wherever it is shown; WAFS replaces the first two when an account is given.
//!
//! Run on a whole box before it is cut into tiles, so the horizontal derivatives at a tile's edge use the
//! neighbours beyond it.

use crate::tile::Tile;

const EARTH_R: f64 = 6_371_000.0;
const ZERO_C: f32 = 273.15;

/// Adds `frz`, `ice`, `edr` and `ts` to a tile from the fields it has, and `cc` where the model gives no cloud on its
/// levels; any it can't work out are left out.
pub fn derive(t: &mut Tile) {
    cloud_from_humidity(t);
    freezing_level(t);
    icing(t);
    turbulence(t);
    thunderstorms(t);
}

/// The relative humidity, by pressure level, at which cloud starts to form in a model grid box (Sundqvist's scheme):
/// fitted to GFS's own cloud on its levels over Europe and North Africa, 2026-11-05, where the derived cloud found
/// 78–92 % of GFS's broken or overcast (55 % at 500–600 hPa) and almost never put cloud where GFS had none. Between
/// levels, straight; outside them, the nearest. The browser has the same table for tiles from before it.
pub const CLOUD_RH: &[(u16, f32)] = &[(1000, 0.98), (925, 0.95), (850, 0.93), (700, 0.89), (600, 0.87), (500, 0.91), (400, 0.93), (300, 0.90), (250, 0.90), (200, 0.91)];

/// The critical humidity at a pressure level, 0–1.
pub fn cloud_rh_at(hpa: u16) -> f32 {
    let p = f32::from(hpa);
    let (first, last) = (CLOUD_RH[0], CLOUD_RH[CLOUD_RH.len() - 1]);
    if p >= f32::from(first.0) {
        return first.1;
    }
    if p <= f32::from(last.0) {
        return last.1;
    }
    for w in CLOUD_RH.windows(2) {
        let ((p0, r0), (p1, r1)) = ((f32::from(w[0].0), w[0].1), (f32::from(w[1].0), w[1].1));
        if p <= p0 && p >= p1 {
            return r0 + (r1 - r0) * (p0 - p) / (p0 - p1);
        }
    }
    last.1
}

/// Cloud cover, %, from relative humidity, %: none up to the critical humidity, then 1 − √((1 − RH) / (1 − RHc)).
pub fn cloud_of_rh(rh: f32, critical: f32) -> f32 {
    if !rh.is_finite() {
        return f32::NAN;
    }
    let r = (rh / 100.0).min(1.0);
    if r <= critical {
        return 0.0;
    }
    100.0 * (1.0 - ((1.0 - r) / (1.0 - critical)).max(0.0).sqrt())
}

/// Cloud on the levels from humidity, for a model that gives none there (ECMWF's open data has only total, low,
/// middle and high cover): without it, clouds at a height drew nothing for that model.
fn cloud_from_humidity(t: &mut Tile) {
    if t.field("cc").is_some_and(|f| f.values.iter().any(|v| v.is_finite())) {
        return;
    }
    let Some(rh) = t.field("rh").cloned() else {
        return;
    };
    let plane = t.nlat * t.nlon;
    let nlev = t.levels.len();
    let critical: Vec<f32> = t.levels.iter().map(|&p| cloud_rh_at(p)).collect();
    let values = rh.values.iter().enumerate().map(|(k, &r)| cloud_of_rh(r, critical[(k / plane) % nlev])).collect();
    t.field_mut("cc").values = values;
}

/// The height of the 0 °C isotherm, metres above sea level: the first crossing from above freezing, going up.
/// At or below freezing at the lowest level, the lowest level's height.
fn freezing_level(t: &mut Tile) {
    let (Some(temp), Some(gh)) = (t.field("t").cloned(), t.field("gh").cloned()) else {
        return;
    };
    let nlev = t.levels.len();
    let mut out = vec![f32::NAN; t.len_of(false)];
    for s in 0..t.steps.len() {
        for i in 0..t.nlat {
            for j in 0..t.nlon {
                let at = |f: &crate::Field, l| t.at(f, s, l, i, j);
                let mut frz = f32::NAN;
                for l in 0..nlev {
                    let (tk, z) = (at(&temp, l), at(&gh, l));
                    if !tk.is_finite() || !z.is_finite() {
                        continue;
                    }
                    if tk <= ZERO_C {
                        frz = if l == 0 {
                            z
                        } else {
                            let (t0, z0) = (at(&temp, l - 1), at(&gh, l - 1));
                            if t0.is_finite() && z0.is_finite() && t0 > tk {
                                z0 + (z - z0) * (t0 - ZERO_C) / (t0 - tk)
                            } else {
                                z
                            }
                        };
                        break;
                    }
                }
                out[t.index(false, s, 0, i, j)] = frz;
            }
        }
    }
    t.field_mut("frz").values = out;
}

/// Icing potential, 0 none, 1 light, 2 moderate, 3 severe: supercooled cloud is likely where the air is between
/// 0 and −20 °C and nearly saturated, worst from −2 to −12 °C, and worse in rising air.
pub fn icing_index(t_k: f32, rh: f32, w_pa_s: f32) -> f32 {
    let c = t_k - ZERO_C;
    if !(c.is_finite() && rh.is_finite()) || !(-20.0..=0.0).contains(&c) || rh < 70.0 {
        return 0.0;
    }
    let wet = ((rh - 70.0) / 25.0).clamp(0.0, 1.0);
    let cold = if c > -2.0 {
        -c / 2.0
    } else if c >= -12.0 {
        1.0
    } else {
        (c + 20.0) / 8.0
    };
    let lift = if w_pa_s.is_finite() && w_pa_s < -0.3 { 0.25 } else { 0.0 };
    let p = (wet * cold + lift).min(1.0);
    match p {
        p if p < 0.2 => 0.0,
        p if p < 0.5 => 1.0,
        p if p < 0.8 => 2.0,
        _ => 3.0,
    }
}

fn icing(t: &mut Tile) {
    let (Some(temp), Some(rh)) = (t.field("t").cloned(), t.field("rh").cloned()) else {
        return;
    };
    let w = t.field("w").cloned();
    let values = temp
        .values
        .iter()
        .zip(&rh.values)
        .enumerate()
        .map(|(k, (&tk, &r))| {
            if !tk.is_finite() || !r.is_finite() {
                return f32::NAN;
            }
            icing_index(tk, r, w.as_ref().map_or(f32::NAN, |w| w.values[k]))
        })
        .collect();
    t.field_mut("ice").values = values;
}

/// EDR (m^2/3 s⁻¹, the unit GTG, WAFS and ForeFlight grade turbulence in) from Ellrod's index in 1e-7 s⁻², on a
/// power curve through the thresholds forecasters use with it: 4 light (EDR 0.15), 8 moderate (about 0.25; GTG's
/// 0.22), 12 severe (0.34). The browser has the same curve for tiles from before it (`wxFields.ts`).
pub fn edr_of_index(ti: f64) -> f64 {
    if !ti.is_finite() {
        return f64::NAN;
    }
    if ti <= 0.0 {
        return 0.0;
    }
    0.15 * (ti / 4.0).powf(0.745)
}

/// Ellrod's index read on a grid coarser than 0.25°, put on the 0.25° grid's scale: deformation differenced over a
/// wider spacing is smoother, so the same jet reads weaker (on the 1° world grid, 0.74–0.78 of the 0.25° grid's at
/// the 90th and 99th percentiles, measured over Europe on the same GFS run, 2026-11-05). Its thresholds are the
/// 0.25° grid's, so without this the two grids disagreed where they met.
fn coarse_grid_factor(dlat: f64) -> f64 {
    (dlat / 0.25).max(1.0).powf(0.19)
}

/// Clear-air turbulence as EDR, from Ellrod's first index, TI1 = vertical wind shear × deformation: what
/// ForeFlight's global layer is too (CAT from the model, no mountain wave). Over the US, GTG replaces it.
fn turbulence(t: &mut Tile) {
    let (Some(u), Some(v), Some(gh)) = (t.field("u").cloned(), t.field("v").cloned(), t.field("gh").cloned()) else {
        return;
    };
    let nlev = t.levels.len();
    if nlev < 2 || t.nlat < 2 || t.nlon < 2 {
        return;
    }
    let dy = EARTH_R * t.dlat.to_radians();
    let grid = coarse_grid_factor(t.dlat);
    let mut out = vec![f32::NAN; t.len_of(true)];
    for s in 0..t.steps.len() {
        for l in 0..nlev {
            // The shear over the layer above (the top level: the layer below).
            let (la, lb) = if l + 1 < nlev { (l, l + 1) } else { (l - 1, l) };
            for i in 0..t.nlat {
                let lat = t.lat0 + t.dlat * i as f64;
                let dx = (EARTH_R * lat.to_radians().cos() * t.dlon.to_radians()).max(1.0);
                for j in 0..t.nlon {
                    let g = |f: &crate::Field, l, i, j| t.at(f, s, l, i, j) as f64;
                    let dz = g(&gh, lb, i, j) - g(&gh, la, i, j);
                    let du = g(&u, lb, i, j) - g(&u, la, i, j);
                    let dv = g(&v, lb, i, j) - g(&v, la, i, j);
                    let vws = du.hypot(dv) / dz.abs().max(1.0);
                    // Centred differences inside, one-sided at the edges.
                    let (i0, i1) = (i.saturating_sub(1), (i + 1).min(t.nlat - 1));
                    let (j0, j1) = (j.saturating_sub(1), (j + 1).min(t.nlon - 1));
                    let ddx = |f: &crate::Field| (g(f, l, i, j1) - g(f, l, i, j0)) / (dx * (j1 - j0) as f64);
                    let ddy = |f: &crate::Field| (g(f, l, i1, j) - g(f, l, i0, j)) / (dy * (i1 - i0) as f64);
                    let stretch = ddx(&u) - ddy(&v);
                    let shear = ddx(&v) + ddy(&u);
                    let edr = edr_of_index(grid * vws * stretch.hypot(shear) * 1e7);
                    out[t.index(true, s, l, i, j)] = edr as f32;
                }
            }
        }
    }
    t.field_mut("edr").values = out;
}

/// Thunderstorm risk, 0 none to 3 high: the energy for convection (CAPE), lowered a class where the model makes no
/// rain to set it off.
pub fn thunderstorm_index(cape: f32, prate_mm_h: f32) -> f32 {
    if !cape.is_finite() {
        return f32::NAN;
    }
    let class = match cape {
        c if c < 300.0 => 0.0,
        c if c < 1000.0 => 1.0,
        c if c < 2500.0 => 2.0,
        _ => 3.0,
    };
    if prate_mm_h.is_finite() && prate_mm_h >= 0.5 { class } else { (class - 1.0f32).max(0.0) }
}

fn thunderstorms(t: &mut Tile) {
    let Some(cape) = t.field("cape").cloned() else {
        return;
    };
    let prate = t.field("prate").cloned();
    let values = cape
        .values
        .iter()
        .enumerate()
        .map(|(k, &c)| thunderstorm_index(c, prate.as_ref().map_or(f32::NAN, |p| p.values[k])))
        .collect();
    t.field_mut("ts").values = values;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(temps: [f32; 3], heights: [f32; 3]) -> Tile {
        let mut t = Tile::new("GFS", 0, (30.0, -10.0), (0.25, 0.25), (3, 3), vec![0], vec![1000, 850, 500]);
        for l in 0..3 {
            for i in 0..3 {
                for j in 0..3 {
                    let k = t.index(true, 0, l, i, j);
                    t.field_mut("t").values[k] = temps[l];
                    t.field_mut("gh").values[k] = heights[l];
                    t.field_mut("rh").values[k] = 95.0;
                    t.field_mut("u").values[k] = 0.0;
                    t.field_mut("v").values[k] = 0.0;
                }
            }
        }
        t
    }

    #[test]
    fn the_freezing_level_is_where_the_column_crosses_zero() {
        // +10 °C at 100 m, −10 °C at 1,500 m: zero half way, at 800 m.
        let mut t = column([283.15, 263.15, 243.15], [100.0, 1500.0, 5500.0]);
        derive(&mut t);
        let frz = t.field("frz").unwrap().values[4];
        assert!((frz - 800.0).abs() < 0.5, "{frz}");
        // Freezing at the lowest level: the lowest level's height.
        let mut t = column([270.0, 263.15, 243.15], [100.0, 1500.0, 5500.0]);
        derive(&mut t);
        assert_eq!(t.field("frz").unwrap().values[4], 100.0);
    }

    #[test]
    fn cloud_forms_past_the_critical_humidity_where_the_model_gives_none() {
        assert_eq!(cloud_of_rh(85.0, 0.9), 0.0);
        assert_eq!(cloud_of_rh(100.0, 0.9), 100.0);
        assert!((cloud_of_rh(97.5, 0.9) - 50.0).abs() < 0.01, "a quarter of the way in humidity, half the cover");
        assert!((cloud_rh_at(650) - 0.88).abs() < 1e-6 && cloud_rh_at(1013) == 0.98 && cloud_rh_at(100) == 0.91);
        // A tile with humidity and no cloud gets cloud on each level by its own critical humidity.
        let mut t = column([280.0, 270.0, 250.0], [100.0, 1500.0, 5500.0]);
        t.fields.retain(|f| f.name != "cc");
        for k in 0..t.field("rh").unwrap().values.len() {
            t.field_mut("rh").values[k] = 96.0;
        }
        derive(&mut t);
        let cc = &t.field("cc").unwrap().values;
        let plane = t.nlat * t.nlon;
        for (l, &p) in t.levels.clone().iter().enumerate() {
            assert!((cc[l * plane] - cloud_of_rh(96.0, cloud_rh_at(p))).abs() < 1e-4, "level {p}");
        }
    }

    #[test]
    fn icing_is_in_cold_cloud_only() {
        assert_eq!(icing_index(268.15, 98.0, 0.0), 3.0, "−5 °C, saturated");
        assert_eq!(icing_index(268.15, 60.0, 0.0), 0.0, "too dry");
        assert_eq!(icing_index(278.15, 98.0, 0.0), 0.0, "above freezing");
        assert_eq!(icing_index(243.15, 98.0, 0.0), 0.0, "−30 °C: ice crystals, not supercooled water");
        assert!(icing_index(256.15, 90.0, 0.0) < icing_index(256.15, 90.0, -1.0), "worse in rising air");
    }

    #[test]
    fn a_coarser_grid_is_read_on_the_fine_grids_scale() {
        assert_eq!(coarse_grid_factor(0.25), 1.0);
        assert_eq!(coarse_grid_factor(0.1), 1.0, "finer grids as they are");
        let world = coarse_grid_factor(1.0);
        assert!((1.28..1.36).contains(&world), "{world}: the 1° grid's index read 0.74–0.78 of the 0.25° grid's");
    }

    #[test]
    fn a_jet_with_shear_and_deformation_reads_as_turbulence() {
        let mut t = column([280.0, 270.0, 250.0], [100.0, 1500.0, 5500.0]);
        // Wind rising 30 m/s over the 4 km above 850 hPa, and stretching east to west across the box.
        for i in 0..3 {
            for j in 0..3 {
                for l in 0..3 {
                    let k = t.index(true, 0, l, i, j);
                    t.field_mut("u").values[k] = [5.0, 10.0, 40.0][l] + 3.0 * j as f32;
                }
            }
        }
        derive(&mut t);
        let at850 = t.field("edr").unwrap().values[t.index(true, 0, 1, 1, 1)];
        // VWS 30 / 4000 = 7.5e-3; stretching 3 m/s per 0.25° of longitude at 30° N (≈24.1 km) ≈ 1.25e-4.
        let expected = 7.5e-3 * (3.0 / (EARTH_R * 30.0f64.to_radians().cos() * 0.25f64.to_radians())) * 1e7;
        let lat_row = 30.25f64; // row 1 is at 30.25°
        let expected_row = 7.5e-3 * (3.0 / (EARTH_R * lat_row.to_radians().cos() * 0.25f64.to_radians())) * 1e7;
        assert!((at850 as f64 - edr_of_index(expected_row)).abs() < 0.002, "{at850} vs {expected_row} ({expected})");
        // Calm air: none.
        let mut calm = column([280.0, 270.0, 250.0], [100.0, 1500.0, 5500.0]);
        derive(&mut calm);
        assert!(calm.field("edr").unwrap().values.iter().all(|&v| v.abs() < 1e-6));
    }

    #[test]
    fn edr_meets_the_thresholds_forecasters_use() {
        assert!((edr_of_index(4.0) - 0.15).abs() < 1e-9);
        assert!((edr_of_index(12.0) - 0.34).abs() < 0.005, "{}", edr_of_index(12.0));
        assert!((0.22..0.26).contains(&edr_of_index(8.0)));
        assert_eq!(edr_of_index(0.0), 0.0);
    }

    #[test]
    fn thunderstorms_need_energy_and_something_to_set_them_off() {
        assert_eq!(thunderstorm_index(3000.0, 2.0), 3.0);
        assert_eq!(thunderstorm_index(3000.0, 0.0), 2.0);
        assert_eq!(thunderstorm_index(100.0, 5.0), 0.0);
        assert!(thunderstorm_index(f32::NAN, 1.0).is_nan());
    }
}
