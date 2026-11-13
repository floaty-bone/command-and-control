//! One tile: its header, its fields as numbers, and the bytes it travels as.

use std::io::{Read, Write};

/// What a missing value is stored as.
pub const MISSING: i16 = i16::MIN;
const MAGIC: &[u8; 4] = b"C2WX";
/// Every field quantised (weather): what the browser reads too.
const VERSION: u8 = 2;
/// Some field kept exact (terrain, TERRAIN_PLAN): coordinates as f64 and a kind per field.
const VERSION_EXACT: u8 = 3;
/// A field's kind in version 3.
const QUANTISED: u8 = 0;
const EXACT: u8 = 1;
/// The most bytes a tile may unzip to: well over any real tile, so a bad one can't exhaust memory.
const MAX_BODY: u64 = 64 << 20;

#[derive(Debug, Clone, PartialEq)]
pub struct TileError(pub String);

impl std::fmt::Display for TileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TileError {}

fn bad(why: impl Into<String>) -> TileError {
    TileError(why.into())
}

/// One field over the tile, as numbers: `[step][level][lat][lon]`, a single level for a surface field. NaN where
/// missing.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub unit: String,
    pub per_level: bool,
    pub values: Vec<f32>,
}

/// A tile of one model run: a square of the lattice and a block of forecast hours.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    /// "GFS", "ECMWF".
    pub model: String,
    /// When the run started, milliseconds since 1970.
    pub run_ms: i64,
    /// The south-west point.
    pub lat0: f64,
    pub lon0: f64,
    pub dlat: f64,
    pub dlon: f64,
    pub nlat: usize,
    pub nlon: usize,
    /// Forecast hours from the run, ascending.
    pub steps: Vec<u16>,
    /// Pressure levels, hPa, from the ground up (1000 first).
    pub levels: Vec<u16>,
    pub fields: Vec<Field>,
}

