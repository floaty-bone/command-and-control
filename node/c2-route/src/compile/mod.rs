//! The compiled constraints (ROUTE_PLANNING_PLAN step 3.1, the survey's layer 0): everything a route must not do
//! and everything it pays for, as volumes in the planner's frame with their levels and times, asked at any point,
//! height and time (`Constraints::at`) or along a leg (`Constraints::leg`).
//!
//! | Input | Hard | Costed |
//! | ----- | ---- | ------ |
//! | Keep-out zone | inside, or within `zone_buffer` (and `ZONE_VERTICAL_BUFFER_MAX` above and below) | within `zone_soft_band` beyond |
//! | Keep-in zone | outside every active one, or within `zone_buffer` of its edge | within `zone_soft_band` inside that |
//! | Watch zone | | inside (`zone_soft_cost`) |
//! | SIGMET, AIRMET, G-AIRMET | | left out: aircraft fly in them; the models, cells and reports decide |
//! | Pilot report | | `PIREP_RADIUS_M` round it at its levels: icing, turbulence, thunderstorms at the convection cost, wind shear as gust |
//! | Storm cell (RDT) | within `convective_standoff`, to `CONVECTIVE_TOP_MARGIN_M` over its top, moving | within `convective_soft_band` beyond |
//! | The models | icing and turbulence past the tolerance, wind past `wind_limit`, gust past `gust_limit` | icing and turbulence within it, gust over 70% of the limit, rain or snow |
//! | Terrain | under the floor: the highest ground within `terrain_clearance_radius` plus `terrain_clearance`, or `floor` above the ground | |
//! | Ceiling | above `ceiling` (the vehicle's, or lower) | |
//! | Threat | (exposure, the search's to judge) inside its ring plus `threat_buffer`, up to its ceiling, growing at its speed since seen; a line-of-sight one not where the ground hides from it (`mask`), while it can't have moved `mask::MOVE_M` | |
//!
//! Volumes are found through a grid index over the corridor; keep-ins, which bind everywhere, are always asked.
//! The compile is plain data with no wire types: the node maps zones, the briefing, threats, its weather and its
//! terrain onto `Inputs`.

pub mod terrain;
pub mod weather;

use std::sync::Arc;

use crate::geo::{Frame, LatLon, Sd};
use crate::mask::{Masks, SharedGround, Viewshed, DEFAULT_ANTENNA_M, MOVE_M};
use crate::settings::{Effective, Value};
use crate::shape::{Bbox, Metric, Shape};

/// A keep-out's buffer above and below is its `zone_buffer`, up to this: airspace is stacked closer vertically
/// than across (about 500 ft).
pub const ZONE_VERTICAL_BUFFER_MAX: f64 = 150.0;
/// How far over a storm cell's top it still counts (about 5,000 ft).
pub const CONVECTIVE_TOP_MARGIN_M: f64 = 1500.0;
/// The radius a pilot report at a point is taken to cover.
pub const PIREP_RADIUS_M: f64 = 10_000.0;
/// Gust above this share of the limit is costed.
pub const GUST_SOFT_SHARE: f64 = 0.7;
/// Rain or snow above this rate is costed, mm/h.
pub const PRECIP_SOFT_MM_H: f64 = 0.1;

/// The icing scale: a report may say trace, a model's index can't.
pub const ICE_NONE: u8 = 0;
pub const ICE_TRACE: u8 = 1;
pub const ICE_LIGHT: u8 = 2;
pub const ICE_MODERATE: u8 = 3;
pub const ICE_SEVERE: u8 = 4;
/// The turbulence scale.
pub const TURB_NONE: u8 = 0;
pub const TURB_LIGHT: u8 = 1;
pub const TURB_MODERATE: u8 = 2;
pub const TURB_SEVERE: u8 = 3;
pub const TURB_EXTREME: u8 = 4;
/// EDR thresholds, m^2/3 s⁻¹: the ones `c2-wx` grades turbulence by (GTG's moderate).
pub const EDR_LIGHT: f64 = 0.15;
pub const EDR_MODERATE: f64 = 0.22;
pub const EDR_SEVERE: f64 = 0.34;

/// A model's icing index (`c2_wx::derive::icing_index`: 0 none, 1 light, 2 moderate, 3 severe) on the icing scale.
pub fn ice_of_index(i: u8) -> u8 {
    match i {
        0 => ICE_NONE,
        1 => ICE_LIGHT,
        2 => ICE_MODERATE,
        _ => ICE_SEVERE,
    }
}

pub fn turb_of_edr(edr: f64) -> u8 {
    match edr {
        e if e.is_nan() || e < EDR_LIGHT => TURB_NONE,
        e if e < EDR_MODERATE => TURB_LIGHT,
        e if e < EDR_SEVERE => TURB_MODERATE,
        _ => TURB_SEVERE,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Inputs

/// A height, above the sea or above the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alt {
    pub m: f64,
    pub agl: bool,
}

impl Alt {
    pub fn msl(m: f64) -> Alt {
        Alt { m, agl: false }
    }

    pub fn agl(m: f64) -> Alt {
        Alt { m, agl: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneKind {
    KeepIn,
    KeepOut,
    Watch,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outline {
    Polygon(Vec<LatLon>),
    Circle { c: LatLon, r: f64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub id: String,
    pub name: String,
    pub kind: ZoneKind,
    pub outline: Outline,
    /// None is the ground.
    pub floor: Option<Alt>,
    /// None is unlimited.
    pub ceiling: Option<Alt>,
    /// Active windows, ms since the epoch, start to end; empty is always.
    pub windows: Vec<(i64, i64)>,
    pub hostile: bool,
}

/// A briefing hazard as `WxHazard` carries it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Hazard {
    pub id: String,
    /// "TS", "TURB", "ICE", "VA", "TC", "MTW", "IFR", "MT_OBSC", "CONVECTIVE", "LLWS", "SFC_WND", "FZLVL".
    pub kind: String,
    /// "TRC", "LGT", "MOD", "SEV"; empty where it doesn't say.
    pub severity: String,
    /// "SIGMET", "AIRMET", "G-AIRMET", "PIREP", "RDT".
    pub product: String,
    /// m MSL; 0 base is the surface and 0 top is not said.
    pub base_m: f64,
    pub top_m: f64,
    /// ms since the epoch; 0 is open.
    pub valid_from_ms: i64,
    pub valid_to_ms: i64,
    pub moving_to_deg: f64,
    pub speed_mps: f64,
    /// Empty for a report at a point.
    pub area: Vec<LatLon>,
    pub at: LatLon,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Threat {
    pub id: String,
    pub name: String,
    pub at: LatLon,
    pub range_m: f64,
    /// m MSL, or above the ground under each point with `ceiling_agl`; 0 is unlimited.
    pub ceiling_m: f64,
    pub ceiling_agl: bool,
    pub line_of_sight: bool,
    /// Its antenna (or sensor) above its ground, m; 0 is `mask::DEFAULT_ANTENNA_M`.
    pub antenna_m: f64,
    /// How fast it can move, m/s: its ring grows by this since it was seen.
    pub speed_mps: f64,
    pub seen_ms: i64,
    /// How far off its marked place it may be, m: its error ellipse's long 95% semi-axis, 0 when it is known.
    /// Its reach grows by this, and its viewshed is worked out from the place this far toward the direct line.
    pub uncertainty_m: f64,
}

/// The ground under a point, m MSL: None where not held.
pub trait Ground: Sync {
    fn ground_msl(&self, at: LatLon) -> Option<f64>;

    /// Whether any ground could be held within `radius_m` of `at`: false only where `ground_msl` is None everywhere
    /// in that disc, so the terrain raster skips reading it (a 5,700 km corridor is mostly ground not held, each
    /// sample asked for nothing). True, by default: always read.
    fn may_hold(&self, _at: LatLon, _radius_m: f64) -> bool {
        true
    }

    /// The distance between the ground's own posts, m, where it is held as posts (GLO-30's, TERRAIN_PLAN.md): the
    /// terrain raster then reads each cell's highest post (`highest_in`) at that spacing, instead of sampling. None,
    /// by default: a surface known only by `ground_msl`, sampled every `TERRAIN_CELL_M`.
    fn post_spacing_m(&self) -> Option<f64> {
        None
    }

    /// The highest post in or round a box of latitude and longitude (degrees, `west` ≤ `east`, which may pass 180),
    /// m MSL; None if any post it needs isn't held. Only asked where `post_spacing_m` is Some.
    fn highest_in(&self, _south: f64, _north: f64, _west: f64, _east: f64) -> Option<f64> {
        None
    }

    /// The side of the blocks of posts `highest_round` reads, m, where the ground has them (`dem::Maxima`). None, by
    /// default: every box is read from the posts.
    fn block_m(&self) -> Option<f64> {
        None
    }

    /// The highest post in the blocks of posts a box meets: never lower than `highest_in`, at most a block further
    /// round the box, and read without the posts themselves. Asked only for cells many blocks across (the coarse
    /// looks: the track pass, the reach), where the cell's floor is dilated by a cell anyway; `highest_in` by default.
    fn highest_round(&self, south: f64, north: f64, west: f64, east: f64) -> Option<f64> {
        self.highest_in(south, north, west, east)
    }
}

/// What the forecast says at a point, height and time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Wx {
    pub wind_mps: f64,
    /// Where the forecast's surface gust applies (the layer near the ground); None above it.
    pub gust_mps: Option<f64>,
    /// `c2_wx`'s icing index, 0–3.
    pub icing: u8,
    pub edr: f64,
    pub precip_mm_h: f64,
}

/// The forecast at a point: None where not held. Asked by the compile at its grid points only.
pub trait Weather: Sync {
    fn at(&self, at: LatLon, alt_msl: f64, t_ms: i64) -> Option<Wx>;
}

/// What the vehicle allows, for the settings whose `none` is the vehicle's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vehicle {
    pub ceiling_m: f64,
    pub wind_limit_mps: f64,
    pub gust_limit_mps: f64,
    /// Radar cross-section seen from the front, the side and the rear, m² (`perf::Nav`).
    pub rcs_m2: [f64; 3],
}

/// A 1 m² target from every side: the cross-section a vehicle without figures is taken to have.
pub const RCS_UNIT: [f64; 3] = [1.0; 3];

/// What line-of-sight threats are masked with: the viewsheds kept, and the ground they are worked out on, with
/// its generation (a change of what is held makes new ones).
#[derive(Clone, Copy)]
pub struct Masking<'a> {
    pub masks: &'a Masks,
    pub ground: &'a SharedGround,
    pub generation: u64,
}

#[derive(Default, Clone, Copy)]
pub struct Inputs<'a> {
    pub zones: &'a [Zone],
    pub hazards: &'a [Hazard],
    pub threats: &'a [Threat],
    pub ground: Option<&'a dyn Ground>,
    pub weather: Option<&'a dyn Weather>,
    /// None: no threat is masked.
    pub masking: Option<Masking<'a>>,
}

/// The times a route may be flown in, ms since the epoch: from its departure to the end of its longest flight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub from_ms: i64,
    pub to_ms: i64,
}

// ---------------------------------------------------------------------------------------------------------------
// Settings

/// What a minute costs in each costed term, kg of fuel (Wh for a battery vehicle).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Costs {
    pub zone: f64,
    pub icing: f64,
    pub turbulence: f64,
    pub convection: f64,
    pub precipitation: f64,
    pub gust: f64,
}

