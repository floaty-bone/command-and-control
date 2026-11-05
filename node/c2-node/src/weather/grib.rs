//! GRIB2 in, numbers on our lattice out. Every packing the models use (GFS's filter: simple; GFS's full files:
//! complex with spatial differencing; ECMWF: CCSDS) is the `grib` crate's; this only identifies each field and
//! puts its values where they belong on a box of the 0.25° (or 1°) lattice.

use grib::LatLons;

/// A box of the lattice: points from (lat0, lon0) north and east, every `step` degrees, edges included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub lat0: f64,
    pub lon0: f64,
    pub step: f64,
    pub nlat: usize,
    pub nlon: usize,
}

impl Grid {
    /// The box from (south, west) to (north, east), on a lattice of `step`.
    pub fn spanning(south: f64, west: f64, north: f64, east: f64, step: f64) -> Grid {
        Grid {
            lat0: south,
            lon0: west,
            step,
            nlat: ((north - south) / step).round() as usize + 1,
            nlon: ((east - west) / step).round() as usize + 1,
        }
    }

    pub fn len(&self) -> usize {
        self.nlat * self.nlon
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn north(&self) -> f64 {
        self.lat0 + self.step * (self.nlat - 1) as f64
    }

    pub fn east(&self) -> f64 {
        self.lon0 + self.step * (self.nlon - 1) as f64
    }

    /// Where a point of a model's grid falls in the box, if it does, to within a hundredth of a step.
    /// The grid point nearest a point, if it is within half a step of the grid.
    pub fn nearest(&self, lat: f64, lon: f64) -> Option<usize> {
        let i = ((lat - self.lat0) / self.step).round();
        let lon = self.lon0 + (lon - self.lon0).rem_euclid(360.0);
        let j = ((lon - self.lon0) / self.step).round();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nlat && (j as usize) < self.nlon).then(|| i as usize * self.nlon + j as usize)
    }

    pub fn index_of(&self, lat: f64, lon: f64) -> Option<usize> {
        let fi = (lat - self.lat0) / self.step;
        let mut dl = lon - self.lon0;
        dl = (dl + 360.0 * 2.0).rem_euclid(360.0);
        let fj = dl / self.step;
        let (i, j) = (fi.round(), fj.round());
        if (fi - i).abs() > 0.01 || (fj - j).abs() > 0.01 || i < 0.0 || j < 0.0 {
            return None;
        }
        let (i, j) = (i as usize, j as usize);
        (i < self.nlat && j < self.nlon).then_some(i * self.nlon + j)
    }
}

/// One field of a GRIB2 message: what it is, and its values on the box (NaN where the message has none).
#[derive(Debug, Clone)]
pub struct Message {
    pub discipline: u8,
    pub category: u8,
    pub number: u8,
    /// The first fixed surface: its type (100 isobaric, 103 height above ground, 1 the ground) and value in the
    /// surface's unit (Pa for isobaric, m for heights).
    pub surface: u8,
    pub surface_value: f64,
    /// The product template: 0 a value at a time, 8 an average or a maximum over a period.
    pub template: u16,
    pub values: Vec<f32>,
}

/// Every field in `bytes` placed on `grid`. A message whose packing can't be read fails the whole answer, saying
/// which template, so a model changing its packing is seen at once rather than as a missing field.
pub fn decode(bytes: &[u8], grid: &Grid) -> Result<Vec<Message>, String> {
    decode_on(bytes, grid, false)
}

/// The same for a grid that isn't ours (HRRR's and RTMA's Lambert, 3 and 2.5 km): each point goes to the nearest
/// point of `grid`, and each takes the mean of those that land on it, so a lattice coarser than the grid reads its
/// cells' average and none is left between points.
pub fn decode_nearest(bytes: &[u8], grid: &Grid) -> Result<Vec<Message>, String> {
    decode_on(bytes, grid, true)
}

