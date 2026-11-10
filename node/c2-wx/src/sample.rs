//! Reading a value anywhere in four dimensions: bilinear between grid points, linear in height between pressure
//! levels (by each level's geopotential height at that point, not a standard atmosphere), linear in time between
//! forecast steps.

use std::borrow::Cow;
use std::sync::Arc;

use crate::tile::{Field, Tile};

/// The tiles a node holds, of any model, run and block of hours.
#[derive(Debug, Default, Clone)]
pub struct Tiles {
    /// Shared, not copied: a node hands the same decoded tile to every reach and plan that reads it.
    tiles: Vec<Arc<Tile>>,
    /// The tiles of one model run over one square, as they are added: a point is looked up in a few of these
    /// rather than every tile, and each keeps its forecast hours sorted.
    groups: Vec<Group>,
}

#[derive(Debug, Clone)]
struct Group {
    /// Its first tile, whose square every tile in it shares.
    first: usize,
    /// Every forecast hour, with its tile and step, by hour and then the order the tiles were added.
    steps: Vec<Step>,
}

/// A forecast hour, the tile holding it and its step there.
type Step = (f64, usize, usize);

/// Whether two tiles are of one model run over one square.
fn same_square(a: &Tile, b: &Tile) -> bool {
    a.model == b.model
        && a.run_ms == b.run_ms
        && (a.lat0, a.lon0, a.dlat, a.dlon, a.nlat, a.nlon) == (b.lat0, b.lon0, b.dlat, b.dlon, b.nlat, b.nlon)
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

    pub fn add(&mut self, tile: impl Into<Arc<Tile>>) {
        let tile = tile.into();
        let idx = self.tiles.len();
        let steps = tile.steps.iter().enumerate().map(|(k, &h)| (f64::from(h), idx, k));
        match self.groups.iter_mut().find(|g| same_square(&self.tiles[g.first], &tile)) {
            Some(g) => {
                g.steps.extend(steps);
                g.steps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            }
            None => {
                let mut steps: Vec<_> = steps.collect();
                steps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                self.groups.push(Group { first: idx, steps });
            }
        }
        self.tiles.push(tile);
    }

    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tile> {
        self.tiles.iter().map(|t| &**t)
    }

    /// The models held, by name.
    pub fn models(&self) -> Vec<String> {
        let mut m: Vec<String> = self.tiles.iter().map(|t| t.model.clone()).collect();
        m.sort();
        m.dedup();
        m
    }

    /// The forecast hours held at a point by the latest run of a model, with that run.
    /// The forecast hours held at a point by the latest run of a model, with that run: each hour once, from the
    /// tile added first where several hold it.
    fn steps_at(&self, model: &str, lat: f64, lon: f64) -> Option<(i64, Cow<'_, [Step]>)> {
        let here: Vec<&Group> = self
            .groups
            .iter()
            .filter(|g| {
                let t = &self.tiles[g.first];
                t.model == model && t.covers(lat, lon)
            })
            .collect();
        let run = here.iter().map(|g| self.tiles[g.first].run_ms).max()?;
        let mut latest = here.into_iter().filter(|g| self.tiles[g.first].run_ms == run);
        let one = latest.next()?;
        let mut steps: Vec<_> = match latest.next() {
            // Nearly always one square: its hours as they are kept.
            None if one.steps.windows(2).all(|w| w[0].0 != w[1].0) => return Some((run, Cow::Borrowed(&one.steps))),
            None => one.steps.clone(),
            Some(two) => one.steps.iter().chain(&two.steps).chain(latest.flat_map(|g| &g.steps)).copied().collect(),
        };
        steps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        steps.dedup_by(|a, b| a.0 == b.0);
        Some((run, Cow::Owned(steps)))
    }

    fn when(&self, model: &str, lat: f64, lon: f64, time_ms: i64) -> Option<(i64, When<'_>)> {
        let (run, steps) = self.steps_at(model, lat, lon)?;
        let h = (time_ms - run) as f64 / 3_600_000.0;
        let k = steps.partition_point(|s| s.0 < h - 1e-9);
        if k == steps.len() {
            return None;
        }
        let tile = |i: usize| (&*self.tiles[steps[i].1], steps[i].2);
        if k == 0 {
            // Before the run's first step: only at it.
            return ((steps[0].0 - h).abs() < 1e-6).then(|| {
                let a = tile(0);
                (run, When { a, b: a, frac: 0.0 })
            });
        }
        let (h0, h1) = (steps[k - 1].0, steps[k].0);
        let frac = if h1 > h0 { (h - h0) / (h1 - h0) } else { 0.0 };
        Some((run, When { a: tile(k - 1), b: tile(k), frac }))
    }

    /// One field of a model at a point (altitude in metres above mean sea level) and time; None where nothing held
    /// covers it.
    pub fn value(&self, model: &str, field: &str, lat: f64, lon: f64, alt_m: f64, time_ms: i64) -> Option<f64> {
        let (_, w) = self.when(model, lat, lon, time_ms)?;
        let a = Spot::new(w.a.0, w.a.1, lat, lon, alt_m)?.value(w.a.0.field(field)?)?;
        if w.frac == 0.0 {
            return Some(a);
        }
        let b = Spot::new(w.b.0, w.b.1, lat, lon, alt_m)?.value(w.b.0.field(field)?)?;
        Some(a + (b - a) * w.frac)
    }

    /// Every field the model has at a point and time.
    pub fn sample(&self, model: &str, lat: f64, lon: f64, alt_m: f64, time_ms: i64) -> Option<Sample> {
        let (run_ms, w) = self.when(model, lat, lon, time_ms)?;
        // Where the point falls in each step, worked out once for every field.
        let sa = Spot::new(w.a.0, w.a.1, lat, lon, alt_m);
        let sb = if w.frac == 0.0 { None } else { Spot::new(w.b.0, w.b.1, lat, lon, alt_m) };
        let values = w.a.0.fields.iter().filter_map(|f| Some((f.name.clone(), blend(&w, &sa, &sb, f)?))).collect();
        Some(Sample { model: model.into(), run_ms, values })
    }

    /// Only the named fields at a point and time, NaN where the model has no such field or nothing there: for work
    /// that reads the forecast hundreds of thousands of times (the route planner's compile and its reach), which
    /// needs a few fields of the dozens a model has.
    pub fn fields<const N: usize>(&self, model: &str, names: &[&str; N], lat: f64, lon: f64, alt_m: f64, time_ms: i64) -> Option<[f64; N]> {
        let (_, w) = self.when(model, lat, lon, time_ms)?;
        let sa = Spot::new(w.a.0, w.a.1, lat, lon, alt_m);
        let sb = if w.frac == 0.0 { None } else { Spot::new(w.b.0, w.b.1, lat, lon, alt_m) };
        let mut out = [f64::NAN; N];
        for (o, name) in out.iter_mut().zip(names) {
            if let Some(v) = w.a.0.field(name).and_then(|f| blend(&w, &sa, &sb, f)) {
                *o = v;
            }
        }
        Some(out)
    }
}

