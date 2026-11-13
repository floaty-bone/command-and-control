//! Copernicus DEM GLO-30 (TERRAIN_PLAN.md): its 1° tiles read exactly as published. A tile is a folder on AWS
//! (`s3://copernicus-dem-30m`) holding the heights (`…_DEM.tif`: Float32, metres above the EGM2008 geoid) and, in
//! `AUXFILES`, GLO-30's own account of them: the height error map (`_HEM`, Float32, metres), and the editing, filling
//! and water body masks (`_EDM`, `_FLM`, `_WBM`, bytes of GLO-30's codes). Nothing here changes a value: every post is
//! the Float32 or byte the file holds.
//!
//! The posts: pixel-is-point (GeoKey 1025 = 2), the first at the tile's north-west corner (the tie point, e.g.
//! 32°N 8°W for `N31_00_W008_00`), then every 1″ south and every 1″ east up to 50° (wider further north: the file's
//! width says). So a tile holds latitudes (south, north] and longitudes [west, east): its south row and east column
//! are its neighbours' first ones.

use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::tags::Tag;

/// The parts of a tile, by their file suffix: the heights and the four auxiliary layers.
pub const PARTS: [Part; 5] = [Part::Dem, Part::Hem, Part::Edm, Part::Flm, Part::Wbm];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Dem,
    Hem,
    Edm,
    Flm,
    Wbm,
}

impl Part {
    pub fn suffix(self) -> &'static str {
        match self {
            Part::Dem => "DEM",
            Part::Hem => "HEM",
            Part::Edm => "EDM",
            Part::Flm => "FLM",
            Part::Wbm => "WBM",
        }
    }

    /// The `c2-wx` field a square carries it as.
    pub fn field(self) -> &'static str {
        match self {
            Part::Dem => "elev",
            Part::Hem => "elev_err",
            Part::Edm => "edm",
            Part::Flm => "flm",
            Part::Wbm => "wbm",
        }
    }

    /// Its path in the tile's folder, from the folder's name (`Copernicus_DSM_COG_10_N31_00_W008_00_DEM`).
    pub fn path(self, name: &str) -> String {
        let folder = folder(name);
        match self {
            Part::Dem => format!("{folder}/{folder}.tif"),
            p => format!("{folder}/AUXFILES/Copernicus_DSM_COG_10_{name}_{}.tif", p.suffix()),
        }
    }
}

/// A tile's name from its south-west corner: `N31_00_W008_00`.
pub fn name(lat0: i32, lon0: i32) -> String {
    format!(
        "{}{:02}_00_{}{:03}_00",
        if lat0 < 0 { 'S' } else { 'N' },
        lat0.unsigned_abs(),
        if lon0 < 0 { 'W' } else { 'E' },
        lon0.unsigned_abs()
    )
}

/// The folder a tile's files are in on AWS.
pub fn folder(name: &str) -> String {
    format!("Copernicus_DSM_COG_10_{name}_DEM")
}

/// One layer of a tile: its posts, row 0 the northernmost, as the file holds them.
#[derive(Debug, Clone, PartialEq)]
pub struct Raster {
    /// The first post: the north-west one.
    pub north: f64,
    pub west: f64,
    /// Between posts, degrees.
    pub dlat: f64,
    pub dlon: f64,
    pub width: usize,
    pub height: usize,
    /// `height` rows of `width`, north to south, west to east.
    pub values: Vec<f32>,
}

impl Raster {
    /// The post at row `r` (from the north), column `c` (from the west).
    pub fn at(&self, r: usize, c: usize) -> f32 {
        self.values[r * self.width + c]
    }
}

/// A layer's file read: Float32 or bytes, pixel-is-point, north up, its posts' place from its tags.
pub fn decode(bytes: &[u8]) -> Result<Raster, String> {
    let mut d = Decoder::new(std::io::Cursor::new(bytes)).map_err(|e| format!("GLO-30: {e}"))?.with_limits(Limits::unlimited());
    let (w, h) = d.dimensions().map_err(|e| format!("GLO-30: {e}"))?;
    let scale = d.get_tag_f64_vec(Tag::Unknown(33550)).map_err(|e| format!("GLO-30: no pixel scale: {e}"))?;
    let tie = d.get_tag_f64_vec(Tag::Unknown(33922)).map_err(|e| format!("GLO-30: no tie point: {e}"))?;
    let keys = d.get_tag_u16_vec(Tag::Unknown(34735)).map_err(|e| format!("GLO-30: no GeoKeys: {e}"))?;
    if scale.len() < 2 || tie.len() < 6 || tie[0] != 0.0 || tie[1] != 0.0 {
        return Err("GLO-30: the tie point isn't the first post".into());
    }
    // GeoKeys: a header of four, then (key, location, count, value) fours. 1025 is the raster type: 2, a point.
    let raster_type = keys.get(4..).unwrap_or(&[]).chunks_exact(4).find(|k| k[0] == 1025).map(|k| k[3]);
    if raster_type != Some(2) {
        return Err(format!("GLO-30: raster type {raster_type:?}, not pixel-is-point"));
    }
    let values: Vec<f32> = match d.read_image().map_err(|e| format!("GLO-30: {e}"))? {
        DecodingResult::F32(v) => v,
        // Mask codes: small whole numbers, which a Float32 holds exactly.
        DecodingResult::U8(v) => v.into_iter().map(f32::from).collect(),
        _ => return Err("GLO-30: neither Float32 nor bytes".into()),
    };
    let (width, height) = (w as usize, h as usize);
    if values.len() != width * height {
        return Err("GLO-30: more than one band".into());
    }
    Ok(Raster { north: tie[4], west: tie[3], dlat: scale[1], dlon: scale[0], width, height, values })
}