fn decode_on(bytes: &[u8], grid: &Grid, nearest: bool) -> Result<Vec<Message>, String> {
    let grib = grib::from_bytes(bytes).map_err(|e| format!("not GRIB2: {e}"))?;
    let mut out = Vec::new();
    for (_, sub) in grib.iter() {
        let prod = sub.prod_def();
        let (Some(category), Some(number)) = (prod.parameter_category(), prod.parameter_number()) else {
            continue;
        };
        let Some((first, _)) = prod.fixed_surfaces() else {
            continue;
        };
        let template = prod.prod_tmpl_num();
        let discipline = sub.indicator().discipline;
        let repr = sub.repr_def().repr_tmpl_num();
        let latlons = sub
            .latlons()
            .map_err(|e| format!("grid of {category}.{number}: {e}"))?;
        let decoder = grib::Grib2SubmessageDecoder::from(sub)
            .map_err(|e| format!("packing 5.{repr} of {category}.{number}: {e}"))?;
        let values = decoder
            .dispatch()
            .map_err(|e| format!("packing 5.{repr} of {category}.{number}: {e}"))?;
        let mut placed = vec![f32::NAN; grid.len()];
        if nearest {
            let mut sum = vec![0.0f64; grid.len()];
            let mut count = vec![0u32; grid.len()];
            for ((lat, lon), v) in latlons.zip(values) {
                if !v.is_finite() {
                    continue;
                }
                if let Some(k) = grid.nearest(lat as f64, lon as f64) {
                    sum[k] += f64::from(v);
                    count[k] += 1;
                }
            }
            for ((p, s), &n) in placed.iter_mut().zip(&sum).zip(&count) {
                if n > 0 {
                    *p = (s / f64::from(n)) as f32;
                }
            }
        } else {
            for ((lat, lon), v) in latlons.zip(values) {
                if let Some(k) = grid.index_of(lat as f64, lon as f64) {
                    placed[k] = v;
                }
            }
        }
        out.push(Message {
            discipline,
            category,
            number,
            surface: first.surface_type,
            surface_value: first.value(),
            template,
            values: placed,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/weather/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn find<'a>(m: &'a [Message], cat: u8, num: u8, surface: u8, value: f64) -> &'a Message {
        m.iter()
            .find(|x| x.category == cat && x.number == num && x.surface == surface && (x.surface_value - value).abs() < 1e-6)
            .unwrap_or_else(|| panic!("no {cat}.{num} at {surface}/{value}"))
    }

    /// Values checked against ECMWF's own reader (eccodes 2.50, `tests/fixtures/weather/reference.txt`).
    #[test]
    fn a_gfs_answer_decodes_to_the_values_eccodes_reads() {
        let grid = Grid::spanning(30.0, -9.0, 32.0, -7.0, 0.25);
        let m = decode(&fixture("gfs-f006.grib2"), &grid).unwrap();
        let at = |m: &Message, lat: f64, lon: f64| m.values[grid.index_of(lat, lon).unwrap()] as f64;
        let close = |a: f64, b: f64, tol: f64| assert!((a - b).abs() <= tol, "{a} vs {b}");
        close(at(find(&m, 2, 2, 100, 85000.0), 31.0, -8.0), 0.1386, 1e-3);
        close(at(find(&m, 2, 3, 100, 50000.0), 30.25, -7.5), 10.4466, 1e-3);
        close(at(find(&m, 0, 0, 100, 70000.0), 31.0, -8.0), 274.824, 1e-2);
        close(at(find(&m, 3, 5, 100, 50000.0), 30.25, -7.5), 5757.34, 0.05);
        close(at(find(&m, 1, 1, 100, 50000.0), 30.25, -7.5), 92.9, 0.05);
        close(at(find(&m, 19, 0, 1, 0.0), 31.0, -8.0), 24135.018, 1.0);
        close(at(find(&m, 3, 1, 101, 0.0), 31.0, -8.0), 101828.86, 1.0);
        close(at(find(&m, 3, 5, 1, 0.0), 31.0, -8.0), 2185.82, 0.1);
        close(at(find(&m, 2, 2, 103, 10.0), 30.25, -7.5), 1.3212, 1e-3);
        close(at(find(&m, 3, 5, 215, 0.0), 30.25, -7.5), 8951.10, 0.5);
        // Every point of the box is filled.
        assert!(find(&m, 2, 2, 100, 85000.0).values.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn an_ecmwf_field_decodes_from_ccsds_and_crops_to_the_box() {
        let grid = Grid::spanning(30.0, -10.0, 35.0, -5.0, 0.25);
        let m = decode(&fixture("ecmwf-2t-6h.grib2"), &grid).unwrap();
        assert_eq!(m.len(), 1);
        let t2 = &m[0];
        assert_eq!((t2.category, t2.number, t2.surface), (0, 0, 103));
        let at = |lat: f64, lon: f64| t2.values[grid.index_of(lat, lon).unwrap()] as f64;
        assert!((at(31.0, -8.0) - 278.3478).abs() < 0.01);
        assert!((at(30.25, -7.5) - 283.0978).abs() < 0.01);
        assert!(t2.values.iter().all(|v| v.is_finite()));
    }

    /// What a GRIB2 file holds: `C2_GRIB_PROBE=<file> cargo test -p c2-node --lib grib_probe -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn grib_probe() {
        let bytes = std::fs::read(std::env::var("C2_GRIB_PROBE").unwrap()).unwrap();
        let g = grib::from_bytes(&bytes[..]).unwrap();
        for (_, sub) in g.iter() {
            let p = sub.prod_def();
            let s = p.fixed_surfaces().map(|(a, _)| (a.surface_type, a.value()));
            println!("{}.{}.{} surface {:?} template {} grid {}", sub.indicator().discipline, p.parameter_category().unwrap_or(0), p.parameter_number().unwrap_or(0), s, p.prod_tmpl_num(), sub.grid_def().grid_tmpl_num());
        }
    }

    #[test]
    fn a_box_finds_its_points_on_either_longitude_convention() {
        let g = Grid::spanning(30.0, -10.0, 35.0, -5.0, 0.25);
        assert_eq!(g.index_of(30.0, -10.0), Some(0));
        assert_eq!(g.index_of(30.0, 350.0), Some(0));
        assert_eq!(g.index_of(35.0, 355.0), Some(g.len() - 1));
        assert_eq!(g.index_of(30.1, -10.0), None);
        assert_eq!(g.index_of(29.75, -10.0), None);
        assert_eq!(g.index_of(30.0, -4.75), None);
    }
}
