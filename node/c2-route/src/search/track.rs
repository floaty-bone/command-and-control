//! The track pass (TRACK_PLAN step 3): before the corridor, on a long route in wind, a quick search across a corridor
//! far wider than it (two fifths of the distance) on a uniform mesh far coarser (about a fiftieth of the distance, at
//! most 64 km), through the forecast sampled at that spacing. It answers one question: is a detour worth flying, and
//! which way? A jet stream is hundreds of kilometres across and the global models a node holds are 13–25 km apart, so
//! the coarse mesh loses nothing that decides one; the narrow gaps it can't see are the fine pass's. Its route is the
//! spine the fine corridor bends along (`tube::Tube`), where it strays far enough from the line to need it.

use std::time::Instant;

use super::plan::{vehicle, window, Corridor, Request};
use super::{AirGrid, Outcome, Settings};
use crate::compile::{Constraints, Params};
use crate::geo::{Frame, Sd};
use crate::mesh::{self, Mesh, Spec};
use crate::settings::{Effective, Value};
use crate::tube::{simplify, Tube};

/// Routes from this long on take the track pass, metres: shorter ones' corridors already hold any detour worth flying.
pub const TRACK_MIN_M: f64 = 800_000.0;
/// The track pass's corridor is this share of the distance wide when auto (`track_width`).
pub const TRACK_WIDTH_SHARE: f64 = 0.4;
/// Its widest, metres.
pub const TRACK_MAX_WIDTH_M: f64 = 4_000_000.0;
/// Its spacing when auto (`track_spacing`): 2 km × 2ⁿ, the largest no more than the distance over this.
pub const TRACK_PER_LENGTH: f64 = 50.0;
/// Its coarsest spacing, metres.
pub const TRACK_MAX_SPACING_M: f64 = 64_000.0;
/// The share of the plan's budget the track pass may take.
pub const TRACK_SHARE: f64 = 0.15;
/// The track pass's forecast is sampled no finer than this, metres: the global models are 13–25 km apart.
pub const TRACK_AIR_MIN_M: f64 = 32_000.0;
/// The tube is this share of the straight corridor's width when auto (`tube_width`): centred on the track, it needs
/// less room either side than a corridor centred on the line.
pub const TUBE_SHARE: f64 = 0.5;
/// The tube is taken where the track strays from the line by more than this share of the straight corridor's
/// half-width: a track nearer the line is held by the straight corridor, which is planned exactly as before.
pub const TUBE_FROM_SHARE: f64 = 0.5;

/// What the track pass took and found.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub width_m: f64,
    pub spacing_m: f64,
    pub nodes: usize,
    pub levels: usize,
    pub compile_ms: f64,
    pub mesh_ms: f64,
    pub air_ms: f64,
    pub heuristic_ms: f64,
    /// All it took, ms.
    pub ms: f64,
    /// Its search, where it ran.
    pub outcome: Option<Outcome>,
    /// Its route in the frame, thinned: the spine a tube follows. None where it found none.
    pub spine: Option<Vec<Sd>>,
    /// How far its route strays from the line A–B at most, metres.
    pub off_m: f64,
    /// Why it didn't run, where it didn't (calm air).
    pub skipped: Option<String>,
}

fn num(e: &Effective, key: &str) -> Option<f64> {
    match e.get(key) {
        Some(Value::Num(n)) => Some(*n),
        _ => None,
    }
}

/// Whether a plan takes the track pass: `track` not off, the corridor's width auto, and the route long.
pub fn wanted(e: &Effective, length_m: f64) -> bool {
    !matches!(e.get("track"), Some(Value::Text(t)) if t == "off") && mesh::corridor_width(e).is_none() && length_m >= TRACK_MIN_M
}

/// Its corridor's width, metres: `track_width` (km), or auto.
pub fn width(e: &Effective, length_m: f64) -> f64 {
    num(e, "track_width").map_or((length_m * TRACK_WIDTH_SHARE).min(TRACK_MAX_WIDTH_M), |km| km * 1000.0)
}

/// Its spacing, metres: `track_spacing` (km), or auto.
pub fn spacing(e: &Effective, length_m: f64) -> f64 {
    num(e, "track_spacing").map_or_else(
        || {
            let mut m = mesh::LATERAL_M;
            while m * 2.0 <= (length_m / TRACK_PER_LENGTH).min(TRACK_MAX_SPACING_M) + 1e-6 {
                m *= 2.0;
            }
            m
        },
        |km| km * 1000.0,
    )
}

