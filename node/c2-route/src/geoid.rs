//! The geoid: how far mean sea level is above the WGS-84 ellipsoid, N, so that height above sea level = HAE − N
//! (GEODESY_PLAN step 1). EGM96 on a 15′ grid (`geodesy/egm96-15.pgm`, GeographicLib's distribution), read
//! bilinearly: 0.04 m RMS, 1.15 m at worst. The browser and the simulator read the same file
//! (`frontend/src/data/geoid.ts`).
//!
//! Inside, every height is above sea level; a `Position` on the wire is HAE. Convert where one crosses.

use std::sync::OnceLock;

const PGM: &[u8] = include_bytes!("../../../geodesy/egm96-15.pgm");

struct Grid {
    width: usize,
    height: usize,
    offset: f64,
    scale: f64,
    /// Big-endian 16-bit samples, row 0 at 90°N, column 0 at 0°E.
    data: &'static [u8],
}

impl Grid {
    fn at(&self, row: usize, col: usize) -> f64 {
        let i = 2 * (row * self.width + col);
        self.offset + self.scale * u16::from_be_bytes([self.data[i], self.data[i + 1]]) as f64
    }
}

/// The PGM's header: its size, the `# Offset` and `# Scale` comments, and where the samples start.
fn parse(pgm: &'static [u8]) -> Grid {
    let mut pos = 0;
    let mut tokens: Vec<String> = Vec::new();
    let (mut offset, mut scale) = (None, None);
    // Four tokens (P5, width, height, maxval), comments between them; one whitespace byte after the last.
    while tokens.len() < 4 {
        while pgm[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pgm[pos] == b'#' {
            let end = pos + pgm[pos..].iter().position(|&c| c == b'\n').expect("a comment ends");
            let line = std::str::from_utf8(&pgm[pos + 1..end]).expect("ASCII").trim();
            if let Some(v) = line.strip_prefix("Offset") {
                offset = v.trim().parse().ok();
            }
            if let Some(v) = line.strip_prefix("Scale") {
                scale = v.trim().parse().ok();
            }
            pos = end + 1;
            continue;
        }
        let end = pos + pgm[pos..].iter().position(|c| c.is_ascii_whitespace()).expect("a token ends");
        tokens.push(String::from_utf8_lossy(&pgm[pos..end]).into_owned());
        pos = end;
    }
    assert_eq!(tokens[0], "P5", "a binary PGM");
    let (width, height) = (tokens[1].parse().expect("width"), tokens[2].parse().expect("height"));
    assert_eq!(tokens[3], "65535", "16-bit samples");
    let data = &pgm[pos + 1..];
    assert_eq!(data.len(), 2 * width * height, "the whole grid");
    Grid { width, height, offset: offset.expect("# Offset"), scale: scale.expect("# Scale"), data }
}

fn grid() -> &'static Grid {
    static G: OnceLock<Grid> = OnceLock::new();
    G.get_or_init(|| parse(PGM))
}

/// The geoid's height above the WGS-84 ellipsoid at a point, metres: bilinear between the grid's four nearest
/// samples, longitude wrapped, latitude held to ±90°.
pub fn undulation(lat: f64, lon: f64) -> f64 {
    let g = grid();
    let step_x = 360.0 / g.width as f64;
    let step_y = 180.0 / (g.height - 1) as f64;
    let fx = lon.rem_euclid(360.0) / step_x;
    let fy = (90.0 - lat.clamp(-90.0, 90.0)) / step_y;
    let (ix, iy) = (fx.floor() as usize % g.width, (fy.floor() as usize).min(g.height - 2));
    let (tx, ty) = (fx - fx.floor(), fy - iy as f64);
    let ix1 = (ix + 1) % g.width;
    let top = g.at(iy, ix) * (1.0 - tx) + g.at(iy, ix1) * tx;
    let bottom = g.at(iy + 1, ix) * (1.0 - tx) + g.at(iy + 1, ix1) * tx;
    top * (1.0 - ty) + bottom * ty
}

