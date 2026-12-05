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

    fn grid(&self) -> Grid {
        Grid { lat0: self.lat0, lon0: self.lon0, dlat: self.dlat, dlon: self.dlon, nlat: self.nlat, nlon: self.nlon }
    }

    /// A longitude taken round to the square's side of the antimeridian.
    fn lon_in(&self, lon: f64) -> f64 {
        self.grid().lon_in(lon)
    }

    fn lat1(&self) -> f64 {
        self.grid().lat1()
    }

    fn lon1(&self) -> f64 {
        self.grid().lon1()
    }

    /// Its block maxima (`Maxima`), blocks of `block` posts a side.
    pub fn maxima(&self, block: usize) -> Maxima {
        let b = block.max(1);
        let (rows, cols) = (self.nlat.div_ceil(b), self.nlon.div_ceil(b));
        let mut max = vec![f32::NEG_INFINITY; rows * cols];
        for r in 0..self.nlat {
            let row = &self.elev[r * self.nlon..(r + 1) * self.nlon];
            let out = &mut max[(r / b) * cols..(r / b + 1) * cols];
            for (c, &v) in row.iter().enumerate() {
                out[c / b] = max_nan(out[c / b], v);
            }
        }
        Maxima { grid: self.grid(), block: b, rows, cols, max }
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
        let Some((r0, r1, c0, c1)) = self.grid().posts_round(south, north, west, east) else {
            return Highest::Outside;
        };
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

/// Where a square's posts are: the south-west post, the spacing, the count.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Grid {
    lat0: f64,
    lon0: f64,
    dlat: f64,
    dlon: f64,
    nlat: usize,
    nlon: usize,
}

impl Grid {
    fn lon_in(&self, lon: f64) -> f64 {
        self.lon0 + (lon - self.lon0 + 180.0).rem_euclid(360.0) - 180.0
    }

    fn lat1(&self) -> f64 {
        self.lat0 + self.dlat * (self.nlat - 1) as f64
    }

    fn lon1(&self) -> f64 {
        self.lon0 + self.dlon * (self.nlon - 1) as f64
    }

    /// The rows and columns of the posts in or round a box (those on and just outside its edges), None where it
    /// misses the square.
    fn posts_round(&self, south: f64, north: f64, west: f64, east: f64) -> Option<(usize, usize, usize, usize)> {
        let (west, east) = (self.lon_in(west), self.lon_in(west) + (east - west));
        if north < self.lat0 - 1e-9 || south > self.lat1() + 1e-9 || east < self.lon0 - 1e-9 || west > self.lon1() + 1e-9 {
            return None;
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
        Some((row(south, false), row(north, true), col(west, false), col(east, true)))
    }
}

/// What the coarse looks read of a square: the highest post in each block of `block` × `block` posts (the last row
/// and column of blocks the posts left over), NaN where a post in it isn't held. Every value is a post as held. A box
/// reads every block it meets, so it gets the highest post in or round it and the rest of those blocks: never lower
/// than `Square::highest_in`, at most a block's posts further round the box. Small enough to keep for every square
/// (GLO-30's 0.25° at blocks of 32: 3.4 KB), so a wide box is answered without decoding the posts.
#[derive(Debug, Clone, PartialEq)]
pub struct Maxima {
    grid: Grid,
    pub block: usize,
    rows: usize,
    cols: usize,
    max: Vec<f32>,
}

/// The blocks a square's `Maxima` are kept at, posts a side: about 1 km at GLO-30's 1″.
pub const MAXIMA_BLOCK: usize = 32;

const MAXIMA_MAGIC: &[u8; 4] = b"C2MX";

impl Maxima {
    /// The posts' spacing in latitude, metres (110,574 m a degree, the least): a cell is never smaller.
    pub fn post_m(&self) -> f64 {
        self.grid.dlat * 110_574.0
    }

    /// A block's side in latitude, metres.
    pub fn block_m(&self) -> f64 {
        self.post_m() * self.block as f64
    }