/// The tube's width, metres: `tube_width` (km), or half the straight corridor's first.
pub fn tube_width(e: &Effective, length_m: f64) -> f64 {
    num(e, "tube_width").map_or_else(|| TUBE_SHARE * mesh::auto_widths(length_m)[0], |km| km * 1000.0)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// The track pass, with `budget_ms` to search in.
pub fn run(r: &Request, settings: &Settings, budget_ms: f64) -> Track {
    let began = Instant::now();
    let frame = Frame::new(r.a, r.b);
    let (w, sp) = (width(r.settings, frame.length), spacing(r.settings, frame.length));
    let mut params = Params::from_settings(r.settings, &vehicle(r.model));
    // Coarse throughout: the terrain read every eighth of its spacing (the floor still errs high), the weather grid and
    // the zone index at its spacing.
    params.terrain_sample = params.terrain_sample.max(sp / 8.0);
    params.lateral_spacing = sp;
    params.fine_spacing = sp;
    // Levels twice the band step apart: the wind changes slowly with height, and the tube has every level.
    params.band_step *= 2.0;
    params.cruise_step = params.band_step;
    let win = window(r.settings, r.model, r.depart_ms);
    let tube = Tube::straight(frame.length, w);
    let mut out = Track {
        width_m: w,
        spacing_m: sp,
        nodes: 0,
        levels: 0,
        compile_ms: 0.0,
        mesh_ms: 0.0,
        air_ms: 0.0,
        heuristic_ms: 0.0,
        ms: 0.0,
        outcome: None,
        spine: None,
        off_m: 0.0,
        skipped: None,
    };
    // The air first, at its spacing: in calm air no detour is worth flying, and nothing else is built.
    let t = Instant::now();
    let air = AirGrid::build_in(&frame, tube.bbox(), &tube, r.winds, params.ceiling, params.band_step, win, sp.max(TRACK_AIR_MIN_M));
    out.air_ms = ms(t);
    if !air.held || air.max_wind_mps <= 0.0 {
        out.skipped = Some("calm".into());
        out.ms = ms(began);
        return out;
    }
    let t = Instant::now();
    let mut c = Constraints::compile_tube(frame.clone(), tube, params, win, r.inputs);
    // A join sampled every sixteenth of the spacing, not every 125 m: a 64 km join would take 512.
    c.step = c.step.max(sp / 16.0);
    out.compile_ms = ms(t);
    let t = Instant::now();
    let spec = Spec { lateral: sp, fine: sp, fine_radius: 0.0, open: sp, width: w, tube: None, max_nodes: mesh::MAX_NODES };
    let mesh = match Mesh::build(frame.clone(), &spec, &[]) {
        Ok(m) => m,
        Err(e) => {
            out.skipped = Some(e);
            out.ms = ms(began);
            return out;
        }
    };
    out.mesh_ms = ms(t);
    out.nodes = mesh.len();
    out.levels = c.levels.len() + c.floor_level as usize;
    let k = Corridor::from_parts(w, c, mesh, air);
    // Greedy from the first: it only has to say which way round, and in wind the exact search never finished in its
    // share (12 s on the Atlantic, then the greedy found it in 47 expansions).
    let s = Settings { budget_ms, horizon_ms: None, inflation: settings.inflation.max(super::plan::GREEDY_INFLATION), ..settings.clone() };
    let (heuristic_ms, _, o) = k.search(r, &s);
    out.heuristic_ms = heuristic_ms;
    if let Some(f) = &o.found {
        let pts: Vec<Sd> = f.visits.iter().map(|v| v.sd).collect();
        // Thinned to within a quarter of the tube's half-width: the fine pass has the rest of it to move in.
        let spine = simplify(&pts, tube_width(r.settings, frame.length) / 8.0);
        out.off_m = pts.iter().map(|p| p.d.abs()).fold(0.0, f64::max);
        out.spine = Some(spine);
    }
    out.outcome = Some(o);
    out.ms = ms(began);
    out
}

/// The tube a track's route asks for: along its spine, `tube_width` wide, where it strays from the line by more than
/// `TUBE_FROM_SHARE` of the straight corridor's half-width. `reach` is how far a join can cut a corner (the mesh's
/// coarsest spacing), for its margin.
pub fn tube_for(t: &Track, e: &Effective, length_m: f64, reach: f64) -> Option<Tube> {
    let spine = t.spine.clone()?;
    let w = tube_width(e, length_m);
    let straight_half = mesh::auto_widths(length_m)[0] / 2.0;
    (t.off_m > TUBE_FROM_SHARE * straight_half).then(|| Tube::along(spine, length_m, w, 3.0 * reach))
}