/// Height above mean sea level of a height above the ellipsoid.
pub fn msl(lat: f64, lon: f64, hae: f64) -> f64 {
    hae - undulation(lat, lon)
}

/// Height above the ellipsoid of a height above mean sea level.
pub fn hae(lat: f64, lon: f64, msl: f64) -> f64 {
    msl + undulation(lat, lon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_reads_as_its_header_says() {
        let g = grid();
        assert_eq!((g.width, g.height, g.offset, g.scale), (1440, 721, -108.0, 0.003));
    }

    #[test]
    fn known_places() {
        // The geoid's deepest low, south of India, and its highest high, over New Guinea (EGM96: −106.99, +85.39 at
        // the 15′ grid's samples).
        let g = grid();
        let (mut lo, mut hi) = ((f64::INFINITY, 0, 0), (f64::NEG_INFINITY, 0, 0));
        for r in 0..g.height {
            for c in 0..g.width {
                let v = g.at(r, c);
                if v < lo.0 {
                    lo = (v, r, c);
                }
                if v > hi.0 {
                    hi = (v, r, c);
                }
            }
        }
        let place = |(_, r, c): (f64, usize, usize)| (90.0 - r as f64 * 0.25, c as f64 * 0.25);
        assert!((lo.0 + 106.99).abs() < 0.05 && (hi.0 - 85.39).abs() < 0.05, "{lo:?} {hi:?}");
        let (la, lo_) = place(lo);
        assert!((la - 4.75).abs() <= 1.0 && (lo_ - 78.75).abs() <= 1.0, "low at {la}, {lo_}");
        let (la, lo_) = place(hi);
        assert!((la + 8.25).abs() <= 1.0 && (lo_ - 147.25).abs() <= 1.0, "high at {la}, {lo_}");
        // GeographicLib's documented point, Timbuktu (16°46′33″N 3°00′34″W): 28.7068 m by egm96-5 and cubic; the
        // 15′ grid read bilinearly is within its stated worst error.
        let n = undulation(16.0 + 46.0 / 60.0 + 33.0 / 3600.0, -(3.0 + 34.0 / 3600.0));
        assert!((n - 28.7068).abs() < 1.152, "{n}");
        // At a sample the value is the sample's; both poles are one value round the circle.
        assert!((undulation(lo_from(lo).0, lo_from(lo).1) - lo.0).abs() < 1e-9);
        let north: Vec<f64> = (0..8).map(|k| undulation(90.0, k as f64 * 45.0)).collect();
        assert!(north.iter().all(|v| (v - north[0]).abs() < 1e-9), "{north:?}");
        assert!((undulation(-90.0, 10.0) - undulation(-90.0, -170.0)).abs() < 1e-9);
    }

    fn lo_from((_, r, c): (f64, usize, usize)) -> (f64, f64) {
        (90.0 - r as f64 * 0.25, c as f64 * 0.25)
    }

    #[test]
    fn the_antimeridian_and_the_round_trip() {
        // 180°E and 180°W are the same column; just either side of it the value moves smoothly.
        assert!((undulation(10.0, 180.0) - undulation(10.0, -180.0)).abs() < 1e-9);
        assert!((undulation(10.0, 179.999) - undulation(10.0, -179.999)).abs() < 0.01);
        // −0.1° is 359.9°, in the last column's cell, joined to column 0.
        assert!((undulation(0.0, -0.1) - undulation(0.0, 359.9)).abs() < 1e-9);
        for (lat, lon, h) in [(31.5, -7.9, 1000.0), (49.7, -73.9, 300.0), (-45.0, 170.0, 0.0)] {
            assert!((hae(lat, lon, msl(lat, lon, h)) - h).abs() < 1e-9);
        }
        // Morocco's High Atlas: the sea is about 45–50 m over the ellipsoid there.
        let n = undulation(31.5, -7.9);
        assert!((40.0..55.0).contains(&n), "{n}");
    }
}
