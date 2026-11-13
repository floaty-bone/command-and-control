//! Weather tiles (WEATHER_PLAN.md): the compact 4D grid a node holds for its reach, and how to sample it.
//!
//! The gateway decodes a model run's GRIB2 once and cuts it into tiles: a square of the globe on a fixed lattice,
//! one model run, a block of forecast hours, every field, quantised to 16 bits and deflated. A tile is an object
//! in the node's store, fetched by the nodes whose reach it covers. Everything here is plain arithmetic with no
//! I/O, so a planner on the companion computer links this crate and reads the same numbers the node does.
//!
//! The format (`docs/reference/WEATHER_ONBOARD.md` describes it for other languages), little-endian:
//!
//! ```text
//! "C2WX" · version u8 = 2 · deflate(body)
//! body: model str · run_ms i64 · lat0 f32 · lon0 f32 · dlat f32 · dlon f32 · nlat u16 · nlon u16
//!       nsteps u16 · step_hours u16[nsteps]
//!       nlevels u16 · levels_hpa u16[nlevels]               (pressure levels, the surface is not one)
//!       nfields u16 · per field: name str · unit str · per_level u8 · scale f32 · offset f32 · has_missing u8
//!       then, field by field, its n = nsteps × (per_level ? nlevels : 1) × nlat × nlon values:
//!         a bitmap of the missing ones, ⌈n/8⌉ bytes, bit k%8 of byte k/8 (only if has_missing)
//!         n low bytes, then n high bytes, of each value's code: zigzag(q − prediction) as u16
//! str: u8 length · UTF-8
//! ```
//!
//! Rows run south to north from `lat0`, columns west to east from `lon0`; values `[step][level][lat][lon]`. A
//! value is `offset + scale * q`, q an i16. Its prediction is the q before it in its row, or for a row's first
//! the q above it, or 0 for a plane's first (each step and level is a plane); a missing value's q is its
//! prediction. `scale` is the field's precision (`FIELDS`) unless its range needs more than 16 bits.
//!
//! Version 3 (a tile with an exact field: terrain heights, TERRAIN_PLAN.md) differs in three places: lat0, lon0,
//! dlat and dlon are f64; each field's head has a kind u8 after per_level (0 quantised as above, 1 exact); and an
//! exact field's values are its f32 bit patterns, each predicted as above (bits before it in its row, above it for a
//! row's first, 0 for a plane's first), the u32 difference zigzagged, written as four planes of n bytes, lowest byte
//! first. An exact field has has_missing 0 (a NaN is in its bits); its scale and offset are unused. A tile with no
//! exact field is written as version 2.

pub mod derive;
pub mod sample;
mod tile;

pub use sample::{ground, Sample, Tiles};
pub use tile::{Field, Tile, TileError, MISSING};

/// The fields a tile may carry, with their units, whether on every level, and the precision they are kept to
/// (finer than any model's own accuracy): what every model's parameters are mapped to.
pub const FIELDS: &[(&str, &str, bool, f32)] = &[
    // On every pressure level.
    ("u", "m/s", true, 0.05),
    ("v", "m/s", true, 0.05),
    ("t", "K", true, 0.05),
    ("rh", "%", true, 0.5),
    ("gh", "m", true, 0.5),
    ("w", "Pa/s", true, 0.005),
    ("cc", "%", true, 0.5),
    ("ice", "index", true, 1.0),
    ("edr", "m2/3/s", true, 0.002),
    // Ellrod's index, as tiles before EDR carried it.
    ("turb", "1e-7/s2", true, 0.05),
    // Once, at or for the surface.
    ("u10", "m/s", false, 0.05),
    ("v10", "m/s", false, 0.05),
    ("gust", "m/s", false, 0.05),
    ("t2", "K", false, 0.05),
    ("vis", "m", false, 10.0),
    ("lcc", "%", false, 0.5),
    ("mcc", "%", false, 0.5),
    ("hcc", "%", false, 0.5),
    ("tcc", "%", false, 0.5),
    ("ceil", "m", false, 5.0),
    ("cape", "J/kg", false, 1.0),
    ("prate", "mm/h", false, 0.01),
    ("pmsl", "hPa", false, 0.05),
    ("frz", "m", false, 1.0),
    ("orog", "m", false, 1.0),
    ("ts", "index", false, 1.0),
    // Radar reflectivity, observed (MRMS, OPERA), estimated from a rain rate (H SAF) or simulated by a model (REFC).
    ("dbz", "dBZ", false, 0.5),
    // Tops (WEATHER_PLAN.md step 4), metres above sea level: MRMS's echo tops (18 dBZ) observed over the US, and the
    // model's cloud tops (the highest of its cloud layers' tops) everywhere.
    ("etop", "m", false, 10.0),
    ("ctop", "m", false, 10.0),
    // Terrain (TERRAIN_PLAN.md): heights in metres above mean sea level, kept exact (precision 0: every value bit for
    // bit, never quantised), and with GLO-30 its own uncertainty beside them, as it gives it: the height error map
    // (`elev_err`, m, exact), and its editing, filling and water body masks (`edm`, `flm`, `wbm`: GLO-30's codes).
    ("elev", "m", false, 0.0),
    ("elev_err", "m", false, 0.0),
    ("edm", "index", false, 1.0),
    ("flm", "index", false, 1.0),
    ("wbm", "index", false, 1.0),
];

/// A terrain tile's model name: one step, no levels; `elev`, and with GLO-30 its masks.
pub const TERRAIN: &str = "TERRAIN";

/// Whether a field is kept exact (precision 0) rather than quantised.
pub fn is_exact(name: &str) -> bool {
    FIELDS.iter().any(|f| f.0 == name && f.3 == 0.0)
}

/// Whether a field is on every level, by name.
pub fn per_level(name: &str) -> Option<bool> {
    FIELDS.iter().find(|f| f.0 == name).map(|f| f.2)
}

/// The precision a field is kept to; an unknown one, a thousandth.
pub fn precision_of(name: &str) -> f32 {
    FIELDS.iter().find(|f| f.0 == name).map_or(0.001, |f| f.3)
}

/// The unit a field is kept in.
pub fn unit_of(name: &str) -> &'static str {
    FIELDS.iter().find(|f| f.0 == name).map_or("", |f| f.1)
}

/// The square of the lattice a point is in: tiles are `size` degrees, aligned on multiples of it from 90° S and
/// 180° W, so every node cuts the same ones.
pub fn tile_origin(lat: f64, lon: f64, size: f64) -> (f64, f64) {
    let lat = lat.clamp(-90.0, 90.0 - 1e-9);
    let lon = wrap_lon(lon);
    (
        ((lat + 90.0) / size).floor() * size - 90.0,
        ((lon + 180.0) / size).floor() * size - 180.0,
    )
}

/// A longitude in [-180, 180).
pub fn wrap_lon(lon: f64) -> f64 {
    (lon + 180.0).rem_euclid(360.0) - 180.0
}