/// The settings the compile reads, in metres and seconds, the vehicle's figures in place of `none`.
#[derive(Debug, Clone, PartialEq)]
pub struct Params {
    pub floor_agl: f64,
    pub ceiling: f64,
    /// Cruise only at these, m MSL.
    pub bands: Option<Vec<f64>>,
    /// The forecast's and the limits' vertical step, and what a climb is priced by (`search::levels_crossed`).
    pub band_step: f64,
    /// Between cruise levels (`cruise_levels`).
    pub cruise_step: f64,
    /// How far round a point the ground decides which fine levels it has (`Constraints::fine_cap`).
    pub fine_level_radius: f64,
    pub terrain_clearance: f64,
    pub terrain_radius: f64,
    pub wind_limit: f64,
    pub gust_limit: f64,
    pub icing_tolerance: u8,
    pub turbulence_tolerance: u8,
    pub convective_standoff: f64,
    pub convective_soft: f64,
    pub zone_buffer: f64,
    pub zone_soft: f64,
    pub threat_buffer: f64,
    /// How far past its reach a line-of-sight threat detects a 1 m² target, × the reach.
    pub detection_ratio: f64,
    pub rcs_m2: [f64; 3],
    pub fine_spacing: f64,
    pub lateral_spacing: f64,
    /// The terrain floor's cells, metres: 0 for the terrain's own spacing (GLO-30's posts, ~30 m) on a route; a
    /// quick look over a wide disc (the reach, step 3.3) asks coarser, and a coarse cell is still the highest post in it.
    pub terrain_sample: f64,
    pub costs: Costs,
}

fn num(e: &Effective, key: &str) -> Option<f64> {
    match e.get(key) {
        Some(Value::Num(n)) => Some(*n),
        _ => None,
    }
}

fn text<'a>(e: &'a Effective, key: &str) -> Option<&'a str> {
    match e.get(key) {
        Some(Value::Text(t)) => Some(t),
        _ => None,
    }
}

impl Params {
    /// From a plan's settings (`settings::resolve`), the vehicle's figures where a setting is the vehicle's, and a
    /// limit set looser than the vehicle held to the vehicle.
    pub fn from_settings(e: &Effective, v: &Vehicle) -> Params {
        let n = |k: &str, d: f64| num(e, k).unwrap_or(d);
        let capped = |k: &str, vehicle: f64| num(e, k).map_or(vehicle, |x| x.min(vehicle));
        let bands = text(e, "bands").map(|t| {
            let mut b: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            b.sort_by(f64::total_cmp);
            b.dedup();
            b
        });
        Params {
            floor_agl: n("floor", 300.0),
            ceiling: capped("ceiling", v.ceiling_m),
            bands,
            band_step: n("band_step", 250.0),
            cruise_step: n("cruise_step", 500.0),
            fine_level_radius: n("fine_level_radius", 25_000.0),
            terrain_clearance: n("terrain_clearance", 150.0),
            terrain_radius: n("terrain_clearance_radius", 1000.0),
            wind_limit: capped("wind_limit", v.wind_limit_mps),
            gust_limit: capped("gust_limit", v.gust_limit_mps),
            icing_tolerance: match text(e, "icing_tolerance") {
                Some("trace") => ICE_TRACE,
                Some("light") => ICE_LIGHT,
                Some("moderate") => ICE_MODERATE,
                _ => ICE_NONE,
            },
            turbulence_tolerance: match text(e, "turbulence_tolerance") {
                Some("light") => TURB_LIGHT,
                Some("moderate") => TURB_MODERATE,
                Some("severe") => TURB_SEVERE,
                _ => TURB_NONE,
            },
            convective_standoff: n("convective_standoff", 37.0) * 1000.0,
            convective_soft: n("convective_soft_band", 20.0) * 1000.0,
            zone_buffer: n("zone_buffer", 500.0),
            zone_soft: n("zone_soft_band", 1000.0),
            threat_buffer: n("threat_buffer", 2000.0),
            detection_ratio: n("detection_ratio", 2.0).max(1.0),
            rcs_m2: v.rcs_m2,
            fine_spacing: n("fine_spacing", 500.0),
            lateral_spacing: n("lateral_spacing", 2000.0),
            // The ground's own spacing: its posts where it is held as posts, else TERRAIN_CELL_M.
            terrain_sample: 0.0,
            costs: Costs {
                zone: n("zone_soft_cost", 0.5),
                icing: n("hazard_cost.icing", 1.0),
                turbulence: n("hazard_cost.turbulence", 0.5),
                convection: n("hazard_cost.convection", 2.0),
                precipitation: n("hazard_cost.precipitation", 0.2),
                gust: n("hazard_cost.gust", 0.5),
            },
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Volumes

/// Why a point is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum What {
    Terrain,
    Ceiling,
    KeepOut,
    OutsideKeepIn,
    /// Thunderstorms in the briefing, or a storm cell within its standoff.
    Convective,
    Icing,
    Turbulence,
    /// Ash, a cyclone, any other SIGMET.
    Hazard,
    Wind,
    Gust,
}

/// A hard limit met.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Block {
    pub what: What,
    /// The volume that closes it (`Constraints::name`); None for the terrain, the ceiling and the models.
    pub vol: Option<u32>,
}

/// The costed terms a point is in.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Soft {
    pub zone: bool,
    pub icing: bool,
    pub turbulence: bool,
    pub convection: bool,
    pub precipitation: bool,
    pub gust: bool,
}

impl Soft {
    pub fn any(&self) -> bool {
        self.zone || self.icing || self.turbulence || self.convection || self.precipitation || self.gust
    }
}

