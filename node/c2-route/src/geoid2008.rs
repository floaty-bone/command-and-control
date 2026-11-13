//! EGM2008, the geoid Copernicus GLO-30's heights are measured from (TERRAIN_PLAN.md step 1). Only the node that turns
//! GLO-30 into our heights reads it: GeographicLib's finest grid, `egm2008-1.pgm` (1′, 21600 × 10801, 467 MB, not
//! in git; `--egm2008 <file>`), read with GeographicLib's own cubic interpolation, ported from `Geoid.cpp`: a
//! least-squares cubic through a 12-point stencil, with constrained fits in the rows next to the poles. The grid's
//! header states its error against the full model: cubic 0.003 m at worst, 0.001 m RMS (bilinear would be 0.025 m).
//!
//! GLO-30's height above sea level by our geoid is `h + N_2008 − N_96` (`glo30_to_msl`): the ellipsoid height GLO-30
//! means, less EGM96 by the same grid every node and the browser convert aircraft heights with, so the clearance
//! between an aircraft and this terrain is the ellipsoid clearance whatever EGM96's grid error.

use std::sync::OnceLock;

/// The grid's samples: N = offset + scale × v.
pub struct Grid {
    width: usize,
    height: usize,
    offset: f64,
    scale: f64,
    /// Big-endian 16-bit samples, row 0 at 90°N, column 0 at 0°E.
    data: Vec<u8>,
}

static GRID: OnceLock<Grid> = OnceLock::new();

/// Reads the grid from its file, once. Errors if the file isn't GeographicLib's EGM2008 1′ PGM.
pub fn load(path: &std::path::Path) -> Result<(), String> {
    if GRID.get().is_some() {
        return Ok(());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("EGM2008 grid {}: {e}", path.display()))?;
    let grid = parse(bytes)?;
    let _ = GRID.set(grid);
    Ok(())
}

pub fn loaded() -> bool {
    GRID.get().is_some()
}

