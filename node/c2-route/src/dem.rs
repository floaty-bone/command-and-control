//! A terrain square's heights as the planner reads them (TERRAIN_PLAN.md step 2): the posts exactly as held (GLO-30's,
//! in metres above sea level), and an index over them that answers "the highest post in this box" exactly and fast.
//!
//! The index is a pyramid of block maxima: level k holds, for each block of 2^k × 2^k posts, the highest post in it
//! (NaN if any post in it is missing). `highest_in` covers the asked posts with the largest whole blocks that fit
//! inside them and reads the border at finer levels, down to single posts: never a post outside the box, never one
//! left out. Built from the posts once, a third more memory than they take.

/// One square of posts, rows south to north, columns west to east.
pub struct Square {
    pub lat0: f64,
    pub lon0: f64,
    pub dlat: f64,
    pub dlon: f64,
    pub nlat: usize,
    pub nlon: usize,
    /// `nlat` rows of `nlon`, metres above sea level; NaN where not held.
    elev: Vec<f32>,
    /// Level k ≥ 1: blocks of 2^k posts a side, `(rows, cols, maxima)`.
    levels: Vec<(usize, usize, Vec<f32>)>,
}

/// NaN wins: a block with a post not held isn't known.
fn max_nan(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() { f32::NAN } else { a.max(b) }
}

/// What a box holds in one square.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Highest {
    /// The box doesn't reach this square.
    Outside,
    /// Some post the box needs isn't held.
    Missing,
    /// The highest post in the box (and the posts round its edges), m.
    Max(f32),
}

impl Square {
    pub fn new(lat0: f64, lon0: f64, dlat: f64, dlon: f64, nlat: usize, nlon: usize, elev: Vec<f32>) -> Square {
        assert_eq!(elev.len(), nlat * nlon, "a value a post");
        let mut levels: Vec<(usize, usize, Vec<f32>)> = Vec::new();
        let (mut rows, mut cols) = (nlat, nlon);
        loop {
            let (r2, c2) = (rows / 2, cols / 2);
            if r2 == 0 || c2 == 0 {
                break;
            }
            let below: &[f32] = levels.last().map_or(&elev, |l| &l.2);
            let mut v = vec![0.0f32; r2 * c2];
            for r in 0..r2 {
                for c in 0..c2 {
                    let at = |rr: usize, cc: usize| below[rr * cols + cc];
                    v[r * c2 + c] = max_nan(max_nan(at(2 * r, 2 * c), at(2 * r, 2 * c + 1)), max_nan(at(2 * r + 1, 2 * c), at(2 * r + 1, 2 * c + 1)));
                }
            }
            levels.push((r2, c2, v));
            (rows, cols) = (r2, c2);
        }
        Square { lat0, lon0, dlat, dlon, nlat, nlon, elev, levels }
    }

    pub fn post(&self, i: usize, j: usize) -> f32 {
        self.elev[i * self.nlon + j]
    }

    /// A longitude taken round to the square's side of the antimeridian.
    fn lon_in(&self, lon: f64) -> f64 {
        self.lon0 + (lon - self.lon0 + 180.0).rem_euclid(360.0) - 180.0
    }

    fn lat1(&self) -> f64 {
        self.lat0 + self.dlat * (self.nlat - 1) as f64
    }

    fn lon1(&self) -> f64 {
        self.lon0 + self.dlon * (self.nlon - 1) as f64
    }

    pub fn covers(&self, lat: f64, lon: f64) -> bool {
        let lon = self.lon_in(lon);
        (self.lat0 - 1e-9..=self.lat1() + 1e-9).contains(&lat) && (self.lon0 - 1e-9..=self.lon1() + 1e-9).contains(&lon)
    }

    /// The posts `ground` reads at a point: the south-west one's row and column, and how far the point is from it
    /// towards the next row and column (0..1). The four are (i, j), (i, j+1), (i+1, j), (i+1, j+1). None outside.
    pub fn cell(&self, lat: f64, lon: f64) -> Option<(usize, usize, f64, f64)> {
        if !self.covers(lat, lon) {
            return None;
        }
        let fy = ((lat - self.lat0) / self.dlat).clamp(0.0, (self.nlat - 1) as f64);
        let fx = ((self.lon_in(lon) - self.lon0) / self.dlon).clamp(0.0, (self.nlon - 1) as f64);
        let (i, j) = ((fy.floor() as usize).min(self.nlat - 2), (fx.floor() as usize).min(self.nlon - 2));
        Some((i, j, fy - i as f64, fx - j as f64))
    }