/// Everything about one point, height and time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Here {
    pub blocked: Option<Block>,
    pub soft: Soft,
    /// kg of fuel (or Wh) a minute here costs over its own burn.
    pub rate: f64,
    /// Threats whose reach covers it, and the first of them.
    pub exposed: u16,
    pub first_exposed: Option<u32>,
    /// Line-of-sight threats whose reach covers it but which the ground hides it from.
    pub masked: u16,
    /// Seen by a line-of-sight threat outside its reach: within its detection range for the side of the vehicle it
    /// sees, and not hidden by the ground. Detected, not engaged.
    pub visible: bool,
    pub first_visible: Option<u32>,
    /// Within some line-of-sight threat's 1 m² detection range, and of those, not hidden from one of them.
    pub in_view: bool,
    pub unhidden: bool,
    /// The highest ground in its terrain cell, and the floor there, m MSL.
    pub ground: Option<f64>,
    pub floor: Option<f64>,
    pub terrain_held: bool,
    pub weather_held: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Rule {
    KeepOut,
    KeepIn,
    Watch,
    Soft(Term),
    /// A storm cell: hard within the standoff, costed in the band beyond.
    Cell,
    /// `detect`: how far a line-of-sight threat detects a 1 m² target, m from its place; 0 for any other.
    Threat { radius: f64, speed: f64, seen_ms: i64, line_of_sight: bool, detect: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Term {
    Icing,
    Turbulence,
    Convection,
    Gust,
}

#[derive(Debug, Clone)]
struct Vol {
    /// The zone's, hazard's or threat's own id.
    id: String,
    name: String,
    rule: Rule,
    shape: Shape,
    /// Metres a millisecond, in the frame; zero when it doesn't move.
    vel: Sd,
    t0: i64,
    windows: Vec<(i64, i64)>,
    base: Option<Alt>,
    top: Option<Alt>,
    /// How far past its outline it reaches across the window, metres: for the index.
    reach: f64,
    /// A line-of-sight threat's viewshed.
    mask: Option<Arc<Viewshed>>,
    /// The sheet near its centre in true metres (GEODESY_PLAN step 6), and its shape in them: where a point sits
    /// against it is measured there. `shape` stays in the sheet for the mesh, the index and the prefilters.
    metric: Metric,
    local: Shape,
    /// `reach` as far as it can be in the sheet: the true reach over the metric's least scale, so a prefilter in the
    /// sheet never leaves out what the true distance would keep.
    sheet_reach: f64,
}

impl Vol {
    /// It moves, or its reach grows with time: what can touch a place depends on when.
    fn timed(&self) -> bool {
        self.vel != Sd::default() || matches!(self.rule, Rule::Threat { speed, .. } if speed > 0.0)
    }

    fn active(&self, t: i64) -> bool {
        self.windows.is_empty() || self.windows.iter().any(|&(a, b)| (a == 0 || t >= a) && (b == 0 || t < b))
    }

    /// Where the point sits against the outline at time `t`, in true metres: the point moved back by the outline's
    /// motion.
    fn dist(&self, p: Sd, t: i64) -> f64 {
        if self.vel == Sd::default() {
            return self.signed(p);
        }
        let dt = (t - self.t0) as f64;
        self.signed(Sd::new(p.s - self.vel.s * dt, p.d - self.vel.d * dt))
    }

    /// Where a point of the sheet sits against the outline as it stands, in true metres on the ground.
    fn signed(&self, p: Sd) -> f64 {
        self.local.signed_dist(self.metric.apply(p))
    }

    /// The volume's floor and ceiling at a point, m MSL, grown by `margin` (shrunk if negative). A height above the
    /// ground where the ground isn't held is taken as the sea's, the lowest it could be.
    fn levels(&self, ground: Option<f64>, margin: f64) -> (f64, f64) {
        let level = |a: &Alt| if a.agl { ground.unwrap_or(0.0) + a.m } else { a.m };
        (
            self.base.as_ref().map_or(f64::NEG_INFINITY, |a| level(a) - margin),
            self.top.as_ref().map_or(f64::INFINITY, |a| level(a) + margin),
        )
    }

    fn within(&self, alt: f64, ground: Option<f64>, margin: f64) -> bool {
        let (lo, hi) = self.levels(ground, margin);
        alt >= lo && alt <= hi
    }
}

/// What a hazard costs, if anything. Briefing areas (SIGMET, AIRMET, G-AIRMET) are left out: aircraft are flown
/// inside them, and an area drawn for a whole region says too little about any one point. The route decides from
/// what is measured or worked out there instead: the models' icing, turbulence, wind and gust, storm cells (RDT),
/// closed within their standoff, and pilot reports, costed round where they were made. The areas stay on the map.
fn rule_of(h: &Hazard) -> Option<Rule> {
    let kind = h.kind.trim().to_ascii_uppercase();
    match h.product.trim().to_ascii_uppercase().as_str() {
        "RDT" if matches!(kind.as_str(), "TS" | "CONVECTIVE") => Some(Rule::Cell),
        "PIREP" => Some(match kind.as_str() {
            "ICE" => Rule::Soft(Term::Icing),
            "TURB" | "MTW" => Rule::Soft(Term::Turbulence),
            "TS" | "CONVECTIVE" | "VA" | "TC" => Rule::Soft(Term::Convection),
            "LLWS" | "SFC_WND" => Rule::Soft(Term::Gust),
            _ => return None,
        }),
        _ => None,
    }
}

/// The grid that finds the volumes near a point.
#[derive(Debug, Clone)]
struct Index {
    area: Bbox,
    cell: f64,
    nx: usize,
    ny: usize,
    start: Vec<u32>,
    ids: Vec<u32>,
}

impl Index {
    fn build(area: Bbox, cell: f64, boxes: &[Option<Bbox>]) -> Index {
        let nx = ((area.s1 - area.s0) / cell).ceil().max(1.0) as usize;
        let ny = ((area.d1 - area.d0) / cell).ceil().max(1.0) as usize;
        let mut lists: Vec<Vec<u32>> = vec![Vec::new(); nx * ny];
        for (id, b) in boxes.iter().enumerate() {
            let Some(b) = b else { continue };
            if !b.overlaps(&area) {
                continue;
            }
            let x0 = (((b.s0 - area.s0) / cell).floor().max(0.0) as usize).min(nx - 1);
            let x1 = (((b.s1 - area.s0) / cell).floor().max(0.0) as usize).min(nx - 1);
            let y0 = (((b.d0 - area.d0) / cell).floor().max(0.0) as usize).min(ny - 1);
            let y1 = (((b.d1 - area.d0) / cell).floor().max(0.0) as usize).min(ny - 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    lists[y * nx + x].push(id as u32);
                }
            }
        }
        let mut start = Vec::with_capacity(lists.len() + 1);
        let mut ids = Vec::new();
        start.push(0);
        for l in lists {
            ids.extend(l);
            start.push(ids.len() as u32);
        }
        Index {
            area,
            cell,
            nx,
            ny,
            start,
            ids,
        }
    }

    /// Whether a point is in the area, its own edges in it: where `near` lists anything.
    fn contains(&self, p: Sd) -> bool {
        let a = &self.area;
        // The area's own edges are in it: the corridor's points on its edge (step 4.1 found a route along one).
        !(p.s < a.s0 - 1e-6 || p.s > a.s1 + 1e-6 || p.d < a.d0 - 1e-6 || p.d > a.d1 + 1e-6)
    }

    fn near(&self, p: Sd) -> &[u32] {
        if !self.contains(p) {
            return &[];
        }
        let a = &self.area;
        let x = (((p.s - a.s0) / self.cell).floor().max(0.0) as usize).min(self.nx - 1);
        let y = (((p.d - a.d0) / self.cell).floor().max(0.0) as usize).min(self.ny - 1);
        let k = y * self.nx + x;
        &self.ids[self.start[k] as usize..self.start[k + 1] as usize]
    }
}

/// Along a leg: the first hard limit met and where, and the time spent in each cost.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LegCheck {
    /// The hard limit, and how far along the leg (0–1) it is first met.
    pub blocked: Option<(Block, f64)>,
    /// kg (or Wh) the leg's costed terms add.
    pub cost: f64,
    /// Seconds in any costed term.
    pub soft_s: f64,
    /// Seconds inside a threat's reach, and the first threat met.
    pub exposed_s: f64,
    pub first_exposed: Option<u32>,
    /// Seconds seen outside every reach (`Here::visible`); within a line-of-sight threat's 1 m² detection range; and
    /// of those, not hidden by the ground (`Here::unhidden`).
    pub visible_s: f64,
    pub in_view_s: f64,
    pub unhidden_s: f64,
    /// Whether every sample had terrain and weather held.
    pub terrain_held: bool,
    pub weather_held: bool,
}

/// A threat sees the vehicle's front while it is within 45° of the way the vehicle flies, its rear past 135°.
const FRONT_COS: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// The finest a leg is checked at, whatever the mesh's spacing: the mesh coarsened to 1 km (step 4.2, 13 times
/// faster round a keep-out) still has its legs checked every 125 m.
pub const LEG_FINE_M: f64 = 250.0;
/// How much the terrain floor may vary across a box for the mesh to be coarse over it (`Constraints::open`), metres.
pub const OPEN_FLAT_M: f64 = 100.0;