    /// The highest post in the blocks a box meets (degrees, as `Square::highest_in` takes them), within this square.
    pub fn highest_round(&self, south: f64, north: f64, west: f64, east: f64) -> Highest {
        let Some((r0, r1, c0, c1)) = self.grid.posts_round(south, north, west, east) else {
            return Highest::Outside;
        };
        let b = self.block;
        let mut m = f32::NEG_INFINITY;
        for br in r0 / b..=r1 / b {
            for &v in &self.max[br * self.cols + c0 / b..=br * self.cols + c1 / b] {
                m = max_nan(m, v);
            }
        }
        if m.is_nan() { Highest::Missing } else { Highest::Max(m) }
    }

    /// Bytes held.
    pub fn bytes(&self) -> usize {
        4 * self.max.len() + std::mem::size_of::<Maxima>()
    }

    /// As a node keeps it: magic, the grid (four f64, two u32), the block (u32), the maxima (f32), little endian.
    pub fn encode(&self) -> Vec<u8> {
        let g = &self.grid;
        let mut out = Vec::with_capacity(48 + 4 * self.max.len());
        out.extend_from_slice(MAXIMA_MAGIC);
        for v in [g.lat0, g.lon0, g.dlat, g.dlon] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [g.nlat as u32, g.nlon as u32, self.block as u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in &self.max {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    /// From `encode`'s bytes, checked; None if they aren't a whole one.
    pub fn decode(b: &[u8]) -> Option<Maxima> {
        if b.len() < 48 || &b[..4] != MAXIMA_MAGIC {
            return None;
        }
        let f = |at: usize| f64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let u = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        let grid = Grid { lat0: f(4), lon0: f(12), dlat: f(20), dlon: f(28), nlat: u(36), nlon: u(40) };
        let block = u(44);
        if block == 0 || grid.nlat < 2 || grid.nlon < 2 {
            return None;
        }
        let (rows, cols) = (grid.nlat.div_ceil(block), grid.nlon.div_ceil(block));
        let body = &b[48..];
        if body.len() != 4 * rows * cols {
            return None;
        }
        let max = body.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        Some(Maxima { grid, block, rows, cols, max })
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
    fn block_maxima_are_never_below_the_posts_and_read_no_further_than_their_blocks() {
        let n = 101;
        let s = square(n, |r, c| ((r * 7919 + c * 104_729) % 1013) as f32 * 1.37 - 200.0);
        let m = Maxima::decode(&s.maxima(8).encode()).expect("its bytes read back");
        let sp = 1.0 / 3600.0;
        let mut seed = 777u64;
        let mut next = |k: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % k
        };
        for _ in 0..5_000 {
            let (a, b, c, d) = (next(n), next(n), next(n), next(n));
            let (r0, r1, c0, c1) = (a.min(b), a.max(b), c.min(d), c.max(d));
            let (south, north) = (31.0 + r0 as f64 * sp, 31.0 + r1 as f64 * sp);
            let (west, east) = (-8.0 + c0 as f64 * sp, -8.0 + c1 as f64 * sp);
            let (Highest::Max(exact), Highest::Max(round)) =
                (s.highest_in(south, north, west, east), m.highest_round(south, north, west, east))
            else {
                panic!("held everywhere");
            };
            assert!(round >= exact, "{r0}..{r1} × {c0}..{c1}");
            // The blocks the box meets, and nothing past them.
            let wide = brute(&s, r0 / 8 * 8, (r1 / 8 * 8 + 7).min(n - 1), c0 / 8 * 8, (c1 / 8 * 8 + 7).min(n - 1));
            assert_eq!(round.to_bits(), wide.to_bits(), "{r0}..{r1} × {c0}..{c1}");
        }
        assert_eq!(m.highest_round(32.0, 33.0, -8.0, -7.0), Highest::Outside);
        let holed = square(9, |r, c| if (r, c) == (4, 4) { f32::NAN } else { 100.0 }).maxima(4);
        let at = |k: f64| (31.0 + k * sp, -8.0 + k * sp);
        let ((la, lo), (la2, lo2)) = (at(4.0), at(2.0));
        assert_eq!(holed.highest_round(la, la, lo, lo), Highest::Missing);
        assert_eq!(holed.highest_round(31.0, la2, -8.0, lo2), Highest::Max(100.0));
        assert!(Maxima::decode(&holed.encode()[..50]).is_none());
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