    /// The ground at a point, bilinear between the four posts round it (at a post, the post); None outside the
    /// square or where one of the four isn't held.
    pub fn ground(&self, lat: f64, lon: f64) -> Option<f64> {
        let (i, j, ty, tx) = self.cell(lat, lon)?;
        let (a, b, c, d) = (self.post(i, j), self.post(i, j + 1), self.post(i + 1, j), self.post(i + 1, j + 1));
        if a.is_nan() || b.is_nan() || c.is_nan() || d.is_nan() {
            return None;
        }
        let (a, b, c, d) = (f64::from(a), f64::from(b), f64::from(c), f64::from(d));
        Some((a * (1.0 - tx) + b * tx) * (1.0 - ty) + (c * (1.0 - tx) + d * tx) * ty)
    }

    /// The highest post in or round the box (south, north, west, east, degrees; the posts on and just outside its
    /// edges included, so the ground drawn between posts anywhere in the box is no higher), within this square.
    pub fn highest_in(&self, south: f64, north: f64, west: f64, east: f64) -> Highest {
        let (west, east) = (self.lon_in(west), self.lon_in(west) + (east - west));
        if north < self.lat0 - 1e-9 || south > self.lat1() + 1e-9 || east < self.lon0 - 1e-9 || west > self.lon1() + 1e-9 {
            return Highest::Outside;
        }
        let row = |lat: f64, up: bool| {
            let f = (lat - self.lat0) / self.dlat;
            let f = if up { (f - 1e-9).ceil() } else { (f + 1e-9).floor() };
            f.clamp(0.0, (self.nlat - 1) as f64) as usize
        };
        let col = |lon: f64, up: bool| {
            let f = (lon - self.lon0) / self.dlon;
            let f = if up { (f - 1e-9).ceil() } else { (f + 1e-9).floor() };
            f.clamp(0.0, (self.nlon - 1) as f64) as usize
        };
        let (r0, r1, c0, c1) = (row(south, false), row(north, true), col(west, false), col(east, true));
        // No block wider than the range's narrow side fits inside it: start at the largest that can.
        let span = (r1 - r0 + 1).min(c1 - c0 + 1);
        let k = (usize::BITS - 1 - span.leading_zeros()) as usize;
        let m = self.range_max(k.min(self.levels.len()), r0, r1, c0, c1);
        if m.is_nan() { Highest::Missing } else { Highest::Max(m) }
    }

    /// The highest post over rows r0..=r1, columns c0..=c1, using blocks of level `k` and finer.
    fn range_max(&self, k: usize, r0: usize, r1: usize, c0: usize, c1: usize) -> f32 {
        if r0 > r1 || c0 > c1 {
            return f32::NEG_INFINITY;
        }
        if k == 0 {
            let mut m = f32::NEG_INFINITY;
            for r in r0..=r1 {
                for &v in &self.elev[r * self.nlon + c0..=r * self.nlon + c1] {
                    m = max_nan(m, v);
                }
            }
            return m;
        }
        let b = 1usize << k;
        let (rows, cols, vals) = &self.levels[k - 1];
        // The whole blocks inside the range.
        let (br0, br1) = (r0.div_ceil(b), ((r1 + 1) / b).min(*rows));
        let (bc0, bc1) = (c0.div_ceil(b), ((c1 + 1) / b).min(*cols));
        if br0 >= br1 || bc0 >= bc1 {
            return self.range_max(k - 1, r0, r1, c0, c1);
        }
        let mut m = f32::NEG_INFINITY;
        for br in br0..br1 {
            for &v in &vals[br * cols + bc0..br * cols + bc1] {
                m = max_nan(m, v);
            }
        }
        // The border round them, finer.
        let (ir0, ir1, ic0, ic1) = (br0 * b, br1 * b - 1, bc0 * b, bc1 * b - 1);
        for (a0, a1, d0, d1) in [
            (r0, ir0.wrapping_sub(1), c0, c1),
            (ir1 + 1, r1, c0, c1),
            (ir0, ir1, c0, ic0.wrapping_sub(1)),
            (ir0, ir1, ic1 + 1, c1),
        ] {
            if a0 <= a1 && d0 <= d1 && a1 != usize::MAX && d1 != usize::MAX {
                m = max_nan(m, self.range_max(k - 1, a0, a1, d0, d1));
            }
        }
        m
    }