/// Every constraint over a corridor, compiled.
#[derive(Debug, Clone)]
pub struct Constraints {
    pub frame: Frame,
    pub params: Params,
    pub window: Window,
    /// The corridor's box in the frame.
    pub area: Bbox,
    /// The band the corridor is (`tube`): the straight one round A–B, or one bent along the track pass's route.
    pub tube: crate::tube::Tube,
    /// The cruise levels, m MSL, lowest first.
    pub levels: Vec<f64>,
    /// Each level that is only in the fine run through the terrain's heights (`cruise_levels`): a point has it only
    /// where the ground near it rises that high (`has_level`).
    fine_only: Vec<bool>,
    /// How high the ground rises near a point (`fine_cap`).
    ridges: Option<terrain::Ridges>,
    /// Whether the route may also fly at the floor itself (no `bands` set): the terrain-following level that low
    /// and masked legs use.
    pub floor_level: bool,
    /// Metres between a leg's samples.
    pub step: f64,
    vols: Vec<Vol>,
    keep_ins: Vec<u32>,
    index: Index,
    /// Each volume's reach over the window, the index's boxes: nothing outside a volume's box can be touched by it.
    boxes: Vec<Option<Bbox>>,
    /// Some volume moves or grows (`Vol::timed`): a profile's volumes hold only within the window.
    timed: bool,
    terrain: Option<terrain::Raster>,
    weather: Option<weather::Grid>,
}

/// A join's check worked out once (`Constraints::profile`): the volumes that can touch it, and at each of its samples
/// the terrain, where it sits against each of them that stands still, and each threat's viewshed. The search keeps
/// one a join, and every label flown along it reads it again.
/// A join at every height and time (`Constraints::always_along`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Always {
    /// The highest terrain floor at its samples, m MSL; -∞ where none is held. A level under it is refused there.
    pub floor: f64,
    /// Closed at every height: a keep-out from the ground up, always there, within its buffer, or the floor over
    /// the ceiling.
    pub closed: Option<Block>,
    /// The share of it (as `leg` weighs its samples) in a zone's soft band at every height: costed by `zone_soft_cost`
    /// wherever it is flown.
    pub zone_share: f64,
}

#[derive(Debug, Clone)]
pub struct Profile {
    p0: Sd,
    p1: Sd,
    /// The volumes that can touch some point of it, ascending.
    pub vols: Vec<u32>,
    /// Nothing but the terrain and the ceiling can: no volume reaches it, and there are no keep-ins and no weather.
    pub quiet: bool,
    /// `[sample × (keep-ins, then vols)]` signed distances; NaN for one that moves, worked out at the time.
    dist: Vec<f64>,
    /// `[sample × vols]` the height each one's viewshed starts at, NaN where none; empty where none of them has one.
    mask: Vec<f64>,
    /// The ground and the floor at each sample, NaN where not held: the terrain raster's own `f32`s, kept as they
    /// are (a long route's mesh holds a hundred thousand of these profiles).
    terrain: Vec<[f32; 2]>,
    /// The sample is in the corridor's area, where the volumes are read at all.
    inside: Vec<bool>,
    /// The highest floor at any sample, m MSL (-∞ where none is held), and whether every sample's is held: for a
    /// quiet join, all `leg_profile` needs.
    floor_hi: f64,
    floor_all: bool,
}

impl Constraints {
    /// Compiles everything over the corridor round A–B (`frame`), `width` metres wide, for flights within `window`.
    pub fn compile(frame: Frame, width: f64, params: Params, window: Window, inputs: Inputs) -> Constraints {
        let tube = crate::tube::Tube::straight(frame.length, width);
        Constraints::compile_tube(frame, tube, params, window, inputs)
    }