/// Small GeoTIFFs placed as GLO-30's are, for tests here and in the store.
#[cfg(test)]
pub(crate) mod test_files {
    use tiff::encoder::{colortype, Compression, DeflateLevel, TiffEncoder};
    use tiff::tags::Tag;

    fn tags<W: std::io::Write + std::io::Seek, C: colortype::ColorType, K: tiff::encoder::TiffKind>(
        img: &mut tiff::encoder::ImageEncoder<'_, W, C, K>,
        north: f64,
        west: f64,
        raster_type: u16,
    ) {
        img.encoder().write_tag(Tag::Unknown(33550), &[1.0 / 3600.0, 1.0 / 3600.0, 0.0][..]).unwrap();
        img.encoder().write_tag(Tag::Unknown(33922), &[0.0, 0.0, 0.0, west, north, 0.0][..]).unwrap();
        img.encoder().write_tag(Tag::Unknown(34735), &[1u16, 1, 0, 2, 1024, 0, 1, 2, 1025, 0, 1, raster_type][..]).unwrap();
    }

    /// Float32, DEFLATE, pixel-is-point (`raster_type` 2), first post at 32°N 8°W. (The tiff crate can't write the
    /// floating-point predictor GLO-30 uses; a real tile is checked against an independent reader instead.)
    pub fn glo30_like(values: &[f32], w: u32, h: u32, raster_type: u16) -> Vec<u8> {
        floats_at(values, w, h, 32.0, -8.0, raster_type)
    }

    pub fn floats_at(values: &[f32], w: u32, h: u32, north: f64, west: f64, raster_type: u16) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut out).unwrap().with_compression(Compression::Deflate(DeflateLevel::default()));
        let mut img = enc.new_image::<colortype::Gray32Float>(w, h).unwrap();
        tags(&mut img, north, west, raster_type);
        img.write_data(values).unwrap();
        out.into_inner()
    }

    pub fn bytes_at(values: &[u8], w: u32, h: u32, north: f64, west: f64) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut out).unwrap().with_compression(Compression::Deflate(DeflateLevel::default()));
        let mut img = enc.new_image::<colortype::Gray8>(w, h).unwrap();
        tags(&mut img, north, west, 2);
        img.write_data(values).unwrap();
        out.into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_paths_are_as_on_aws() {
        assert_eq!(name(31, -8), "N31_00_W008_00");
        assert_eq!(name(-1, 0), "S01_00_E000_00");
        assert_eq!(name(0, 179), "N00_00_E179_00");
        assert_eq!(
            Part::Dem.path(&name(31, -8)),
            "Copernicus_DSM_COG_10_N31_00_W008_00_DEM/Copernicus_DSM_COG_10_N31_00_W008_00_DEM.tif"
        );
        assert_eq!(
            Part::Hem.path(&name(31, -8)),
            "Copernicus_DSM_COG_10_N31_00_W008_00_DEM/AUXFILES/Copernicus_DSM_COG_10_N31_00_W008_00_HEM.tif"
        );
    }

    use super::test_files::glo30_like;

    #[test]
    fn a_float_tile_is_read_bit_for_bit_and_placed_by_its_tags() {
        let (w, h) = (37u32, 23u32);
        let values: Vec<f32> = (0..w * h).map(|k| 1234.567_8 + (k as f32 * 0.37).sin() * 900.0 - if k == 3 { 3000.0 } else { 0.0 }).collect();
        let r = decode(&glo30_like(&values, w, h, 2)).unwrap();
        assert_eq!((r.width, r.height, r.north, r.west), (37, 23, 32.0, -8.0));
        assert_eq!(r.dlat, 1.0 / 3600.0);
        assert!(r.values.iter().zip(&values).all(|(a, b)| a.to_bits() == b.to_bits()));
        assert!(decode(&glo30_like(&values, w, h, 1)).unwrap_err().contains("pixel-is-point"), "pixel-is-area refused");
    }
}