    /// Bytes held, posts and index.
    pub fn bytes(&self) -> usize {
        4 * (self.elev.len() + self.levels.iter().map(|l| l.2.len()).sum::<usize>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(n: usize, f: impl Fn(usize, usize) -> f32) -> Square {
        let sp = 1.0 / 3600.0;
        let elev = (0..n * n).map(|k| f(k / n, k % n)).collect();
        Square::new(31.0, -8.0, sp, sp, n, n, elev)
    }

    fn brute(s: &Square, r0: usize, r1: usize, c0: usize, c1: usize) -> f32 {
        let mut m = f32::NEG_INFINITY;
        for r in r0..=r1 {
            for c in c0..=c1 {
                m = max_nan(m, s.post(r, c));
            }
        }
        m
    }

    #[test]
    fn the_index_answers_every_range_exactly() {
        let s = square(37, |r, c| ((r * 7919 + c * 104_729) % 1013) as f32 * 1.37 - 200.0);
        let mut seed = 12345u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        for _ in 0..20_000 {
            let (a, b, c, d) = (next(37), next(37), next(37), next(37));
            let (r0, r1, c0, c1) = (a.min(b), a.max(b), c.min(d), c.max(d));
            assert_eq!(s.range_max(s.levels.len(), r0, r1, c0, c1).to_bits(), brute(&s, r0, r1, c0, c1).to_bits(), "{r0}..{r1} × {c0}..{c1}");
            // As `highest_in` asks: from the level the range's narrow side allows.
            let sp = 1.0 / 3600.0;
            let got = s.highest_in(31.0 + r0 as f64 * sp, 31.0 + r1 as f64 * sp, -8.0 + c0 as f64 * sp, -8.0 + c1 as f64 * sp);
            assert_eq!(got, Highest::Max(brute(&s, r0, r1, c0, c1)), "{r0}..{r1} × {c0}..{c1}");
        }
    }

    #[test]
    fn a_box_reads_the_posts_round_it_and_no_others() {
        let sp = 1.0 / 3600.0;
        // One summit post, 5,000 m, among 1,000 m ones.
        let s = square(901, |r, c| if (r, c) == (450, 450) { 5000.0 } else { 1000.0 });
        let (lat, lon) = (31.0 + 450.0 * sp, -8.0 + 450.0 * sp);
        // A box between posts, a quarter of a post from the summit: the summit is one of the posts round it.
        assert_eq!(s.highest_in(lat + 0.25 * sp, lat + 0.75 * sp, lon + 0.25 * sp, lon + 0.75 * sp), Highest::Max(5000.0));
        // A box that ends on the post before the summit's row doesn't reach it.
        assert_eq!(s.highest_in(lat - 3.0 * sp, lat - 1.0 * sp, lon - 3.0 * sp, lon + 3.0 * sp), Highest::Max(1000.0));
        // The whole square, through the index.
        assert_eq!(s.highest_in(31.0, 31.25, -8.0, -7.75), Highest::Max(5000.0));
        assert_eq!(s.highest_in(32.0, 33.0, -8.0, -7.0), Highest::Outside);
        // The ground at the summit post is the post; beside it, between it and the next.
        assert_eq!(s.ground(lat, lon), Some(5000.0));
        assert!((s.ground(lat, lon + 0.5 * sp).unwrap() - 3000.0).abs() < 1e-6);
    }

    #[test]
    fn a_post_not_held_is_never_read_as_ground() {
        let s = square(9, |r, c| if (r, c) == (4, 4) { f32::NAN } else { 100.0 });
        let sp = 1.0 / 3600.0;
        assert_eq!(s.highest_in(31.0, 31.0 + 8.0 * sp, -8.0, -8.0 + 8.0 * sp), Highest::Missing);
        assert_eq!(s.highest_in(31.0, 31.0 + 2.0 * sp, -8.0, -8.0 + 2.0 * sp), Highest::Max(100.0));
        assert_eq!(s.ground(31.0 + 3.5 * sp, -8.0 + 3.5 * sp), None);
    }
}