    /// `compile` over a band round a spine (`tube`): its area the band's box, and where the band bends, the terrain
    /// and the weather built only within it and its margin (the rest of the box isn't held).
    pub fn compile_tube(frame: Frame, tube: crate::tube::Tube, params: Params, window: Window, inputs: Inputs) -> Constraints {
        let area = tube.bbox();
        let p = &params;
        let span = (window.to_ms - window.from_ms).max(0);
        let mut vols: Vec<Vol> = Vec::new();
        let outline = |o: &Outline| match o {
            Outline::Polygon(r) => Shape::Polygon(r.iter().map(|&q| frame.to_sd(q)).collect()),
            Outline::Circle { c, r } => Shape::Circle { c: frame.to_sd(*c), r: *r },
        };
        for z in inputs.zones {
            let (rule, reach) = match z.kind {
                ZoneKind::KeepOut => (Rule::KeepOut, p.zone_buffer + p.zone_soft),
                ZoneKind::KeepIn => (Rule::KeepIn, 0.0),
                ZoneKind::Watch => (Rule::Watch, 0.0),
            };
            vols.push(Vol {
                id: z.id.clone(),
                name: if z.name.is_empty() { z.id.clone() } else { z.name.clone() },
                rule,
                shape: outline(&z.outline),
                vel: Sd::default(),
                t0: 0,
                windows: z.windows.clone(),
                base: z.floor,
                top: z.ceiling,
                reach,
                mask: None,
                metric: Metric::FLAT,
                local: Shape::Point(Sd::default()),
                sheet_reach: 0.0,
            });
        }
        for h in inputs.hazards {
            let Some(rule) = rule_of(h) else { continue };
            let point = h.area.is_empty();
            if point && h.base_m == 0.0 && h.top_m == 0.0 {
                // A report with no level can't be placed.
                continue;
            }
            let shape = if point {
                Shape::Circle { c: frame.to_sd(h.at), r: PIREP_RADIUS_M }
            } else {
                Shape::Polygon(h.area.iter().map(|&q| frame.to_sd(q)).collect())
            };
            let reach = match rule {
                Rule::Cell => p.convective_standoff + p.convective_soft,
                _ => 0.0,
            };
            let vel = if h.speed_mps > 0.0 {
                let centre = frame.to_latlon(shape.centre());
                let v = frame.velocity_sd(centre, h.moving_to_deg, h.speed_mps);
                Sd::new(v.s / 1000.0, v.d / 1000.0)
            } else {
                Sd::default()
            };
            let top = if h.top_m > 0.0 {
                let margin = if rule == Rule::Cell { CONVECTIVE_TOP_MARGIN_M } else { 0.0 };
                Some(Alt::msl(h.top_m + margin))
            } else {
                None
            };
            vols.push(Vol {
                id: h.id.clone(),
                name: [h.product.as_str(), h.kind.as_str(), h.severity.as_str()]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" "),
                rule,
                shape,
                vel,
                t0: if h.valid_from_ms > 0 { h.valid_from_ms } else { window.from_ms },
                windows: if h.valid_from_ms > 0 || h.valid_to_ms > 0 {
                    vec![(h.valid_from_ms, h.valid_to_ms)]
                } else {
                    Vec::new()
                },
                base: (h.base_m > 0.0).then(|| Alt::msl(h.base_m)),
                top,
                reach,
                mask: None,
                metric: Metric::FLAT,
                local: Shape::Point(Sd::default()),
                sheet_reach: 0.0,
            });
        }
        for t in inputs.threats {
            let grown = t.speed_mps * ((window.to_ms - t.seen_ms).max(0) as f64 / 1000.0);
            let antenna = if t.antenna_m > 0.0 { t.antenna_m } else { DEFAULT_ANTENNA_M };
            let u = t.uncertainty_m.max(0.0);
            let radius = t.range_m + p.threat_buffer + u;
            let detect = if t.line_of_sight { p.detection_ratio * t.range_m + u } else { 0.0 };
            let centre = frame.to_sd(t.at);
            // Not sure where it is: seen from the place it may be nearest the direct line.
            let seen_from = {
                let q = Sd::new(centre.s.clamp(0.0, frame.length), 0.0);
                let gap = centre.dist(q);
                if u > 0.0 && gap > 1e-6 {
                    let k = u.min(gap) / gap;
                    frame.to_latlon(Sd::new(centre.s + (q.s - centre.s) * k, centre.d + (q.d - centre.d) * k))
                } else {
                    t.at
                }
            };
            let mask = inputs.masking.filter(|_| t.line_of_sight).map(|m| {
                m.masks.get(&t.id, seen_from, antenna, radius.max(detect) + MOVE_M, m.ground, m.generation)
            });
            vols.push(Vol {
                id: t.id.clone(),
                name: if t.name.is_empty() { t.id.clone() } else { t.name.clone() },
                rule: Rule::Threat { radius, speed: t.speed_mps, seen_ms: t.seen_ms, line_of_sight: t.line_of_sight, detect },
                shape: Shape::Point(centre),
                vel: Sd::default(),
                t0: 0,
                windows: Vec::new(),
                base: None,
                top: (t.ceiling_m > 0.0).then_some(Alt { m: t.ceiling_m, agl: t.ceiling_agl }),
                reach: radius.max(detect) + grown,
                mask,
                metric: Metric::FLAT,
                local: Shape::Point(Sd::default()),
                sheet_reach: 0.0,
            });
        }
        // Each volume's own metric, its shape in true metres, and how far it can reach in the sheet. A circle's sheet
        // radius grows the same way, so its box and the mesh's refinement hold the ellipse it is on the sheet.
        for v in &mut vols {
            v.metric = Metric::at(&frame, v.shape.centre());
            v.local = v.metric.shape(&v.shape);
            let k = 1.002 / v.metric.min_scale().max(1e-3);
            v.sheet_reach = v.reach * k + 1.0;
            if let Shape::Circle { r, .. } = &mut v.shape {
                *r *= k;
            }
        }
        let boxes: Vec<Option<Bbox>> = vols
            .iter()
            .map(|v| {
                if v.rule == Rule::KeepIn {
                    return None;
                }
                let moved = |ms: i64| Sd::new(v.vel.s * (ms - v.t0) as f64, v.vel.d * (ms - v.t0) as f64);
                Some(
                    v.shape
                        .bbox()
                        .grow(v.sheet_reach)
                        .swept(moved(window.from_ms))
                        .swept(moved(window.from_ms + span)),
                )
            })
            .collect();
        let keep_ins = (0..vols.len() as u32).filter(|&k| vols[k as usize].rule == Rule::KeepIn).collect();
        let index = Index::build(area, p.lateral_spacing.max(1000.0), &boxes);
        let terrain = inputs.ground.map(|g| {
            terrain::Raster::build_in(&frame, area, &tube, g, p.floor_agl, p.terrain_clearance, p.terrain_radius, p.terrain_sample)
        });
        let lowest = terrain.as_ref().and_then(|r| r.min_floor()).unwrap_or(p.floor_agl);
        let step = p.band_step.max(1.0);
        let (levels, fine_only, floor_level) = match &p.bands {
            Some(b) => {
                let l: Vec<f64> = b.iter().copied().filter(|&x| x <= p.ceiling && x >= 0.0).collect();
                let n = l.len();
                (l, vec![false; n], false)
            }
            None => {
                let highest = terrain.as_ref().and_then(|r| r.max_floor()).unwrap_or(lowest);
                let (l, fine) = cruise_levels(p, lowest, highest, &vols, area);
                (l, fine, true)
            }
        };
        // How high the ground rises near each point, for the fine levels a point has (`has_level`).
        let ridges = terrain.as_ref().map(|r| r.ridges(RIDGE_BLOCK_M));
        let weather = inputs.weather.map(|w| {
            // The forecast's levels: every band step from the lowest ground (the floor-following level flies there)
            // to the ceiling, whatever the cruise bands.
            let ground = terrain.as_ref().and_then(|r| r.min_floor()).map_or(0.0, |f| (f - p.floor_agl).max(0.0));
            let mut wl = Vec::new();
            let mut a = (ground / step).floor() * step;
            while a <= p.ceiling + step - 1e-6 {
                wl.push(a);
                a += step;
            }
            weather::Grid::build_in(&frame, area, &tube, p.lateral_spacing, wl, window, w)
        });
        // Half the fine spacing, and no more than the clearance radius, so no ground inside the radius of the leg
        // falls between two samples' dilated cells.
        let leg_step = (p.fine_spacing.min(LEG_FINE_M) / 2.0).min(p.terrain_radius).clamp(45.0, 500.0);
        Constraints {
            frame,
            params,
            window,
            area,
            tube,
            levels,
            fine_only,
            ridges,
            floor_level,
            step: leg_step,
            timed: vols.iter().any(Vol::timed),
            vols,
            boxes,
            keep_ins,
            index,
            terrain,
            weather,
        }
    }

    /// Whether the mesh may be coarse over a box (`mesh::Open`): no volume can reach into it at any time of the
    /// window (its box, swept and grown by its reach, misses it), the terrain floor across it is held and varies by
    /// no more than `OPEN_FLAT_M` (sea, plains: the floor-following level is nearly level there, and every cruise
    /// level clears it or doesn't the same way at every point) or is held nowhere in it (nothing to follow or clear;
    /// a box half held is not open, so the mesh stays fine where the held ground ends), and where weather is compiled, nothing at any level or
    /// hour in it costs or closes (no icing, turbulence or rain past the soft rate, no wind past its limit, no gust
    /// past its soft share). Keep-ins aren't boxed: their edges are outlines, which the mesh is fine round anyway.
    pub fn open(&self, b: Bbox) -> bool {
        if self.boxes.iter().flatten().any(|v| v.overlaps(&b)) {
            return false;
        }
        if let Some(r) = &self.terrain {
            match r.floor_range(b) {
                terrain::Held::All(lo, hi) if hi - lo <= OPEN_FLAT_M => {}
                // Nothing held across it: no floor anywhere in it to follow or clear (the route's check says so).
                terrain::Held::None => {}
                _ => return false,
            }
        }
        if let Some(w) = &self.weather {
            let p = &self.params;
            let quiet = |c: &weather::Cell| {
                c.ice == ICE_NONE
                    && c.turb == TURB_NONE
                    && c.precip as f64 <= PRECIP_SOFT_MM_H
                    && (c.wind as f64) <= p.wind_limit
                    && (c.gust.is_nan() || c.gust as f64 <= GUST_SOFT_SHARE * p.gust_limit)
            };
            if !w.all_in(b, quiet) {
                return false;
            }
        }
        true
    }

    /// The outlines the mesh refines round: zones, briefing areas, storm cells at the window's start, threat
    /// rings with their buffer.
    pub fn outlines(&self) -> Vec<Shape> {
        self.vols
            .iter()
            .map(|v| match (&v.rule, &v.shape) {
                (Rule::Threat { radius, .. }, s) => Shape::Circle { c: s.centre(), r: *radius },
                (_, s) if v.vel != Sd::default() => {
                    let dt = (self.window.from_ms - v.t0) as f64;
                    let shift = |q: &Sd| Sd::new(q.s + v.vel.s * dt, q.d + v.vel.d * dt);
                    match s {
                        Shape::Polygon(r) => Shape::Polygon(r.iter().map(shift).collect()),
                        Shape::Circle { c, r } => Shape::Circle { c: shift(c), r: *r },
                        Shape::Point(c) => Shape::Point(shift(c)),
                    }
                }
                (_, s) => s.clone(),
            })
            .collect()
    }

    /// A volume's name, for the reasons a route gives.
    pub fn name(&self, vol: u32) -> &str {
        &self.vols[vol as usize].name
    }

    /// Whether any threat is in the corridor.
    pub fn has_threats(&self) -> bool {
        self.vols.iter().any(|v| matches!(v.rule, Rule::Threat { .. }))
    }

    /// A volume's own id: its zone's, hazard's or threat's.
    pub fn vol_id(&self, vol: u32) -> &str {
        &self.vols[vol as usize].id
    }

    /// A volume's active windows, ms since the epoch; empty is always.
    pub fn windows(&self, vol: u32) -> &[(i64, i64)] {
        &self.vols[vol as usize].windows
    }

    /// How fast a threat volume's threat can move, m/s; 0 for anything else.
    pub fn threat_speed(&self, vol: u32) -> f64 {
        match self.vols[vol as usize].rule {
            Rule::Threat { speed, .. } => speed,
            _ => 0.0,
        }
    }

    /// Whether a threat volume is seen by line of sight (masked by terrain, step 3.2).
    pub fn line_of_sight(&self, vol: u32) -> bool {
        matches!(self.vols[vol as usize].rule, Rule::Threat { line_of_sight: true, .. })
    }

    /// A line-of-sight threat's viewshed, where masking was given.
    pub fn mask(&self, vol: u32) -> Option<&Viewshed> {
        self.vols[vol as usize].mask.as_deref()
    }

    /// A hard limit in words.
    pub fn describe(&self, b: &Block) -> String {
        let named = |what: &str| match b.vol {
            Some(v) => format!("{what} {}", self.name(v)),
            None => what.to_string(),
        };
        match b.what {
            What::Terrain => "Under the terrain floor".to_string(),
            What::Ceiling => format!("Above the ceiling, {:.0} m", self.params.ceiling),
            What::KeepOut => named("Keep-out"),
            What::OutsideKeepIn => "Outside every keep-in".to_string(),
            What::Convective => named("Thunderstorms"),
            What::Icing => named("Icing"),
            What::Turbulence => named("Turbulence"),
            What::Hazard => named("Hazard"),
            What::Wind => format!("Wind over {:.0} m/s", self.params.wind_limit),
            What::Gust => format!("Gust over {:.0} m/s", self.params.gust_limit),
        }
    }

    /// kg (or Wh) a minute in these terms costs.
    pub fn rate(&self, s: &Soft) -> f64 {
        let c = &self.params.costs;
        let on = |b: bool, x: f64| if b { x } else { 0.0 };
        on(s.zone, c.zone)
            + on(s.icing, c.icing)
            + on(s.turbulence, c.turbulence)
            + on(s.convection, c.convection)
            + on(s.precipitation, c.precipitation)
            + on(s.gust, c.gust)
    }

    /// Everything at a point (in the frame), height (m MSL) and time, the vehicle taken to show a threat its largest
    /// side.
    pub fn at(&self, p: Sd, alt: f64, t: i64) -> Here {
        self.at_course(p, alt, t, None)
    }

    /// `at`, flying along `course` (a direction in the frame): which side a threat sees, for whether it is visible.
    pub fn at_course(&self, p: Sd, alt: f64, t: i64, course: Option<Sd>) -> Here {
        let ll = std::cell::OnceCell::new();
        self.at_core(
            p,
            alt,
            t,
            course,
            self.terrain_at(p),
            self.index.near(p),
            |i| self.vols[self.keep_ins[i] as usize].dist(p, t),
            |_, k| self.vols[k as usize].dist(p, t),
            |_, k| self.mask_at(k, *ll.get_or_init(|| self.frame.to_latlon(p))),
        )
    }

    /// The highest ground in the point's terrain cell and the floor there, m MSL.
    fn terrain_at(&self, p: Sd) -> (Option<f64>, Option<f64>) {
        match &self.terrain {
            Some(r) => (r.ground(p), r.floor(p)),
            None => (None, None),
        }
    }

    /// The lowest height a line-of-sight threat sees at a point, m MSL; NaN where it has no viewshed there.
    fn mask_at(&self, k: u32, p: LatLon) -> f64 {
        self.vols[k as usize].mask.as_ref().and_then(|m| m.mask_msl(p)).unwrap_or(f64::NAN)
    }

    /// `at_course` from what it reads at the point, worked out there or kept (`Profile`): the ground and floor, the
    /// volumes near (ascending, as the index lists them), and through `keep_dist` (each keep-in), `dist` and `mask`
    /// (each of `near`, by place and id) where it sits against them and the height each threat's viewshed starts at.
    #[allow(clippy::too_many_arguments)]
    fn at_core(
        &self,
        p: Sd,
        alt: f64,
        t: i64,
        course: Option<Sd>,
        (ground, floor): (Option<f64>, Option<f64>),
        near: &[u32],
        keep_dist: impl Fn(usize) -> f64,
        dist: impl Fn(usize, u32) -> f64,
        mask: impl Fn(usize, u32) -> f64,
    ) -> Here {
        let mut h = Here::default();
        let block = |what, vol| Some(Block { what, vol });
        h.ground = ground;
        h.floor = floor;
        h.terrain_held = h.floor.is_some();
        if let Some(f) = h.floor
            && alt < f - 1e-6
        {
            h.blocked = block(What::Terrain, None);
            return h;
        }
        if alt > self.params.ceiling + 1e-6 {
            h.blocked = block(What::Ceiling, None);
            return h;
        }
        let prm = &self.params;
        let vb = prm.zone_buffer.min(ZONE_VERTICAL_BUFFER_MAX);
        // Keep-ins: inside one that is active, clear of its edge, or closed.
        let mut any_in = false;
        let mut clear = false;
        let mut near_edge = true;
        for (i, &k) in self.keep_ins.iter().enumerate() {
            let v = &self.vols[k as usize];
            if !v.active(t) {
                continue;
            }
            any_in = true;
            let inside = -keep_dist(i);
            if inside >= prm.zone_buffer && v.within(alt, h.ground, -vb) {
                clear = true;
                if inside >= prm.zone_buffer + prm.zone_soft {
                    near_edge = false;
                }
            }
        }
        if any_in && !clear {
            h.blocked = block(What::OutsideKeepIn, None);
            return h;
        }
        if any_in && near_edge {
            h.soft.zone = true;
        }
        for (j, &k) in near.iter().enumerate() {
            let v = &self.vols[k as usize];
            if !v.active(t) {
                continue;
            }
            match &v.rule {
                Rule::KeepIn => {}
                Rule::KeepOut => {
                    let d = dist(j, k);
                    if d < prm.zone_buffer && v.within(alt, h.ground, vb) {
                        h.blocked = block(What::KeepOut, Some(k));
                        return h;
                    }
                    if d < prm.zone_buffer + prm.zone_soft && v.within(alt, h.ground, vb) {
                        h.soft.zone = true;
                    }
                }
                Rule::Watch => {
                    if dist(j, k) <= 0.0 && v.within(alt, h.ground, 0.0) {
                        h.soft.zone = true;
                    }
                }
                Rule::Soft(term) => {
                    if dist(j, k) <= 0.0 && v.within(alt, h.ground, 0.0) {
                        match term {
                            Term::Icing => h.soft.icing = true,
                            Term::Turbulence => h.soft.turbulence = true,
                            Term::Convection => h.soft.convection = true,
                            Term::Gust => h.soft.gust = true,
                        }
                    }
                }
                Rule::Cell => {
                    if !v.within(alt, h.ground, 0.0) {
                        continue;
                    }
                    let d = dist(j, k);
                    if d < prm.convective_standoff {
                        h.blocked = block(What::Convective, Some(k));
                        return h;
                    }
                    if d < prm.convective_standoff + prm.convective_soft {
                        h.soft.convection = true;
                    }
                }
                Rule::Threat { radius, speed, seen_ms, detect, .. } => {
                    let moved = speed * ((t - seen_ms).max(0) as f64 / 1000.0);
                    let d = dist(j, k);
                    let inside = d <= radius + moved;
                    let in_view = *detect > 0.0 && d <= detect + moved;
                    if !(inside || in_view) || !v.within(alt, h.ground, 0.0) {
                        continue;
                    }
                    // Masked only while it can't have left the place its viewshed was worked out from.
                    let hidden = moved <= MOVE_M && alt < mask(j, k);
                    if in_view {
                        h.in_view = true;
                        h.unhidden |= !hidden;
                    }
                    if inside {
                        if hidden {
                            h.masked += 1;
                            continue;
                        }
                        if h.exposed == 0 {
                            h.first_exposed = Some(k);
                        }
                        h.exposed += 1;
                    } else if !hidden && !h.visible {
                        // Its 1 m² range shrunk by the fourth root of the side it sees.
                        let rcs = &prm.rcs_m2;
                        let shown = match course {
                            Some(c) if c.s.hypot(c.d) > 1e-9 && d > 1e-6 => {
                                let centre = v.shape.centre();
                                let to = Sd::new(centre.s - p.s, centre.d - p.d);
                                let cos = (c.s * to.s + c.d * to.d) / (c.s.hypot(c.d) * to.s.hypot(to.d));
                                if cos > FRONT_COS {
                                    rcs[0]
                                } else if cos < -FRONT_COS {
                                    rcs[2]
                                } else {
                                    rcs[1]
                                }
                            }
                            _ => rcs.iter().copied().fold(0.0, f64::max),
                        };
                        h.visible = d <= (detect + moved) * shown.max(0.0).powf(0.25);
                        if h.visible {
                            h.first_visible = Some(k);
                        }
                    }
                }
            }
        }
        if let Some(w) = self.weather.as_ref().and_then(|g| g.at(p, alt, t)) {
            h.weather_held = true;
            if w.ice > prm.icing_tolerance {
                h.blocked = block(What::Icing, None);
                return h;
            }
            if w.turb > prm.turbulence_tolerance {
                h.blocked = block(What::Turbulence, None);
                return h;
            }
            if w.wind as f64 > prm.wind_limit {
                h.blocked = block(What::Wind, None);
                return h;
            }
            if !w.gust.is_nan() {
                if w.gust as f64 > prm.gust_limit {
                    h.blocked = block(What::Gust, None);
                    return h;
                }
                if w.gust as f64 > GUST_SOFT_SHARE * prm.gust_limit {
                    h.soft.gust = true;
                }
            }
            h.soft.icing |= w.ice > ICE_NONE;
            h.soft.turbulence |= w.turb > TURB_NONE;
            h.soft.precipitation |= w.precip as f64 > PRECIP_SOFT_MM_H;
        }
        h.rate = self.rate(&h.soft);
        h
    }

    /// Along a leg from `p0` at `alt0` and `t0` to `p1` at `alt1` and `t1`, sampled every `step` metres, height and
    /// time linear between its ends. Costs and exposure by the trapezoid rule over the samples.
    pub fn leg(&self, p0: Sd, alt0: f64, t0: i64, p1: Sd, alt1: f64, t1: i64) -> LegCheck {
        self.leg_by(p0, alt0, t0, p1, alt1, t1, |_, p, a, t, c| self.at_course(p, a, t, c))
    }

    /// Whether a time is within the window the volumes' reach was worked out for.
    pub fn in_window(&self, t: i64) -> bool {
        t >= self.window.from_ms && t <= self.window.to_ms
    }

    /// Whether volume `k` can touch any point of the segment `p0`–`p1`: within its reach of its outline (`Vol::reach`,
    /// how far its rule looks past it), or for one that moves or grows, its box over the window meeting it. Never a
    /// keep-in (`keep_ins`, read everywhere).
    fn reaches(&self, k: u32, p0: Sd, p1: Sd) -> bool {
        let v = &self.vols[k as usize];
        let Some(b) = self.boxes[k as usize] else { return false };
        if v.timed() {
            return b.grow(1.0).meets_segment(p0, p1);
        }
        // The box holds every point within its reach: a join clear of it is clear, without the outline's walk.
        b.grow(1.0).meets_segment(p0, p1) && v.shape.segment_dist_below(p0, p1) <= v.sheet_reach
    }

    /// A join's check worked out once, for `leg_profile` and `leg_near` to read with the same answer as `leg`.
    pub fn profile(&self, p0: Sd, p1: Sd) -> Profile {
        let n = ((p0.dist(p1) / self.step).ceil() as usize).max(1);
        let vols: Vec<u32> = (0..self.vols.len() as u32).filter(|&k| self.reaches(k, p0, p1)).collect();
        let cols = self.keep_ins.len() + vols.len();
        let mut pr = Profile {
            p0,
            p1,
            quiet: vols.is_empty() && self.keep_ins.is_empty() && self.weather.is_none(),
            dist: Vec::with_capacity((n + 1) * cols),
            mask: Vec::with_capacity((n + 1) * vols.len()),
            terrain: Vec::with_capacity(n + 1),
            inside: Vec::with_capacity(n + 1),
            vols,
            floor_hi: f64::NEG_INFINITY,
            floor_all: true,
        };
        let fixed = |k: u32, p: Sd| {
            let v = &self.vols[k as usize];
            if v.vel == Sd::default() { v.signed(p) } else { f64::NAN }
        };
        let masked = pr.vols.iter().any(|&k| self.vols[k as usize].mask.is_some());
        if !masked {
            pr.mask = Vec::new();
        }
        for i in 0..=n {
            let f = i as f64 / n as f64;
            let p = Sd::new(p0.s + (p1.s - p0.s) * f, p0.d + (p1.d - p0.d) * f);
            let here = self.terrain_at(p);
            match here.1 {
                Some(f) => pr.floor_hi = pr.floor_hi.max(f),
                None => pr.floor_all = false,
            }
            pr.terrain.push([Self::kept(here.0), Self::kept(here.1)]);
            pr.inside.push(self.index.contains(p));
            pr.dist.extend(self.keep_ins.iter().chain(&pr.vols).map(|&k| fixed(k, p)));
            if masked {
                let ll = self.frame.to_latlon(p);
                pr.mask.extend(pr.vols.iter().map(|&k| self.mask_at(k, ll)));
            }
        }
        pr
    }

    /// A height from the terrain raster as a `Profile` keeps it: its own `f32`, NaN where not held.
    fn kept(h: Option<f64>) -> f32 {
        let v = h.map_or(f32::NAN, |h| h as f32);
        debug_assert!(h.is_none_or(|h| v as f64 == h), "a terrain height that isn't the raster's f32");
        v
    }

    /// `leg` along a join's `Profile`, from its first point at `alt0` and `t0` to its last at `alt1` and `t1`.
    pub fn leg_profile(&self, pr: &Profile, alt0: f64, t0: i64, alt1: f64, t1: i64) -> LegCheck {
        if self.timed && !(self.in_window(t0) && self.in_window(t1)) {
            return self.leg(pr.p0, alt0, t0, pr.p1, alt1, t1);
        }
        // Quiet (nothing but the terrain and the ceiling can touch it) and clear of both all along: what sampling it
        // would say, without the samples. Most of a long route's joins, out in the open.
        if pr.quiet
            && alt0.min(alt1) >= pr.floor_hi
            && alt0.max(alt1) <= self.params.ceiling
        {
            return LegCheck { terrain_held: pr.floor_all, weather_held: false, ..Default::default() };
        }
        let (nk, nv) = (self.keep_ins.len(), pr.vols.len());
        let cols = nk + nv;
        self.leg_by(pr.p0, alt0, t0, pr.p1, alt1, t1, |i, p, a, t, c| {
            let row = &pr.dist[i * cols..(i + 1) * cols];
            let live = |d: f64, k: u32| if d.is_nan() { self.vols[k as usize].dist(p, t) } else { d };
            self.at_core(
                p,
                a,
                t,
                c,
                {
                    let [g, f] = pr.terrain[i];
                    ((!g.is_nan()).then_some(g as f64), (!f.is_nan()).then_some(f as f64))
                },
                if pr.inside[i] { &pr.vols } else { &[] },
                |j| live(row[j], self.keep_ins[j]),
                |j, k| live(row[nk + j], k),
                |j, _| pr.mask.get(i * nv + j).copied().unwrap_or(f64::NAN),
            )
        })
    }

    /// `leg` along part of a join, `near` its `Profile`'s volumes: only those are read.
    #[allow(clippy::too_many_arguments)]
    pub fn leg_near(&self, near: &[u32], p0: Sd, alt0: f64, t0: i64, p1: Sd, alt1: f64, t1: i64) -> LegCheck {
        if self.timed && !(self.in_window(t0) && self.in_window(t1)) {
            return self.leg(p0, alt0, t0, p1, alt1, t1);
        }
        self.leg_by(p0, alt0, t0, p1, alt1, t1, |_, p, a, t, c| {
            let ll = std::cell::OnceCell::new();
            self.at_core(
                p,
                a,
                t,
                c,
                self.terrain_at(p),
                if self.index.contains(p) { near } else { &[] },
                |i| self.vols[self.keep_ins[i] as usize].dist(p, t),
                |_, k| self.vols[k as usize].dist(p, t),
                |_, k| self.mask_at(k, *ll.get_or_init(|| self.frame.to_latlon(p))),
            )
        })
    }

    /// What closes or costs a join at every height and time, read at the samples `leg` reads it at, from `p0` to
    /// `p1` as flown: for the heuristic, which must refuse no join the search would fly and price none higher.
    pub fn always_along(&self, p0: Sd, p1: Sd) -> Always {
        let n = ((p0.dist(p1) / self.step).ceil() as usize).max(1);
        let ground_up = |v: &Vol| v.windows.is_empty() && v.vel == Sd::default() && v.base.is_none() && v.top.is_none();
        let vols: Vec<u32> = (0..self.vols.len() as u32)
            .filter(|&k| {
                let v = &self.vols[k as usize];
                matches!(v.rule, Rule::KeepOut | Rule::Watch) && ground_up(v) && self.reaches(k, p0, p1)
            })
            .collect();
        let mut out = Always { floor: f64::NEG_INFINITY, closed: None, zone_share: 0.0 };
        let mut prev = false;
        for i in 0..=n {
            let f = i as f64 / n as f64;
            let p = Sd::new(p0.s + (p1.s - p0.s) * f, p0.d + (p1.d - p0.d) * f);
            if let Some(fl) = self.terrain_at(p).1 {
                out.floor = out.floor.max(fl);
            }
            let mut zone = false;
            if self.index.contains(p) {
                for &k in &vols {
                    let v = &self.vols[k as usize];
                    let d = v.signed(p);
                    match v.rule {
                        Rule::KeepOut if d < self.params.zone_buffer => {
                            out.closed = Some(Block { what: What::KeepOut, vol: Some(k) });
                            return out;
                        }
                        Rule::KeepOut => zone |= d < self.params.zone_buffer + self.params.zone_soft,
                        _ => zone |= d <= 0.0,
                    }
                }
            }
            if i > 0 {
                out.zone_share += (prev as u8 + zone as u8) as f64 / 2.0 / n as f64;
            }
            prev = zone;
        }
        if out.floor > self.params.ceiling + 1e-6 {
            out.closed = Some(Block { what: What::Terrain, vol: None });
        }
        out
    }

    /// The highest terrain floor anywhere on the segment, m MSL, erring high; None where none of it is held.
    pub fn floor_max_along(&self, p0: Sd, p1: Sd) -> Option<f64> {
        self.terrain.as_ref().and_then(|r| r.floor_max_along(p0, p1))
    }

    /// A leg's samples, `here` saying what is at each (its index, place, height, time and course).
    #[allow(clippy::too_many_arguments)]
    fn leg_by(
        &self,
        p0: Sd,
        alt0: f64,
        t0: i64,
        p1: Sd,
        alt1: f64,
        t1: i64,
        here: impl Fn(usize, Sd, f64, i64, Option<Sd>) -> Here,
    ) -> LegCheck {
        let n = ((p0.dist(p1) / self.step).ceil() as usize).max(1);
        let dt_s = (t1 - t0) as f64 / 1000.0 / n as f64;
        let mut out = LegCheck {
            terrain_held: true,
            weather_held: true,
            ..Default::default()
        };
        let mut prev: Option<Here> = None;
        let course = Sd::new(p1.s - p0.s, p1.d - p0.d);
        let course = (course.s.hypot(course.d) > 1e-6).then_some(course);
        for k in 0..=n {
            let f = k as f64 / n as f64;
            let p = Sd::new(p0.s + (p1.s - p0.s) * f, p0.d + (p1.d - p0.d) * f);
            let here = here(k, p, alt0 + (alt1 - alt0) * f, t0 + ((t1 - t0) as f64 * f).round() as i64, course);
            if out.first_exposed.is_none() {
                out.first_exposed = here.first_exposed;
            }
            out.terrain_held &= here.terrain_held;
            out.weather_held &= here.weather_held;
            if let Some(b) = here.blocked {
                out.blocked = Some((b, f));
                return out;
            }
            if let Some(q) = prev {
                out.cost += (q.rate + here.rate) / 2.0 * dt_s / 60.0;
                out.soft_s += (q.soft.any() as u8 + here.soft.any() as u8) as f64 / 2.0 * dt_s;
                out.exposed_s += ((q.exposed > 0) as u8 + (here.exposed > 0) as u8) as f64 / 2.0 * dt_s;
                out.visible_s += (q.visible as u8 + here.visible as u8) as f64 / 2.0 * dt_s;
                out.in_view_s += (q.in_view as u8 + here.in_view as u8) as f64 / 2.0 * dt_s;
                out.unhidden_s += (q.unhidden as u8 + here.unhidden as u8) as f64 / 2.0 * dt_s;
            }
            prev = Some(here);
        }
        out
    }

    /// How high a point's fine levels reach (`has_level`), m MSL: one band over the highest floor within
    /// `fine_level_radius` of it. Infinite where no terrain is compiled (every level kept).
    pub fn fine_cap(&self, p: Sd) -> f64 {
        match &self.ridges {
            None => f64::INFINITY,
            Some(r) => r.highest_within(p, self.params.fine_level_radius).map_or(f64::NEG_INFINITY, |h| h + self.params.band_step),
        }
    }

    /// Whether a point whose `fine_cap` is `cap` has cruise level `k`: every cruise step and every level kept for a
    /// volume, and the fine levels up to its cap. Under the floor is the caller's.
    pub fn has_level(&self, k: usize, cap: f64) -> bool {
        !self.fine_only.get(k).copied().unwrap_or(false) || self.levels[k] <= cap + 1e-6
    }

    /// Whether a point is closed at every height and every time: its terrain floor is over the ceiling, it is within
    /// the buffer of a keep-out that is always active, standing and from the ground up with no ceiling, or it is
    /// outside every keep-in while one is always active. The search's heuristic leaves such points out (step 4.1).
    pub fn closed_always(&self, p: Sd) -> Option<Block> {
        if self.floor(p).is_some_and(|f| f > self.params.ceiling + 1e-6) {
            return Some(Block { what: What::Terrain, vol: None });
        }
        let timeless = |v: &Vol| v.windows.is_empty() && v.vel == Sd::default();
        let keep_out = self.index.near(p).iter().copied().find(|&k| {
            let v = &self.vols[k as usize];
            v.rule == Rule::KeepOut
                && timeless(v)
                && v.base.is_none()
                && v.top.is_none()
                && v.signed(p) < self.params.zone_buffer
        });
        if let Some(k) = keep_out {
            return Some(Block { what: What::KeepOut, vol: Some(k) });
        }
        let ins = || self.keep_ins.iter().map(|&k| &self.vols[k as usize]);
        (ins().any(timeless) && !ins().any(|v| -v.signed(p) >= self.params.zone_buffer))
            .then_some(Block { what: What::OutsideKeepIn, vol: None })
    }

    /// How far inside the keep-ins a point is, flat (heights aside): the most it is inside any one active at `t`
    /// (true metres, negative outside every one) and that one's name; None when none is active. With `t` None, only
    /// where every keep-in is always active (else None): for a time not known, such as the arrival's.
    pub fn keep_in_margin(&self, p: Sd, t: Option<i64>) -> Option<(f64, &str)> {
        let mut best: Option<(f64, &str)> = None;
        for &k in &self.keep_ins {
            let v = &self.vols[k as usize];
            let on = match t {
                Some(t) => v.active(t),
                None if v.windows.is_empty() => true,
                None => return None,
            };
            if !on {
                continue;
            }
            let inside = -v.dist(p, t.unwrap_or(0));
            if best.is_none_or(|(b, _)| inside > b) {
                best = Some((inside, v.name.as_str()));
            }
        }
        best
    }

    /// Where a point stands against each keep-out (past its `zone_buffer`) and each threat's reach (its ring with
    /// `threat_buffer`, grown since seen) active at `t` whose heights take in `alt`: the volume, whether it is a
    /// threat, and how far outside it the point is (true metres, negative inside). For the binding limits (step 4.4).
    pub fn clearances(&self, p: Sd, alt: f64, t: i64) -> Vec<(u32, bool, f64)> {
        let ground = self.terrain_at(p).0;
        let vb = self.params.zone_buffer.min(ZONE_VERTICAL_BUFFER_MAX);
        let mut out = Vec::new();
        for &k in self.index.near(p).iter() {
            let v = &self.vols[k as usize];
            if !v.active(t) {
                continue;
            }
            match &v.rule {
                Rule::KeepOut if v.within(alt, ground, vb) => out.push((k, false, v.dist(p, t) - self.params.zone_buffer)),
                Rule::Threat { radius, speed, seen_ms, .. } if v.within(alt, ground, 0.0) => {
                    let moved = speed * ((t - seen_ms).max(0) as f64 / 1000.0);
                    out.push((k, true, v.dist(p, t) - radius - moved));
                }
                _ => {}
            }
        }
        out
    }

    /// The highest ground in a point's terrain cell and the floor there, m MSL (None where not held).
    pub fn ground_and_floor(&self, p: Sd) -> (Option<f64>, Option<f64>) {
        self.terrain_at(p)
    }

    /// The terrain floor at a point, m MSL: None where no ground is held there.
    pub fn floor(&self, p: Sd) -> Option<f64> {
        self.terrain.as_ref().and_then(|r| r.floor(p))
    }

    /// Whether a point is in the corridor.
    pub fn in_corridor(&self, p: Sd) -> bool {
        self.tube.holds(p, 0.0)
    }
}

