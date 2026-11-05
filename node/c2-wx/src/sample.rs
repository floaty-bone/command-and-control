//! Reading a value anywhere in four dimensions: bilinear between grid points, linear in height between pressure
//! levels (by each level's geopotential height at that point, not a standard atmosphere), linear in time between
//! forecast steps.

use crate::tile::{Field, Tile};

/// The tiles a node holds, of any model, run and block of hours.
#[derive(Debug, Default, Clone)]
pub struct Tiles {
    tiles: Vec<Tile>,
}

/// Every field of one model at one point and time.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub model: String,
    pub run_ms: i64,
    pub values: Vec<(String, f64)>,
}

impl Sample {
    pub fn get(&self, name: &str) -> Option<f64> {
        self.values.iter().find(|(n, _)| n == name).map(|v| v.1)
    }
}

/// Where in time a sample falls: two steps and how far between them.
struct When<'a> {
    a: (&'a Tile, usize),
    b: (&'a Tile, usize),
    frac: f64,
}

impl Tiles {
    pub fn new() -> Tiles {
        Tiles::default()
    }

    pub fn add(&mut self, tile: Tile) {
        self.tiles.push(tile);
    }

    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tile> {
        self.tiles.iter()
    }

    /// The models held, by name.
    pub fn models(&self) -> Vec<String> {
        let mut m: Vec<String> = self.tiles.iter().map(|t| t.model.clone()).collect();
        m.sort();
        m.dedup();
        m
    }

    /// The forecast hours held at a point by the latest run of a model, with that run.
    fn steps_at(&self, model: &str, lat: f64, lon: f64) -> Option<(i64, Vec<(f64, &Tile, usize)>)> {
        let here: Vec<&Tile> = self.tiles.iter().filter(|t| t.model == model && t.covers(lat, lon)).collect();
        let run = here.iter().map(|t| t.run_ms).max()?;
        let mut steps: Vec<(f64, &Tile, usize)> = here
            .into_iter()
            .filter(|t| t.run_ms == run)
            .flat_map(|t| t.steps.iter().enumerate().map(move |(k, &h)| (h as f64, t, k)))
            .collect();
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        steps.dedup_by(|a, b| a.0 == b.0);
        Some((run, steps))
    }

    fn when(&self, model: &str, lat: f64, lon: f64, time_ms: i64) -> Option<(i64, When<'_>)> {
        let (run, steps) = self.steps_at(model, lat, lon)?;
        let h = (time_ms - run) as f64 / 3_600_000.0;
        let k = steps.iter().position(|s| s.0 >= h - 1e-9)?;
        if k == 0 {
            // Before the run's first step: only at it.
            return ((steps[0].0 - h).abs() < 1e-6).then(|| {
                let a = (steps[0].1, steps[0].2);
                (run, When { a, b: a, frac: 0.0 })
            });
        }
        let (h0, t0, k0) = steps[k - 1];
        let (h1, t1, k1) = steps[k];
        let frac = if h1 > h0 { (h - h0) / (h1 - h0) } else { 0.0 };
        Some((run, When { a: (t0, k0), b: (t1, k1), frac }))
    }

    /// One field of a model at a point (altitude in metres above mean sea level) and time; None where nothing held
    /// covers it.
    pub fn value(&self, model: &str, field: &str, lat: f64, lon: f64, alt_m: f64, time_ms: i64) -> Option<f64> {
        let (_, w) = self.when(model, lat, lon, time_ms)?;
        let a = at_step(w.a.0, w.a.1, field, lat, lon, alt_m)?;
        if w.frac == 0.0 {
            return Some(a);
        }
        let b = at_step(w.b.0, w.b.1, field, lat, lon, alt_m)?;
        Some(a + (b - a) * w.frac)
    }

    /// Every field the model has at a point and time.
    pub fn sample(&self, model: &str, lat: f64, lon: f64, alt_m: f64, time_ms: i64) -> Option<Sample> {
        let (run_ms, w) = self.when(model, lat, lon, time_ms)?;
        let values = w
            .a
            .0
            .fields
            .iter()
            .filter_map(|f| {
                let a = at_step(w.a.0, w.a.1, &f.name, lat, lon, alt_m)?;
                let b = if w.frac == 0.0 { a } else { at_step(w.b.0, w.b.1, &f.name, lat, lon, alt_m)? };
                Some((f.name.clone(), a + (b - a) * w.frac))
            })
            .collect();
        Some(Sample { model: model.into(), run_ms, values })
    }
}

/// A field at one step of a tile, in space and height.
fn at_step(t: &Tile, step: usize, name: &str, lat: f64, lon: f64, alt_m: f64) -> Option<f64> {
    let f = t.field(name)?;
    if !f.per_level || t.levels.is_empty() {
        return bilinear(t, f, step, 0, lat, lon);
    }
    let gh = t.field("gh")?;
    let heights: Vec<Option<f64>> = (0..t.levels.len()).map(|l| bilinear(t, gh, step, l, lat, lon)).collect();
    // Levels run from the ground up, so heights rise with the index.
    let known: Vec<(usize, f64)> = heights.iter().enumerate().filter_map(|(l, h)| h.map(|h| (l, h))).collect();
    let &(first, h_first) = known.first()?;
    let &(last, h_last) = known.last()?;
    if alt_m <= h_first {
        return bilinear(t, f, step, first, lat, lon);
    }
    if alt_m >= h_last {
        return bilinear(t, f, step, last, lat, lon);
    }
    let k = known.iter().position(|&(_, h)| h >= alt_m)?;
    let (l0, h0) = known[k - 1];
    let (l1, h1) = known[k];
    let a = bilinear(t, f, step, l0, lat, lon)?;
    let b = bilinear(t, f, step, l1, lat, lon)?;
    let frac = if h1 > h0 { (alt_m - h0) / (h1 - h0) } else { 0.0 };
    Some(a + (b - a) * frac)
}

/// Bilinear between the four grid points round a point; where some are missing, the others weighted as before.
fn bilinear(t: &Tile, f: &Field, step: usize, level: usize, lat: f64, lon: f64) -> Option<f64> {
    if t.nlat < 2 || t.nlon < 2 {
        return None;
    }
    let fi = ((lat - t.lat0) / t.dlat).clamp(0.0, (t.nlat - 1) as f64);
    let fj = ((t.lon_in(lon) - t.lon0) / t.dlon).clamp(0.0, (t.nlon - 1) as f64);
    let i = (fi.floor() as usize).min(t.nlat - 2);
    let j = (fj.floor() as usize).min(t.nlon - 2);
    let (di, dj) = (fi - i as f64, fj - j as f64);
    let corners = [
        (i, j, (1.0 - di) * (1.0 - dj)),
        (i, j + 1, (1.0 - di) * dj),
        (i + 1, j, di * (1.0 - dj)),
        (i + 1, j + 1, di * dj),
    ];
    let (mut sum, mut weight) = (0.0, 0.0);
    let (mut any, mut count) = (0.0, 0);
    for (a, b, w) in corners {
        let v = t.at(f, step, level, a, b);
        if v.is_finite() {
            sum += v as f64 * w;
            weight += w;
            any += v as f64;
            count += 1;
        }
    }
    if weight > 1e-9 {
        Some(sum / weight)
    } else {
        // On a missing point itself: the cell's other corners, evenly.
        (count > 0).then(|| any / count as f64)
    }
}

/// The ground's height at a point from a terrain tile (`TERRAIN`), metres above mean sea level; None outside it.
pub fn ground(t: &Tile, lat: f64, lon: f64) -> Option<f64> {
    if !t.covers(lat, lon) {
        return None;
    }
    bilinear(t, t.field("elev")?, 0, 0, lat, lon)
}

/// Wind from its components: speed and the direction it blows *from*, degrees true, as aviation gives it.
pub fn wind(u: f64, v: f64) -> (f64, f64) {
    let speed = u.hypot(v);
    let from = (u.atan2(v).to_degrees() + 180.0).rem_euclid(360.0);
    (speed, from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: i64 = 1_793_750_400_000;
    const HOUR: i64 = 3_600_000;

    /// A tile whose u is lat + lon/10 + hour, whose levels sit at 100, 1500 and 5500 m, and whose t falls 6.5 K a
    /// kilometre from 300 K: every value can be worked out by hand.
    fn tile(steps: Vec<u16>) -> Tile {
        let mut t = Tile::new("GFS", RUN, (30.0, -10.0), (0.25, 0.25), (21, 21), steps.clone(), vec![1000, 850, 500]);
        let heights = [100.0f32, 1500.0, 5500.0];
        for (s, &h) in steps.iter().enumerate() {
            for (l, &z) in heights.iter().enumerate() {
                for i in 0..21 {
                    for j in 0..21 {
                        let (lat, lon) = (30.0 + i as f32 * 0.25, -10.0 + j as f32 * 0.25);
                        let k = t.index(true, s, l, i, j);
                        t.field_mut("u").values[k] = lat + lon / 10.0 + h as f32;
                        t.field_mut("gh").values[k] = z;
                        t.field_mut("t").values[k] = 300.0 - 0.0065 * z;
                    }
                }
            }
        }
        t
    }

    #[test]
    fn a_value_between_points_levels_and_steps_is_the_hand_worked_one() {
        let mut tiles = Tiles::new();
        tiles.add(tile(vec![0, 3]));
        // Between grid points: bilinear of a linear field is exact.
        let u = tiles.value("GFS", "u", 31.1, -8.85, 100.0, RUN).unwrap();
        assert!((u - (31.1 - 0.885)).abs() < 1e-4, "{u}");
        // Between levels: 800 m is half way from 100 to 1500 m; t is linear in height, so exact.
        let t = tiles.value("GFS", "t", 31.0, -8.0, 800.0, RUN).unwrap();
        assert!((t - (300.0 - 0.0065 * 800.0)).abs() < 1e-3, "{t}");
        // Between steps: 1 h 30 min is half way from hour 0 to hour 3.
        let u = tiles.value("GFS", "u", 31.0, -8.0, 100.0, RUN + 90 * 60_000).unwrap();
        assert!((u - (31.0 - 0.8 + 1.5)).abs() < 1e-4, "{u}");
        // Below the lowest level it holds the lowest; past the last step there's no forecast.
        let low = tiles.value("GFS", "t", 31.0, -8.0, 0.0, RUN).unwrap();
        assert!((low - (300.0 - 0.65)).abs() < 1e-3);
        assert!(tiles.value("GFS", "u", 31.0, -8.0, 100.0, RUN + 4 * HOUR).is_none());
        assert!(tiles.value("GFS", "u", 31.0, -8.0, 100.0, RUN - HOUR).is_none());
        // Outside every tile, nothing.
        assert!(tiles.value("GFS", "u", 50.0, -8.0, 100.0, RUN).is_none());
        assert!(tiles.value("ECMWF", "u", 31.0, -8.0, 100.0, RUN).is_none());
    }

    #[test]
    fn steps_in_separate_blocks_join_up_and_the_newest_run_wins() {
        let mut tiles = Tiles::new();
        tiles.add(tile(vec![0, 1]));
        tiles.add(tile(vec![2, 3]));
        let u = tiles.value("GFS", "u", 31.0, -8.0, 100.0, RUN + 90 * 60_000).unwrap();
        assert!((u - (31.0 - 0.8 + 1.5)).abs() < 1e-4);
        let mut newer = tile(vec![0, 1]);
        newer.run_ms = RUN + 6 * HOUR;
        tiles.add(newer);
        let s = tiles.sample("GFS", 31.0, -8.0, 100.0, RUN + 6 * HOUR).unwrap();
        assert_eq!(s.run_ms, RUN + 6 * HOUR);
        assert!((s.get("u").unwrap() - (31.0 - 0.8)).abs() < 1e-4);
    }

    #[test]
    fn a_missing_corner_does_not_poison_the_value() {
        let mut t = tile(vec![0]);
        let k = t.index(true, 0, 0, 4, 8);
        t.field_mut("u").values[k] = f32::NAN;
        let mut tiles = Tiles::new();
        tiles.add(t);
        let u = tiles.value("GFS", "u", 31.0, -8.0, 100.0, RUN).unwrap();
        assert!(u.is_finite());
    }

    #[test]
    fn wind_is_given_as_where_it_blows_from() {
        let (s, d) = wind(0.0, -10.0);
        assert!((s - 10.0).abs() < 1e-9 && (d - 0.0).abs() < 1e-9, "a north wind blows south");
        let (_, d) = wind(-10.0, 0.0);
        assert!((d - 90.0).abs() < 1e-9, "an east wind blows west");
    }
}