/// The PGM's header: `P5`, width, height, 65535, with `# Offset`, `# Scale` and `# Description` comments.
pub fn parse(pgm: Vec<u8>) -> Result<Grid, String> {
    let mut pos = 0;
    let mut tokens: Vec<String> = Vec::new();
    let (mut offset, mut scale, mut description) = (None, None, String::new());
    while tokens.len() < 4 {
        while pos < pgm.len() && pgm[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= pgm.len() {
            return Err("EGM2008 grid: header cut short".into());
        }
        if pgm[pos] == b'#' {
            let end = pos + pgm[pos..].iter().position(|&c| c == b'\n').ok_or("EGM2008 grid: header cut short")?;
            let line = String::from_utf8_lossy(&pgm[pos + 1..end]).trim().to_string();
            if let Some(v) = line.strip_prefix("Offset") {
                offset = v.trim().parse().ok();
            } else if let Some(v) = line.strip_prefix("Scale") {
                scale = v.trim().parse().ok();
            } else if let Some(v) = line.strip_prefix("Description") {
                description = v.trim().to_string();
            }
            pos = end + 1;
            continue;
        }
        let end = pos + pgm[pos..].iter().position(|c| c.is_ascii_whitespace()).ok_or("EGM2008 grid: header cut short")?;
        tokens.push(String::from_utf8_lossy(&pgm[pos..end]).into_owned());
        pos = end;
    }
    if tokens[0] != "P5" || tokens[3] != "65535" {
        return Err("EGM2008 grid: not a 16-bit binary PGM".into());
    }
    if !description.contains("EGM2008") {
        return Err(format!("EGM2008 grid: it says it is {description:?}"));
    }
    let width: usize = tokens[1].parse().map_err(|_| "EGM2008 grid: width")?;
    let height: usize = tokens[2].parse().map_err(|_| "EGM2008 grid: height")?;
    let start = pos + 1;
    if pgm.len() - start != 2 * width * height {
        return Err("EGM2008 grid: the samples are cut short".into());
    }
    let mut data = pgm;
    data.drain(..start);
    Ok(Grid {
        width,
        height,
        offset: offset.ok_or("EGM2008 grid: no # Offset")?,
        scale: scale.ok_or("EGM2008 grid: no # Scale")?,
        data,
    })
}

// GeographicLib's transfer matrices (Geoid.cpp): a cubic fitted to the 12-point stencil
//      .  1  1  .
//      1  2  2  1      (weights; x across, y down from the cell's north-west sample)
//      1  2  2  1
//      .  1  1  .
// in the middle of the grid, and constrained so the height doesn't depend on longitude at the north (c3n) and south
// (c3s) poles. Rows: the 12 samples in the order `height` reads them; columns: the 10 terms.
const C0: f64 = 240.0;
#[rustfmt::skip]
const C3: [i32; 120] = [
      9, -18, -88,    0,  96,   90,   0,   0, -60, -20,
     -9,  18,   8,    0, -96,   30,   0,   0,  60, -20,
      9, -88, -18,   90,  96,    0, -20, -60,   0,   0,
    186, -42, -42, -150, -96, -150,  60,  60,  60,  60,
     54, 162, -78,   30, -24,  -90, -60,  60, -60,  60,
     -9, -32,  18,   30,  24,    0,  20, -60,   0,   0,
     -9,   8,  18,   30, -96,    0, -20,  60,   0,   0,
     54, -78, 162,  -90, -24,   30,  60, -60,  60, -60,
    -54,  78,  78,   90, 144,   90, -60, -60, -60, -60,
      9,  -8, -18,  -30, -24,    0,  20,  60,   0,   0,
     -9,  18, -32,    0,  24,   30,   0,   0, -60,  20,
      9, -18,  -8,    0, -24,  -30,   0,   0,  60,  20,
];
const C0N: f64 = 372.0;
#[rustfmt::skip]
const C3N: [i32; 120] = [
      0, 0, -131, 0,  138,  144, 0,   0, -102, -31,
      0, 0,    7, 0, -138,   42, 0,   0,  102, -31,
     62, 0,  -31, 0,    0,  -62, 0,   0,    0,  31,
    124, 0,  -62, 0,    0, -124, 0,   0,    0,  62,
    124, 0,  -62, 0,    0, -124, 0,   0,    0,  62,
     62, 0,  -31, 0,    0,  -62, 0,   0,    0,  31,
      0, 0,   45, 0, -183,   -9, 0,  93,   18,   0,
      0, 0,  216, 0,   33,   87, 0, -93,   12, -93,
      0, 0,  156, 0,  153,   99, 0, -93,  -12, -93,
      0, 0,  -45, 0,   -3,    9, 0,  93,  -18,   0,
      0, 0,  -55, 0,   48,   42, 0,   0,  -84,  31,
      0, 0,   -7, 0,  -48,  -42, 0,   0,   84,  31,
];
const C0S: f64 = 372.0;
#[rustfmt::skip]
const C3S: [i32; 120] = [
     18,  -36, -122,   0,  120,  135, 0,   0,  -84, -31,
    -18,   36,   -2,   0, -120,   51, 0,   0,   84, -31,
     36, -165,  -27,  93,  147,   -9, 0, -93,   18,   0,
    210,   45, -111, -93,  -57, -192, 0,  93,   12,  93,
    162,  141,  -75, -93, -129, -180, 0,  93,  -12,  93,
    -36,  -21,   27,  93,   39,    9, 0, -93,  -18,   0,
      0,    0,   62,   0,    0,   31, 0,   0,    0, -31,
      0,    0,  124,   0,    0,   62, 0,   0,    0, -62,
      0,    0,  124,   0,    0,   62, 0,   0,    0, -62,
      0,    0,   62,   0,    0,   31, 0,   0,    0, -31,
    -18,   36,  -64,   0,   66,   51, 0,   0, -102,  31,
     18,  -36,    2,   0,  -66,  -51, 0,   0,  102,  31,
];

impl Grid {
    /// A raw sample, as GeographicLib's `rawval`: longitude wrapped, and a row past a pole reflected to the other
    /// side of it, half way round.
    fn raw(&self, ix: i64, iy: i64) -> f64 {
        let (w, h) = (self.width as i64, self.height as i64);
        let mut ix = ix.rem_euclid(w);
        let mut iy = iy;
        if iy < 0 || iy >= h {
            iy = if iy < 0 { -iy } else { 2 * (h - 1) - iy };
            ix = (ix + if ix < w / 2 { 1 } else { -1 } * (w / 2)).rem_euclid(w);
        }
        let i = 2 * (iy as usize * self.width + ix as usize);
        f64::from(u16::from_be_bytes([self.data[i], self.data[i + 1]]))
    }

    /// N at a point, metres: GeographicLib's `Geoid::height` with cubic interpolation.
    pub fn height(&self, lat: f64, lon: f64) -> f64 {
        let lat = lat.clamp(-90.0, 90.0);
        let lon = (lon + 180.0).rem_euclid(360.0) - 180.0;
        let (w, h) = (self.width as i64, self.height as i64);
        let mut fx = lon * self.width as f64 / 360.0;
        let mut fy = -lat * (self.height - 1) as f64 / 180.0;
        let mut ix = fx.floor() as i64;
        let mut iy = ((h - 1) / 2 - 1).min(fy.floor() as i64);
        fx -= ix as f64;
        fy -= iy as f64;
        iy += (h - 1) / 2;
        if ix < 0 {
            ix += w;
        } else if ix >= w {
            ix -= w;
        }
        let v = [
            self.raw(ix, iy - 1),
            self.raw(ix + 1, iy - 1),
            self.raw(ix - 1, iy),
            self.raw(ix, iy),
            self.raw(ix + 1, iy),
            self.raw(ix + 2, iy),
            self.raw(ix - 1, iy + 1),
            self.raw(ix, iy + 1),
            self.raw(ix + 1, iy + 1),
            self.raw(ix + 2, iy + 1),
            self.raw(ix, iy + 2),
            self.raw(ix + 1, iy + 2),
        ];
        let (c3, c0) = if iy == 0 {
            (&C3N, C0N)
        } else if iy == h - 2 {
            (&C3S, C0S)
        } else {
            (&C3, C0)
        };
        let mut t = [0.0f64; 10];
        for (i, ti) in t.iter_mut().enumerate() {
            for (j, vj) in v.iter().enumerate() {
                *ti += vj * f64::from(c3[10 * j + i]);
            }
            *ti /= c0;
        }
        let c = t[0]
            + fx * (t[1] + fx * (t[3] + fx * t[6]))
            + fy * (t[2] + fx * (t[4] + fx * t[7]) + fy * (t[5] + fx * t[8] + fy * t[9]));
        self.offset + self.scale * c
    }

    /// N bilinearly, for comparing with the cubic (the grid's stated bilinear error is 0.025 m at worst).
    pub fn bilinear(&self, lat: f64, lon: f64) -> f64 {
        let fx = lon.rem_euclid(360.0) * self.width as f64 / 360.0;
        let fy = (90.0 - lat.clamp(-90.0, 90.0)) * (self.height - 1) as f64 / 180.0;
        let (ix, iy) = (fx.floor() as i64, (fy.floor() as i64).min(self.height as i64 - 2));
        let (tx, ty) = (fx - ix as f64, fy - iy as f64);
        let top = self.raw(ix, iy) * (1.0 - tx) + self.raw(ix + 1, iy) * tx;
        let bottom = self.raw(ix, iy + 1) * (1.0 - tx) + self.raw(ix + 1, iy + 1) * tx;
        self.offset + self.scale * (top * (1.0 - ty) + bottom * ty)
    }
}

/// N by EGM2008 at a point, metres; None before `load`.
pub fn undulation(lat: f64, lon: f64) -> Option<f64> {
    GRID.get().map(|g| g.height(lat, lon))
}

/// A GLO-30 height (above EGM2008) as a height above sea level by EGM96, ours. None before `load`.
pub fn glo30_to_msl(lat: f64, lon: f64, h: f64) -> Option<f64> {
    Some(h + undulation(lat, lon)? - crate::geoid::undulation(lat, lon))
}