impl Tile {
    /// An empty tile with no fields yet.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        model: &str,
        run_ms: i64,
        (lat0, lon0): (f64, f64),
        (dlat, dlon): (f64, f64),
        (nlat, nlon): (usize, usize),
        steps: Vec<u16>,
        levels: Vec<u16>,
    ) -> Tile {
        Tile {
            model: model.into(),
            run_ms,
            lat0,
            lon0,
            dlat,
            dlon,
            nlat,
            nlon,
            steps,
            levels,
            fields: Vec::new(),
        }
    }

    /// How many numbers one field holds.
    pub fn len_of(&self, per_level: bool) -> usize {
        self.steps.len() * if per_level { self.levels.len() } else { 1 } * self.nlat * self.nlon
    }

    /// The field by name, added (all missing) if it isn't there yet.
    pub fn field_mut(&mut self, name: &str) -> &mut Field {
        if let Some(i) = self.fields.iter().position(|f| f.name == name) {
            return &mut self.fields[i];
        }
        let per_level = crate::per_level(name).unwrap_or(false);
        let len = self.len_of(per_level);
        self.fields.push(Field {
            name: name.into(),
            unit: crate::unit_of(name).into(),
            per_level,
            values: vec![f32::NAN; len],
        });
        self.fields.last_mut().expect("just pushed")
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// Where a value sits in a field's numbers. `level` is ignored for a surface field.
    pub fn index(&self, per_level: bool, step: usize, level: usize, i: usize, j: usize) -> usize {
        let nlev = if per_level { self.levels.len() } else { 1 };
        let level = if per_level { level } else { 0 };
        ((step * nlev + level) * self.nlat + i) * self.nlon + j
    }

    /// The value at a grid point; NaN where missing or out of the tile.
    pub fn at(&self, field: &Field, step: usize, level: usize, i: usize, j: usize) -> f32 {
        if step >= self.steps.len() || i >= self.nlat || j >= self.nlon {
            return f32::NAN;
        }
        if field.per_level && level >= self.levels.len() {
            return f32::NAN;
        }
        field.values[self.index(field.per_level, step, level, i, j)]
    }

    /// Whether a point is inside the tile (edges included).
    pub fn covers(&self, lat: f64, lon: f64) -> bool {
        let lon = self.lon_in(lon);
        let lat1 = self.lat0 + self.dlat * (self.nlat - 1) as f64;
        let lon1 = self.lon0 + self.dlon * (self.nlon - 1) as f64;
        (self.lat0 - 1e-9..=lat1 + 1e-9).contains(&lat) && (self.lon0 - 1e-9..=lon1 + 1e-9).contains(&lon)
    }

    /// A longitude taken round to the tile's side of the dateline.
    pub fn lon_in(&self, lon: f64) -> f64 {
        let mut lon = lon;
        while lon < self.lon0 - 1e-9 {
            lon += 360.0;
        }
        while lon >= self.lon0 + 360.0 - 1e-9 {
            lon -= 360.0;
        }
        lon
    }

    /// The tile as it travels: version 2 when every field is quantised, version 3 when one is kept exact.
    pub fn encode(&self) -> Vec<u8> {
        let exact: Vec<bool> = self.fields.iter().map(|f| crate::is_exact(&f.name)).collect();
        let v3 = exact.iter().any(|&e| e);
        let mut b = Vec::with_capacity(4096);
        put_str(&mut b, &self.model);
        b.extend_from_slice(&self.run_ms.to_le_bytes());
        for x in [self.lat0, self.lon0, self.dlat, self.dlon] {
            if v3 {
                b.extend_from_slice(&x.to_le_bytes());
            } else {
                b.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        b.extend_from_slice(&(self.nlat as u16).to_le_bytes());
        b.extend_from_slice(&(self.nlon as u16).to_le_bytes());
        b.extend_from_slice(&(self.steps.len() as u16).to_le_bytes());
        for s in &self.steps {
            b.extend_from_slice(&s.to_le_bytes());
        }
        b.extend_from_slice(&(self.levels.len() as u16).to_le_bytes());
        for l in &self.levels {
            b.extend_from_slice(&l.to_le_bytes());
        }
        b.extend_from_slice(&(self.fields.len() as u16).to_le_bytes());
        let quant: Vec<(f32, f32)> = self.fields.iter().map(|f| scale_of(&f.values, crate::precision_of(&f.name))).collect();
        for ((f, (scale, offset)), &ex) in self.fields.iter().zip(&quant).zip(&exact) {
            put_str(&mut b, &f.name);
            put_str(&mut b, &f.unit);
            b.push(f.per_level as u8);
            if v3 {
                b.push(if ex { EXACT } else { QUANTISED });
            }
            b.extend_from_slice(&scale.to_le_bytes());
            b.extend_from_slice(&offset.to_le_bytes());
            // An exact field carries its NaNs in its own bits.
            b.push((!ex && f.values.iter().any(|v| !v.is_finite())) as u8);
        }
        let plane = self.nlat * self.nlon;
        for ((f, &(scale, offset)), &ex) in self.fields.iter().zip(&quant).zip(&exact) {
            let n = f.values.len();
            if ex {
                // Each value's 32 bits as their difference from the bits before it (the same prediction as below),
                // zigzagged, then the four bytes of every code apart: a smooth surface's neighbours share their sign,
                // exponent and top of mantissa, so the high planes are near zero. Decoded bit for bit.
                let mut bits = vec![0u32; n];
                let mut codes = Vec::with_capacity(n);
                for k in 0..n {
                    let in_plane = k % plane;
                    let (i, j) = (in_plane / self.nlon, in_plane % self.nlon);
                    let pred = if j > 0 {
                        bits[k - 1]
                    } else if i > 0 {
                        bits[k - self.nlon]
                    } else {
                        0
                    };
                    bits[k] = f.values[k].to_bits();
                    let d = bits[k].wrapping_sub(pred) as i32;
                    codes.push(((d << 1) ^ (d >> 31)) as u32);
                }
                for shift in [0, 8, 16, 24] {
                    b.extend(codes.iter().map(|c| (c >> shift) as u8));
                }
                continue;
            }
            if f.values.iter().any(|v| !v.is_finite()) {
                let mut bits = vec![0u8; n.div_ceil(8)];
                for (k, v) in f.values.iter().enumerate() {
                    if !v.is_finite() {
                        bits[k / 8] |= 1 << (k % 8);
                    }
                }
                b.extend_from_slice(&bits);
            }
            // Each value as its difference from the one before it in the row (the first of a row from the one
            // above), zigzagged so small differences either way are small numbers, then low bytes and high bytes
            // apart: a smooth field is long runs of near-zero bytes, which deflate packs tight. A missing value
            // repeats its neighbour, so it costs nothing.
            let mut codes = Vec::with_capacity(n);
            let mut q = vec![0i16; n];
            for k in 0..n {
                let in_plane = k % plane;
                let (i, j) = (in_plane / self.nlon, in_plane % self.nlon);
                let pred = if j > 0 {
                    q[k - 1]
                } else if i > 0 {
                    q[k - self.nlon]
                } else {
                    0
                };
                let v = f.values[k];
                q[k] = if v.is_finite() { ((v - offset) / scale).round().clamp(-32767.0, 32767.0) as i16 } else { pred };
                let d = q[k].wrapping_sub(pred);
                codes.push(((d << 1) ^ (d >> 15)) as u16);
            }
            b.extend(codes.iter().map(|c| *c as u8));
            b.extend(codes.iter().map(|c| (c >> 8) as u8));
        }
        let mut out = Vec::with_capacity(b.len() / 2);
        out.extend_from_slice(MAGIC);
        out.push(if v3 { VERSION_EXACT } else { VERSION });
        let mut z = flate2::write::DeflateEncoder::new(out, flate2::Compression::new(6));
        z.write_all(&b).expect("writing to memory");
        z.finish().expect("writing to memory")
    }

    /// A tile from its bytes, checked.
    pub fn decode(bytes: &[u8]) -> Result<Tile, TileError> {
        if bytes.len() < 5 || &bytes[..4] != MAGIC {
            return Err(bad("not a weather tile"));
        }
        let v3 = match bytes[4] {
            VERSION => false,
            VERSION_EXACT => true,
            v => return Err(bad(format!("tile version {v} isn't read here"))),
        };
        let mut body = Vec::new();
        flate2::read::DeflateDecoder::new(&bytes[5..])
            .take(MAX_BODY + 1)
            .read_to_end(&mut body)
            .map_err(|e| bad(format!("tile doesn't unzip: {e}")))?;
        if body.len() as u64 > MAX_BODY {
            return Err(bad("tile too large"));
        }
        let mut r = Reader { b: &body, at: 0 };
        let model = r.str()?;
        let run_ms = i64::from_le_bytes(r.take::<8>()?);
        let mut coord = || if v3 { r.f64() } else { r.f32().map(f64::from) };
        let (lat0, lon0, dlat, dlon) = (coord()?, coord()?, coord()?, coord()?);
        let nlat = r.u16()? as usize;
        let nlon = r.u16()? as usize;
        let steps = (0..r.u16()?).map(|_| r.u16()).collect::<Result<Vec<_>, _>>()?;
        let levels = (0..r.u16()?).map(|_| r.u16()).collect::<Result<Vec<_>, _>>()?;
        let mut tile = Tile::new(&model, run_ms, (lat0, lon0), (dlat, dlon), (nlat, nlon), steps, levels);
        let nfields = r.u16()?;
        let mut heads = Vec::with_capacity(nfields as usize);
        for _ in 0..nfields {
            let name = r.str()?;
            let unit = r.str()?;
            let per_level = r.take::<1>()?[0] != 0;
            let exact = match if v3 { r.take::<1>()?[0] } else { QUANTISED } {
                QUANTISED => false,
                EXACT => true,
                k => return Err(bad(format!("field kind {k} isn't read here"))),
            };
            let scale = r.f32()?;
            let offset = r.f32()?;
            let has_missing = r.take::<1>()?[0] != 0;
            heads.push((name, unit, per_level, exact, scale, offset, has_missing));
        }
        let plane = nlat * nlon;
        for (name, unit, per_level, exact, scale, offset, has_missing) in heads {
            let n = tile.len_of(per_level);
            if exact {
                let planes = [r.bytes(n)?, r.bytes(n)?, r.bytes(n)?, r.bytes(n)?];
                let mut bits = vec![0u32; n];
                for k in 0..n {
                    let in_plane = k % plane;
                    let (i, j) = (in_plane / nlon, in_plane % nlon);
                    let pred = if j > 0 {
                        bits[k - 1]
                    } else if i > 0 {
                        bits[k - nlon]
                    } else {
                        0
                    };
                    let c = u32::from(planes[0][k]) | u32::from(planes[1][k]) << 8 | u32::from(planes[2][k]) << 16 | u32::from(planes[3][k]) << 24;
                    let d = ((c >> 1) as i32) ^ -((c & 1) as i32);
                    bits[k] = pred.wrapping_add(d as u32);
                }
                tile.fields.push(Field { name, unit, per_level, values: bits.into_iter().map(f32::from_bits).collect() });
                continue;
            }
            let bits = if has_missing { Some(r.bytes(n.div_ceil(8))?) } else { None };
            let lo = r.bytes(n)?;
            let hi = r.bytes(n)?;
            let mut q = vec![0i16; n];
            let mut values = Vec::with_capacity(n);
            for k in 0..n {
                let in_plane = k % plane;
                let (i, j) = (in_plane / nlon, in_plane % nlon);
                let pred = if j > 0 {
                    q[k - 1]
                } else if i > 0 {
                    q[k - nlon]
                } else {
                    0
                };
                let c = u16::from(lo[k]) | (u16::from(hi[k]) << 8);
                let d = ((c >> 1) as i16) ^ -((c & 1) as i16);
                q[k] = pred.wrapping_add(d);
                let missing = bits.is_some_and(|b| b[k / 8] & (1 << (k % 8)) != 0);
                values.push(if missing { f32::NAN } else { offset + scale * f32::from(q[k]) });
            }
            tile.fields.push(Field { name, unit, per_level, values });
        }
        if r.at != body.len() {
            return Err(bad("tile has trailing bytes"));
        }
        Ok(tile)
    }
}

/// A field's scale and offset: a step no finer than its precision needs (so the numbers stay small and pack
/// tight), coarser only where its range wouldn't fit 16 bits; the middle at the offset.
fn scale_of(values: &[f32], precision: f32) -> (f32, f32) {
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for &v in values.iter().filter(|v| v.is_finite()) {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !lo.is_finite() {
        return (1.0, 0.0);
    }
    let scale = ((hi - lo) / 65534.0).max(precision).max(f32::MIN_POSITIVE);
    let mid = (hi + lo) / 2.0;
    // On a multiple of the step, so a whole-number field (an index) comes back exact.
    (scale, (mid / scale).round() * scale)
}

fn put_str(b: &mut Vec<u8>, s: &str) {
    let s = &s.as_bytes()[..s.len().min(255)];
    b.push(s.len() as u8);
    b.extend_from_slice(s);
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], TileError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.b.len()).ok_or_else(|| bad("tile cut short"))?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn take<const N: usize>(&mut self) -> Result<[u8; N], TileError> {
        Ok(self.bytes(N)?.try_into().expect("N bytes"))
    }
    fn u16(&mut self) -> Result<u16, TileError> {
        Ok(u16::from_le_bytes(self.take::<2>()?))
    }
    fn f32(&mut self) -> Result<f32, TileError> {
        Ok(f32::from_le_bytes(self.take::<4>()?))
    }
    fn f64(&mut self) -> Result<f64, TileError> {
        Ok(f64::from_le_bytes(self.take::<8>()?))
    }
    fn str(&mut self) -> Result<String, TileError> {
        let n = self.take::<1>()?[0] as usize;
        String::from_utf8(self.bytes(n)?.to_vec()).map_err(|_| bad("tile has a bad name"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tile() -> Tile {
        let mut t = Tile::new("GFS", 1_793_750_400_000, (30.0, -10.0), (0.25, 0.25), (21, 21), vec![0, 1, 2], vec![1000, 850, 500]);
        let n = t.len_of(true);
        t.field_mut("u").values = (0..n).map(|k| (k as f32 * 0.37).sin() * 45.0).collect();
        let n = t.len_of(false);
        t.field_mut("vis").values = (0..n).map(|k| if k % 7 == 0 { f32::NAN } else { k as f32 * 3.0 }).collect();
        t.field_mut("orog").values = vec![812.0; n];
        t.field_mut("ts").values = (0..n).map(|k| (k % 4) as f32).collect();
        t
    }

    #[test]
    fn an_index_comes_back_exact_and_a_smooth_field_packs_small() {
        let t = sample_tile();
        let back = Tile::decode(&t.encode()).unwrap();
        assert_eq!(back.field("ts").unwrap().values, t.field("ts").unwrap().values);
        // A smooth wind field over a tile: well under a byte a value, not two.
        let mut s = Tile::new("GFS", 0, (30.0, -10.0), (0.25, 0.25), (21, 21), (0..6).collect(), (0..10).map(|l| 1000 - 80 * l).collect());
        let n = s.len_of(true);
        s.field_mut("u").values = (0..n).map(|k| 10.0 + ((k % 21) as f32 * 0.07).sin() * 6.0 + (k / 441) as f32 * 0.4).collect();
        let bytes = s.encode().len();
        assert!(bytes < n / 2, "{bytes} bytes for {n} values");
    }

    #[test]
    fn a_tile_survives_its_bytes_within_each_fields_step() {
        let t = sample_tile();
        let back = Tile::decode(&t.encode()).unwrap();
        assert_eq!((back.nlat, back.nlon, &back.steps, &back.levels), (21, 21, &t.steps, &t.levels));
        assert_eq!(back.run_ms, t.run_ms);
        for (a, b) in t.fields.iter().zip(&back.fields) {
            assert_eq!(a.name, b.name);
            let (lo, hi) = a.values.iter().filter(|v| v.is_finite()).fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
            let step = ((hi - lo) / 65534.0).max(crate::precision_of(&a.name));
            let tol = step * 0.51 + hi.abs().max(lo.abs()) * 1e-6;
            for (x, y) in a.values.iter().zip(&b.values) {
                assert_eq!(x.is_nan(), y.is_nan());
                if x.is_finite() {
                    assert!((x - y).abs() <= tol, "{} {x} {y} tol {tol}", a.name);
                }
            }
        }
        // Wind keeps to its precision, 0.05 m/s: within 2.5 cm/s.
        let u = back.field("u").unwrap();
        assert!(u.values.iter().zip(&t.field("u").unwrap().values).all(|(a, b)| (a - b).abs() <= 0.0251));
        // A constant field comes back exact.
        assert!(back.field("orog").unwrap().values.iter().all(|&v| v == 812.0));
    }

    #[test]
    fn a_damaged_tile_is_refused_not_misread() {
        let bytes = sample_tile().encode();
        assert!(Tile::decode(&bytes[..bytes.len() / 2]).is_err());
        assert!(Tile::decode(b"GRIB....").is_err());
        let mut v9 = bytes.clone();
        v9[4] = 9;
        assert!(Tile::decode(&v9).unwrap_err().0.contains("version 9"));
    }

    #[test]
    fn terrain_comes_back_bit_for_bit() {
        // 1″ posts over an Atlas-like surface: heights with every bit of their mantissa used, below sea level and NaN
        // included, and the masks' codes.
        let sp = 1.0 / 3600.0;
        let mut t = Tile::new(crate::TERRAIN, 0, (31.25, -7.75), (sp, sp), (901, 901), vec![0], vec![]);
        let n = t.len_of(false);
        t.field_mut("elev").values =
            (0..n).map(|k| if k == 5 { f32::NAN } else { 2500.0 + ((k % 901) as f32 * 0.013).sin() * 1700.123 - (k / 901) as f32 * 0.731 - 1800.0 }).collect();
        t.field_mut("elev_err").values = (0..n).map(|k| 0.5 + (k % 37) as f32 * 0.0731).collect();
        t.field_mut("flm").values = (0..n).map(|k| (k % 3) as f32).collect();
        let bytes = t.encode();
        assert_eq!(bytes[4], VERSION_EXACT);
        let back = Tile::decode(&bytes).unwrap();
        assert_eq!((back.lat0, back.lon0, back.dlat, back.dlon), (31.25, -7.75, sp, sp), "coordinates exact");
        for name in ["elev", "elev_err", "flm"] {
            let (a, b) = (&t.field(name).unwrap().values, &back.field(name).unwrap().values);
            assert!(a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()), "{name} bit for bit");
        }
        assert!(bytes.len() < n * 4 * 2, "{} bytes for {n} posts", bytes.len());
        // A weather tile is still version 2, as the browser reads it.
        assert_eq!(sample_tile().encode()[4], VERSION);
    }

    #[test]
    fn a_tile_knows_the_points_it_covers_across_the_dateline() {
        let t = Tile::new("GFS", 0, (-5.0, 175.0), (0.25, 0.25), (21, 21), vec![0], vec![]);
        assert!(t.covers(-2.0, 178.0));
        assert!(t.covers(-2.0, -180.0));
        assert!(!t.covers(-2.0, -179.0));
        assert!(!t.covers(1.0, 178.0));
    }
}