/// The cruise levels when no bands are set, m MSL: every `band_step` from the lowest floor up through the highest
/// (the levels just over a ridge, where the cheapest route usually flies, as fine as ever), then every `cruise_step`
/// to the ceiling (over all the ground, where only the wind and the burn change with height), and just clear of every
/// height a volume reaching the corridor starts or stops at (its floor and top, MSL, each side of its vertical
/// buffer), so a layer between two zones, or the room over or under one, is never stepped over. Over sea or a plain
/// most levels are `cruise_step` apart; over mountains, as before. A 500 m step through the terrain's heights made
/// two of sixteen dumped routes 0.4–0.8% dearer (each flew one level higher over its ridge, which MINCO kept).
///
/// Returns the levels and, for each, whether it is only in the fine run (not a cruise step, not just clear of a
/// volume): a point has those only where the ground near it rises to them (`Constraints::has_level`), so over the sea
/// a point has the cruise steps alone while one by the mountains has every band.
fn cruise_levels(p: &Params, lowest: f64, highest: f64, vols: &[Vol], area: Bbox) -> (Vec<f64>, Vec<bool>) {
    let (fine, step) = (p.band_step.max(1.0), p.cruise_step.max(1.0));
    let on_step = |a: f64| ((a / step).round() * step - a).abs() < 1e-6;
    let mut l: Vec<(f64, bool)> = Vec::new();
    let mut a = (lowest / fine).ceil() * fine;
    // Fine to the first level at or over the highest floor, then coarse from the next cruise step.
    while a <= p.ceiling + 1e-6 && a < highest + fine {
        l.push((a, !on_step(a)));
        a += fine;
    }
    let mut a = (a / step).ceil() * step;
    while a <= p.ceiling + 1e-6 {
        l.push((a, false));
        a += step;
    }
    let clear = p.zone_buffer.min(ZONE_VERTICAL_BUFFER_MAX) + 1.0;
    for v in vols.iter().filter(|v| v.shape.bbox().grow(v.sheet_reach).overlaps(&area)) {
        for h in [&v.base, &v.top].into_iter().flatten().filter(|h| !h.agl) {
            for x in [(h.m - clear).floor(), (h.m + clear).ceil()] {
                if x >= lowest - 1e-6 && x <= p.ceiling + 1e-6 {
                    l.push((x, false));
                }
            }
        }
    }
    // A level both fine and kept for a volume is kept everywhere (false sorts first, and dedup keeps the first).
    l.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    l.dedup_by(|a, b| (a.0 - b.0).abs() < 1.0);
    l.into_iter().unzip()
}

/// The blocks `Ridges` keeps the highest floor of, metres.
const RIDGE_BLOCK_M: f64 = 2_000.0;

impl crate::mesh::Open for Constraints {
    fn open(&self, b: Bbox) -> bool {
        Constraints::open(self, b)
    }

    fn closed(&self, p: Sd) -> bool {
        self.closed_always(p).is_some()
    }
}

#[cfg(test)]
mod tests;