/// A field (of the first step's tile) between the two steps.
fn blend(w: &When, sa: &Option<Spot>, sb: &Option<Spot>, f: &Field) -> Option<f64> {
    let a = sa.as_ref()?.value(f)?;
    let b = if w.frac == 0.0 {
        a
    } else if std::ptr::eq(w.a.0, w.b.0) {
        sb.as_ref()?.value(f)?
    } else {
        sb.as_ref()?.value(w.b.0.field(&f.name)?)?
    };
    Some(a + (b - a) * w.frac)
}

/// The four grid points round a point and their weights.
type Corners = [(usize, usize, f64); 4];

/// Where a point falls in one step of a tile: the grid cell round it, and the two levels round its height (by each
/// level's geopotential height there), worked out once and read for every field.
struct Spot<'a> {
    t: &'a Tile,
    step: usize,
    corners: Corners,
    /// The levels below and above and how far between; None where the tile's levels hold no height there.
    levels: Option<(usize, usize, f64)>,
}

impl<'a> Spot<'a> {
    fn new(t: &'a Tile, step: usize, lat: f64, lon: f64, alt_m: f64) -> Option<Spot<'a>> {
        let corners = corners(t, lat, lon)?;
        let levels = t.field("gh").filter(|_| !t.levels.is_empty()).and_then(|gh| {
            // Levels run from the ground up, so heights rise with the index.
            let mut known = (0..t.levels.len()).filter_map(|l| weighted(t, gh, step, l, &corners).map(|h| (l, h)));
            let (first, h_first) = known.next()?;
            if alt_m <= h_first {
                return Some((first, first, 0.0));
            }
            let mut below = (first, h_first);
            for (l, h) in known {
                if h >= alt_m {
                    let frac = if h > below.1 { (alt_m - below.1) / (h - below.1) } else { 0.0 };
                    return Some((below.0, l, frac));
                }
                below = (l, h);
            }
            Some((below.0, below.0, 0.0))
        });
        Some(Spot { t, step, corners, levels })
    }

    /// A field here, in space and height.
    fn value(&self, f: &Field) -> Option<f64> {
        if !f.per_level || self.t.levels.is_empty() {
            return weighted(self.t, f, self.step, 0, &self.corners);
        }
        let (l0, l1, frac) = self.levels?;
        let a = weighted(self.t, f, self.step, l0, &self.corners)?;
        if l1 == l0 {
            return Some(a);
        }
        let b = weighted(self.t, f, self.step, l1, &self.corners)?;
        Some(a + (b - a) * frac)
    }
}

/// The four grid points round a point, weighted bilinear; None for a tile too small to have a cell.
fn corners(t: &Tile, lat: f64, lon: f64) -> Option<Corners> {
    if t.nlat < 2 || t.nlon < 2 {
        return None;
    }
    let fi = ((lat - t.lat0) / t.dlat).clamp(0.0, (t.nlat - 1) as f64);
    let fj = ((t.lon_in(lon) - t.lon0) / t.dlon).clamp(0.0, (t.nlon - 1) as f64);
    let i = (fi.floor() as usize).min(t.nlat - 2);
    let j = (fj.floor() as usize).min(t.nlon - 2);
    let (di, dj) = (fi - i as f64, fj - j as f64);
    Some([
        (i, j, (1.0 - di) * (1.0 - dj)),
        (i, j + 1, (1.0 - di) * dj),
        (i + 1, j, di * (1.0 - dj)),
        (i + 1, j + 1, di * dj),
    ])
}

/// Bilinear between the four grid points round a point; where some are missing, the others weighted as before.
fn bilinear(t: &Tile, f: &Field, step: usize, level: usize, lat: f64, lon: f64) -> Option<f64> {
    weighted(t, f, step, level, &corners(t, lat, lon)?)
}

fn weighted(t: &Tile, f: &Field, step: usize, level: usize, corners: &Corners) -> Option<f64> {
    let (mut sum, mut weight) = (0.0, 0.0);
    let (mut any, mut count) = (0.0, 0);
    for &(a, b, w) in corners {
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
    fn the_named_fields_are_the_samples_and_nan_where_there_is_none() {
        let mut tiles = Tiles::new();
        tiles.add(tile(vec![0, 3]));
        let (lat, lon, alt, t) = (31.1, -8.85, 800.0, RUN + 90 * 60_000);
        let s = tiles.sample("GFS", lat, lon, alt, t).unwrap();
        let [u, temp, none] = tiles.fields("GFS", &["u", "t", "ice"], lat, lon, alt, t).unwrap();
        assert_eq!(Some(u), s.get("u"));
        assert_eq!(Some(temp), s.get("t"));
        assert!(none.is_nan());
        assert!(tiles.fields("GFS", &["u"], 50.0, -8.0, alt, t).is_none());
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
