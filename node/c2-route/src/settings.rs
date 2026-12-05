//! The settings a route is planned with (ROUTE_PLANNING_PLAN.md, "The settings"): one table, grouped, each setting
//! with its unit, bounds, default in every built-in preset, which way is tighter, what the agent may do with it and
//! its line of meaning. A mission profile is a preset of them; an order names a preset and changes what it wants.
//!
//! Values the plan gives as "vehicle", "auto", "off", "none" or "now" are a setting's `none`: no number of its own.
//! For a limit, none is always the loosest (the vehicle's own limit, or no limit at all). Bounds that depend on the
//! vehicle ("≤ vehicle") are checked once the vehicle's model exists (step 2.1); here they are the widest sane range.

use std::collections::BTreeMap;
use std::fmt;

/// The table's groups, in the order a screen shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// What a route costs. Changes what is preferred, never what is allowed.
    Objective,
    /// What a route must not do.
    Limits,
    /// How hard it looks.
    Search,
    /// When a better route is worth a change.
    Replan,
    /// Who goes (FLEET_PLAN): how candidates' bids are weighed.
    Assign,
}

impl Group {
    pub fn id(self) -> &'static str {
        match self {
            Group::Objective => "objective",
            Group::Limits => "limits",
            Group::Search => "search",
            Group::Replan => "replan",
            Group::Assign => "assign",
        }
    }
}

/// What a setting's value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Number,
    /// One of a few options, tightest first.
    Choice(&'static [&'static str]),
    /// Comma-separated numbers, each within the bounds.
    List,
    /// Milliseconds since the epoch.
    Time,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Number => "number",
            Kind::Choice(_) => "choice",
            Kind::List => "list",
            Kind::Time => "time",
        }
    }
}

/// Which way a limit gets tighter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tighter {
    /// Not a limit.
    No,
    Lower,
    Higher,
    /// A choice's options are tightest first; a list is tighter as a subset.
    Options,
}

impl Tighter {
    pub fn id(self) -> &'static str {
        match self {
            Tighter::No => "",
            Tighter::Lower => "lower",
            Tighter::Higher => "higher",
            Tighter::Options => "options",
        }
    }
}

/// What the node's agent may do with a setting when the order gives it no bounds (Authority bounds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    /// Any value within the setting's bounds.
    Free,
    /// Only tighter than the order's.
    Tighten,
    /// A person's alone.
    Never,
}

impl Agent {
    pub fn id(self) -> &'static str {
        match self {
            Agent::Free => "free",
            Agent::Tighten => "tighten",
            Agent::Never => "never",
        }
    }
}

/// A default in the table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Def {
    Num(f64),
    Text(&'static str),
    /// The setting's `none`.
    None,
}

pub struct Setting {
    pub key: &'static str,
    pub group: Group,
    pub unit: &'static str,
    pub kind: Kind,
    pub min: f64,
    pub max: f64,
    /// The word for no value, where a setting may have none: "vehicle", "auto", "off", "none", "now".
    pub none: &'static str,
    pub tighter: Tighter,
    pub agent: Agent,
    pub meaning: &'static str,
    /// In the order of `PRESETS`.
    pub defaults: [Def; 4],
}

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub meaning: &'static str,
}

/// The built-in presets, in the order `Setting::defaults` gives their values.
pub const PRESETS: [Preset; 4] = [
    Preset {
        id: "range",
        name: "Range",
        meaning: "As far as it will go: fuel first, the clock a little",
    },
    Preset {
        id: "fastest",
        name: "Fastest",
        meaning: "Range with the cost index at its top: time first",
    },
    Preset {
        id: "contested",
        name: "Contested",
        meaning: "Out of threats' reach, low, buffered, and wary of the forecast",
    },
    Preset {
        id: "contested_low",
        name: "Contested low",
        meaning: "Contested, flown lower still and hidden behind terrain where it can be",
    },
];

/// The preset an order names when it names none: picked by the route (choice 1).
pub const AUTO: &str = "auto";

use Def::{Num, Text};

const fn same(d: Def) -> [Def; 4] {
    [d, d, d, d]
}

/// Range, Fastest, Contested and Contested low, where Fastest is Range and Contested low is Contested.
const fn rc(range: Def, contested: Def) -> [Def; 4] {
    [range, range, contested, contested]
}

const fn objective(
    key: &'static str,
    unit: &'static str,
    min: f64,
    max: f64,
    defaults: [Def; 4],
    meaning: &'static str,
) -> Setting {
    Setting {
        key,
        group: Group::Objective,
        unit,
        kind: Kind::Number,
        min,
        max,
        none: "",
        tighter: Tighter::No,
        agent: Agent::Free,
        meaning,
        defaults,
    }
}

#[allow(clippy::too_many_arguments)]
const fn limit(
    key: &'static str,
    unit: &'static str,
    min: f64,
    max: f64,
    none: &'static str,
    tighter: Tighter,
    defaults: [Def; 4],
    meaning: &'static str,
) -> Setting {
    Setting {
        key,
        group: Group::Limits,
        unit,
        kind: Kind::Number,
        min,
        max,
        none,
        tighter,
        agent: Agent::Tighten,
        meaning,
        defaults,
    }
}

const fn choice(
    key: &'static str,
    group: Group,
    options: &'static [&'static str],
    tighter: Tighter,
    agent: Agent,
    defaults: [Def; 4],
    meaning: &'static str,
) -> Setting {
    Setting {
        key,
        group,
        unit: "",
        kind: Kind::Choice(options),
        min: 0.0,
        max: 0.0,
        none: "",
        tighter,
        agent,
        meaning,
        defaults,
    }
}

const fn search(
    key: &'static str,
    unit: &'static str,
    min: f64,
    max: f64,
    none: &'static str,
    default: Def,
    meaning: &'static str,
) -> Setting {
    Setting {
        key,
        group: Group::Search,
        unit,
        kind: Kind::Number,
        min,
        max,
        none,
        tighter: Tighter::No,
        agent: Agent::Free,
        meaning,
        defaults: same(default),
    }
}

const fn replan(
    key: &'static str,
    unit: &'static str,
    min: f64,
    max: f64,
    default: f64,
    meaning: &'static str,
) -> Setting {
    Setting {
        key,
        group: Group::Replan,
        unit,
        kind: Kind::Number,
        min,
        max,
        none: "",
        tighter: Tighter::No,
        agent: Agent::Free,
        meaning,
        defaults: same(Num(default)),
    }
}

/// The widest a time may be: the year 2100, in milliseconds.
const TIME_MAX: f64 = 4.1e12;

const ADOPT: &[&str] = &["auto", "propose", "ask"];

/// The table. Numbers are first values, to be tuned once the performance model exists (step 2); the plan records
/// the tuning as it happens.
pub static TABLE: &[Setting] = &[
    // Objective: what a route costs. Fuel-denominated weights are kg of fuel for the delta wing, Wh for a battery.
    objective(
        "cost_index",
        "× cruise",
        0.0,
        5.0,
        [Num(0.05), Num(5.0), Num(0.3), Num(0.3)],
        "Time against fuel: a minute is worth this many minutes of cruise burn. 0 is maximum range, 5 as fast as the airframe goes",
    ),
    choice(
        "exposure_mode",
        Group::Objective,
        &["avoid", "minimise", "ignore"],
        Tighter::Options,
        Agent::Never,
        same(Text("avoid")),
        "Avoid: no threat reach where any route avoids it. Minimise: exposure is a cost. A person's to set",
    ),
    Setting {
        agent: Agent::Never,
        ..objective(
            "exposure_allowance_s",
            "s",
            0.0,
            600.0,
            same(Num(0.0)),
            "Free seconds inside a threat's reach before its cost starts. A person's to set",
        )
    },
    objective(
        "exposure_cost",
        "kg/s",
        0.0,
        1000.0,
        same(Num(50.0)),
        "What a second inside a threat's reach, past the allowance, is worth",
    ),
    objective(
        "visibility_cost",
        "kg/s",
        0.0,
        50.0,
        [Num(0.0), Num(0.0), Num(0.2), Num(1.0)],
        "A second seen by a line-of-sight threat outside its reach: detected, not engaged",
    ),
    objective(
        "masking_bonus",
        "",
        0.0,
        1.0,
        [Num(0.0), Num(0.0), Num(0.5), Num(1.0)],
        "Prefer legs hidden from every line-of-sight threat, even where none can see the alternative",
    ),
    objective(
        "detection_ratio",
        "× reach",
        1.0,
        5.0,
        same(Num(2.0)),
        "How far past its reach a line-of-sight threat detects a 1 m² target; a smaller one by the fourth root of its cross-section",
    ),
    objective(
        "hazard_cost.icing",
        "kg/min",
        0.0,
        100.0,
        same(Num(1.0)),
        "A minute in icing within the airframe's tolerance",
    ),
    objective(
        "hazard_cost.turbulence",
        "kg/min",
        0.0,
        100.0,
        same(Num(0.5)),
        "A minute in turbulence within tolerance",
    ),
    objective(
        "hazard_cost.convection",
        "kg/min",
        0.0,
        100.0,
        same(Num(2.0)),
        "A minute within the convective soft band, outside the hard standoff",
    ),
    objective(
        "hazard_cost.precipitation",
        "kg/min",
        0.0,
        100.0,
        same(Num(0.2)),
        "A minute in rain or snow",
    ),
    objective(
        "hazard_cost.gust",
        "kg/min",
        0.0,
        100.0,
        same(Num(0.5)),
        "A minute with gusts above 70% of the limit",
    ),
    objective(
        "level_change_cost",
        "kg",
        0.0,
        10.0,
        rc(Num(0.2), Num(0.1)),
        "Each climb or descent beyond its fuel: keeps the profile from dithering",
    ),
    objective(
        "turn_cost",
        "kg/90°",
        0.0,
        5.0,
        same(Num(0.02)),
        "Each heading change beyond its fuel: keeps the route from zig-zagging",
    ),
    objective(
        "divert_gap_cost",
        "kg/min",
        0.0,
        50.0,
        rc(Num(0.5), Num(0.0)),
        "Each minute flown further than the divert time from any landing site",
    ),
    objective(
        "model_risk",
        "",
        0.0,
        3.0,
        rc(Num(1.0), Num(1.5)),
        "Forecast risk aversion: a leg priced at the mean plus this many times the GFS/ECMWF spread",
    ),
    objective(
        "zone_soft_cost",
        "kg/min",
        0.0,
        100.0,
        same(Num(0.5)),
        "A minute in a watch zone, or within a keep-out's soft band",
    ),
    // Limits: what a route must not do. The agent may only tighten them, unless the order's bounds say more.
    limit(
        "floor",
        "m AGL",
        0.0,
        5000.0,
        "",
        Tighter::Higher,
        [Num(300.0), Num(300.0), Num(60.0), Num(30.0)],
        "Lowest height above the ground anywhere en route",
    ),
    limit(
        "ceiling",
        "m MSL",
        0.0,
        20000.0,
        "vehicle",
        Tighter::Lower,
        same(Def::None),
        "Highest altitude",
    ),
    Setting {
        kind: Kind::List,
        none: "none",
        tighter: Tighter::Options,
        ..limit(
            "bands",
            "m MSL",
            0.0,
            20000.0,
            "none",
            Tighter::Options,
            same(Def::None),
            "Cruise only at these altitudes: coordinating altitudes, ordered levels",
        )
    },
    limit(
        "terrain_clearance",
        "m",
        30.0,
        2000.0,
        "",
        Tighter::Higher,
        [Num(150.0), Num(150.0), Num(60.0), Num(30.0)],
        "Vertical clearance over the highest terrain within the clearance radius",
    ),
    limit(
        "terrain_clearance_radius",
        "m",
        90.0,
        5000.0,
        "",
        Tighter::Higher,
        [Num(1000.0), Num(1000.0), Num(300.0), Num(150.0)],
        "Horizontal radius of the terrain clearance check",
    ),
    limit(
        "reserve_at_b",
        "%",
        0.0,
        100.0,
        "",
        Tighter::Higher,
        rc(Num(15.0), Num(10.0)),
        "Fuel or energy left at B",
    ),
    limit(
        "reserve_at_divert",
        "%",
        3.0,
        100.0,
        "",
        Tighter::Higher,
        same(Num(5.0)),
        "Fuel left at the best landing site, from anywhere on the route",
    ),
    limit(
        "max_time_to_divert",
        "min",
        5.0,
        600.0,
        "off",
        Tighter::Lower,
        rc(Num(30.0), Def::None),
        "Furthest from a landing site: hard if the divert gap cost is 0, else costed",
    ),
    limit(
        "max_bank",
        "°",
        5.0,
        90.0,
        "",
        Tighter::Lower,
        rc(Num(45.0), Num(60.0)),
        "Sets the turn radius drawn and priced",
    ),
    limit(
        "max_load_factor",
        "g",
        1.0,
        10.0,
        "",
        Tighter::Lower,
        rc(Num(2.0), Num(3.0)),
        "Most load in a turn or pull-up",
    ),
    limit(
        "max_climb_rate",
        "m/s",
        0.0,
        100.0,
        "vehicle",
        Tighter::Lower,
        same(Def::None),
        "Fastest climb",
    ),
    limit(
        "max_descent_rate",
        "m/s",
        0.0,
        100.0,
        "vehicle",
        Tighter::Lower,
        same(Def::None),
        "Fastest descent",
    ),
    limit(
        "airspeed_min",
        "m/s",
        0.0,
        400.0,
        "vehicle",
        Tighter::Higher,
        same(Def::None),
        "Slowest the planner may choose",
    ),
    limit(
        "airspeed_max",
        "m/s",
        0.0,
        400.0,
        "vehicle",
        Tighter::Lower,
        same(Def::None),
        "Fastest the planner may choose",
    ),
    limit(
        "wind_limit",
        "m/s",
        0.0,
        100.0,
        "vehicle",
        Tighter::Lower,
        same(Def::None),
        "Most wind it flies in; only ever tightened",
    ),
    limit(
        "gust_limit",
        "m/s",
        0.0,
        100.0,
        "vehicle",
        Tighter::Lower,
        same(Def::None),
        "Most gust it flies in; only ever tightened",
    ),
    choice(
        "weather_constraints",
        Group::Limits,
        &["on", "off"],
        Tighter::Options,
        Agent::Tighten,
        // Off for path-planning development (dev switch, with `fuel_limits` and the sim's `FUEL_LIMITS`).
        same(Text("off")),
        "Whether storm cells, pilot reports and the forecast's icing, turbulence, wind and gust close or cost the route",
    ),
    choice(
        "fuel_limits",
        Group::Limits,
        &["on", "off"],
        Tighter::Options,
        Agent::Tighten,
        // Off for long-route development (dev switch, with `weather_constraints` and the sim's `FUEL_LIMITS`).
        same(Text("off")),
        "Whether fuel or charge limits the route: off, it never runs down and keeps no reserve",
    ),
    choice(
        "icing_tolerance",
        Group::Limits,
        &["none", "trace", "light", "moderate"],
        Tighter::Options,
        Agent::Tighten,
        same(Text("none")),
        "Most icing flown through, up to the airframe's certification",
    ),
    choice(
        "turbulence_tolerance",
        Group::Limits,
        &["none", "light", "moderate", "severe"],
        Tighter::Options,
        Agent::Tighten,
        rc(Text("light"), Text("moderate")),
        "Most turbulence flown through",
    ),
    limit(
        "convective_standoff",
        "km",
        10.0,
        200.0,
        "",
        Tighter::Higher,
        rc(Num(37.0), Num(20.0)),
        "Hard distance from convective cells; 37 km is the airline 20 nm rule",
    ),
    limit(
        "convective_soft_band",
        "km",
        0.0,
        100.0,
        "",
        Tighter::Higher,
        rc(Num(20.0), Num(10.0)),
        "Beyond the standoff, costed by the convection hazard cost",
    ),
    limit(
        "zone_buffer",
        "m",
        0.0,
        10000.0,
        "",
        Tighter::Higher,
        rc(Num(500.0), Num(200.0)),
        "Hard buffer round keep-out zones",
    ),
    limit(
        "zone_soft_band",
        "m",
        0.0,
        20000.0,
        "",
        Tighter::Higher,
        rc(Num(1000.0), Num(300.0)),
        "Beyond the buffer, costed by the zone soft cost",
    ),
    limit(
        "threat_buffer",
        "m",
        0.0,
        50000.0,
        "",
        Tighter::Higher,
        rc(Num(2000.0), Num(1000.0)),
        "Added to every threat ring, for the uncertainty in its range",
    ),
    limit(
        "hover_budget",
        "s",
        0.0,
        600.0,
        "",
        Tighter::Lower,
        rc(Num(90.0), Num(60.0)),
        "Hover and transition time allowed at both ends",
    ),
    Setting {
        kind: Kind::Time,
        agent: Agent::Free,
        ..limit(
            "depart_at",
            "",
            0.0,
            TIME_MAX,
            "now",
            Tighter::No,
            same(Def::None),
            "When it leaves",
        )
    },
    Setting {
        kind: Kind::Time,
        agent: Agent::Free,
        ..limit(
            "arrive_at",
            "",
            0.0,
            TIME_MAX,
            "none",
            Tighter::No,
            same(Def::None),
            "When it should be at B: met by the cost index, then by a hold",
        )
    },
    Setting {
        agent: Agent::Free,
        ..limit(
            "arrival_tolerance",
            "s",
            5.0,
            600.0,
            "",
            Tighter::No,
            rc(Num(60.0), Num(30.0)),
            "How close to the arrival time counts as on time",
        )
    },
    choice(
        "hold_allowed",
        Group::Limits,
        &["no", "outside_reach", "yes"],
        Tighter::Options,
        Agent::Tighten,
        rc(Text("yes"), Text("outside_reach")),
        "Holds to meet the arrival time: anywhere, only outside every threat's reach, or none",
    ),
    limit(
        "max_flight_time",
        "min",
        0.0,
        6000.0,
        "vehicle",
        Tighter::Lower,
        same(Def::None),
        "Longest flight",
    ),
    // Search: how hard it looks. Free to the agent.
    search(
        "lateral_spacing",
        "m",
        500.0,
        16000.0,
        "auto",
        // Auto (2026-11-11): 2 km, coarser on long routes, a hundredth of the distance as 2 km × 2ⁿ, at most 16 km
        // (`mesh::auto_lateral`): 4 km from 400 km, 8 km from 800 km, 16 km from 1,600 km.
        Def::None,
        "Mesh spacing in the open: finer is slower and on long routes no better. Auto: 2 km, coarser on long routes",
    ),
    search(
        "fine_spacing",
        "m",
        90.0,
        2000.0,
        "auto",
        // 250 m at first; 1 km after step 4.2 on the live stack; 500 m on 2026-11-08 (the user allowed 1.5–2× the
        // time for a finer mesh: `bench_spacing`). Auto (2026-11-11): 500 m, or an eighth of lateral_spacing.
        Def::None,
        "Mesh near A, B, hazard edges and threats. Auto: 500 m, an eighth of the open spacing on long routes",
    ),
    search(
        "fine_radius",
        "m",
        0.0,
        50000.0,
        "auto",
        // 10 km at first; step 4.1's benchmark found 3 km gives the same routes for a quarter of the work; 4 km with
        // the finer mesh of 2026-11-08. Auto (2026-11-17, the user: the band round zones was too thick): two fine
        // steps (`mesh::FINE_RADIUS_STEPS`), 1 km on a short route, 4 km on a long one as before.
        Def::None,
        "How far round them the fine mesh reaches. Auto: two fine steps",
    ),
    search(
        "band_step",
        "m",
        100.0,
        1000.0,
        "",
        // 300 m at first; 250 m on 2026-11-08, the performance tables' own step.
        Num(250.0),
        "Altitude band spacing: the forecast and limits are read at it, and a climb is priced by the bands it crosses",
    ),
    search(
        "cruise_step",
        "m",
        100.0,
        2000.0,
        "",
        // 2026-11-17: 500 m, the global models' own spacing above ~1.5 km; the route's height is then refined
        // continuously (MINCO). Every height a zone or hazard starts or stops at is a level too, just clear of it.
        Num(500.0),
        "Cruise levels the search flies between; a level is added just clear of each zone's floor and top",
    ),
    search(
        "fine_level_radius",
        "m",
        0.0,
        200000.0,
        "",
        // 2026-11-17: a point has the band_step levels up to the highest ground this far round it, the cruise_step
        // levels above; over the sea, the cruise steps alone.
        Num(25000.0),
        "How far round a point the ground decides how high its finer levels go",
    ),
    search(
        "open_spacing",
        "m",
        2000.0,
        64000.0,
        "",
        // 16 km at first (TRACK_PLAN); 32 km on 2026-11-17: only the wind changes there, and the global models are
        // 13–25 km apart. Joins are still checked every few hundred metres along their length.
        Num(32000.0),
        "Mesh spacing where only the wind changes: far from zones and threats, over flat ground or sea",
    ),
    search(
        "corridor_width",
        "km",
        10.0,
        500.0,
        "auto",
        Def::None,
        "Auto widens until a route exists or the reach is spent",
    ),
    // The track pass (TRACK_PLAN, 2026-11-12): on a long route in wind, a wide coarse search first, and the corridor
    // bent along its route where it strays far from the line (`search::track`).
    choice(
        "track",
        Group::Search,
        &["auto", "off"],
        Tighter::No,
        Agent::Free,
        same(Text("auto")),
        "On routes over 800 km in wind, a quick wide search finds the track first (round or riding the wind), and the corridor follows it",
    ),
    search(
        "track_width",
        "km",
        100.0,
        4000.0,
        "auto",
        Def::None,
        "Width of the track search. Auto: two fifths of the distance",
    ),
    search(
        "track_spacing",
        "km",
        4.0,
        128.0,
        "auto",
        Def::None,
        "Mesh spacing of the track search. Auto: about a fiftieth of the distance, at most 64 km",
    ),
    search(
        "tube_width",
        "km",
        10.0,
        500.0,
        "auto",
        Def::None,
        "Width of the corridor along the track. Auto: half the straight corridor's",
    ),
    search(
        "budget",
        "ms",
        100.0,
        600000.0,
        "",
        // 2 s, then 8 s (step 4.2); 12 s with the finer mesh of 2026-11-08; then 120 s the same day, the user asking
        // to see every search run to the end rather than fall back (the Atlas orders take 1-15 s exact).
        Num(120000.0),
        "Search time; past it, the best found so far, marked as such",
    ),
    search(
        "heuristic_inflation",
        "",
        1.0,
        3.0,
        "",
        // 1 at first; step 4.1's benchmark found 1.2 gives the same routes for a fiftieth of the search on long ones.
        // Back to 1 on 2026-11-08: over the High Atlas 1.2 took 32-48 s where 1 took 7 s, for a costlier route, and
        // the user wants the exact search seen working.
        Num(1.0),
        "Weighted A*: 1 is optimal on the mesh; 1.2 is faster and at most 20% worse",
    ),
    choice(
        "time_in_state",
        Group::Search,
        &["off", "auto", "on"],
        Tighter::No,
        Agent::Free,
        same(Text("auto")),
        "Carry time as a state, not just a label, where first-in-first-out fails",
    ),
    choice(
        "models",
        Group::Search,
        &["gfs", "ecmwf", "both"],
        Tighter::No,
        Agent::Free,
        same(Text("both")),
        "The forecasts it plans through",
    ),
    search(
        "options",
        "",
        0.0,
        4.0,
        "",
        Num(0.0),
        "Other routes planned besides the plan: other cost indices, Direct, under avoid what allowing exposure saves; 0 none",
    ),
    search(
        "option_diversity",
        "km",
        0.0,
        100.0,
        "",
        Num(10.0),
        "Least spacing between options, so they differ",
    ),
    // The refinement after the search (ROUTE_PLANNING_NEXT §3, `search::refine`): MINCO in space and time together.
    choice(
        "refine",
        Group::Search,
        &["minco", "off"],
        Tighter::No,
        Agent::Free,
        same(Text("minco")),
        "After the search, the route refined as a smooth trajectory (MINCO); kept only where flyable and cheaper",
    ),
    choice(
        "refine_order",
        Group::Search,
        &["jerk", "snap"],
        Tighter::No,
        Agent::Free,
        same(Text("jerk")),
        "What the refinement keeps smooth: jerk, or snap for a gentler trajectory",
    ),
    search(
        "refine_smoothness",
        "",
        0.0,
        1.0,
        "",
        Num(0.01),
        "Smoothness against cost: at 0.01 the first guess's jerk is worth 1% of the route's cost",
    ),
    search("refine_budget", "ms", 0.0, 60000.0, "", Num(3000.0), "Refinement time a route; past it the search's route is kept"),
    search("refine_iterations", "", 1.0, 2000.0, "", Num(500.0), "The most quasi-Newton iterations a try"),
    search(
        "refine_piece",
        "m",
        200.0,
        100000.0,
        "",
        Num(5000.0),
        "A trajectory piece's length; longer on a long route, at most 160 pieces",
    ),
    search(
        "refine_lateral",
        "m",
        0.0,
        50000.0,
        "",
        Num(3000.0),
        "How far either side of the search's route the refinement may move it, where clear",
    ),
    search(
        "refine_vertical",
        "m",
        0.0,
        10000.0,
        "",
        Num(1500.0),
        "How far above or below the search's heights it may move it, where clear",
    ),
    search("refine_tolerance", "m", 1.0, 500.0, "", Num(20.0), "How closely the points flown follow the smooth trajectory"),
    search(
        "refine_accept",
        "%",
        0.0,
        50.0,
        "",
        Num(3.0),
        "The most a smooth route may cost over the search's, whose corners are priced as turned on the spot",
    ),
    search("refine_accel", "m/s²", 0.1, 20.0, "", Num(2.0), "The most speed or climb rate it gains or loses a second"),
    // Re-planning: when a better route is worth a change. The thresholds are the agent's; adopting is a person's.
    replan(
        "check_every",
        "s",
        10.0,
        600.0,
        60.0,
        "How often the route is checked against what has changed",
    ),
    replan(
        "propose_if_time_saved",
        "min",
        0.0,
        60.0,
        3.0,
        "A better route is put forward once it saves this much time",
    ),
    replan(
        "propose_if_fuel_saved",
        "%",
        0.0,
        50.0,
        5.0,
        "Or this much fuel",
    ),
    replan(
        "propose_if_exposure_cut",
        "s",
        0.0,
        600.0,
        1.0,
        "Or cuts exposure by this much",
    ),
    choice(
        "adopt.new_order",
        Group::Replan,
        ADOPT,
        Tighter::No,
        Agent::Never,
        same(Text("auto")),
        "A new order's route: flown at once, proposed, or asked about. A person's to set",
    ),
    choice(
        "adopt.better_route",
        Group::Replan,
        ADOPT,
        Tighter::No,
        Agent::Never,
        same(Text("propose")),
        "A better route found in flight. A person's to set",
    ),
    choice(
        "adopt.hard_breach",
        Group::Replan,
        &["auto", "propose"],
        Tighter::No,
        Agent::Never,
        same(Text("auto")),
        "A re-plan forced by a limit the route would break. A person's to set",
    ),
    // Assign: who goes (FLEET_PLAN). Each candidate's bid is scored Σ weight × term, lower better.
    choice(
        "assign_by",
        Group::Assign,
        ASSIGN_BY,
        Tighter::No,
        Agent::Free,
        same(Text("soonest")),
        "Who goes: soonest on station, cheapest in fuel, most left after, or custom (the weights below)",
    ),
    assign("assign_weight.time", "/min", 0.0, 10.0, 1.0, "A minute later on station. Used with assign_by custom"),
    assign("assign_weight.fuel", "/%", 0.0, 10.0, 0.1, "A percent of fuel or charge used getting there. Used with assign_by custom"),
    assign(
        "assign_weight.left",
        "/%",
        0.0,
        10.0,
        0.1,
        "A percent less left once there: what the asset is still good for. Used with assign_by custom",
    ),
    assign("assign_weight.exposure", "/s", 0.0, 100.0, 2.0, "A second inside a threat's reach on the way"),
    assign("assign_weight.busy", "", 0.0, 100.0, 5.0, "Taking an asset off the order it is on"),
    assign(
        "assign_weight.expendable",
        "",
        0.0,
        100.0,
        10.0,
        "Taken off an expendable asset's score for an Engage: the cheap one first where there is risk",
    ),
    assign("assign_min_margin", "%", 0.0, 50.0, 10.0, "Below this margin over the runner-up a choice is close, and says so"),
    assign("bid_budget_s", "s", 2.0, 120.0, 10.0, "How long bids are waited for; one late or missing is priced rough"),
    choice(
        "bid_mode",
        Group::Assign,
        &["quick", "full"],
        Tighter::No,
        Agent::Free,
        same(Text("quick")),
        "Quick: each bid's route without its options; full: planned as an order would be",
    ),
];

/// `assign_by`'s options. Each but custom is a set of weights (`assign_weights`).
pub const ASSIGN_BY: &[&str] = &["soonest", "cheapest", "most_left", "custom"];

const fn assign(key: &'static str, unit: &'static str, min: f64, max: f64, default: f64, meaning: &'static str) -> Setting {
    Setting {
        key,
        group: Group::Assign,
        unit,
        kind: Kind::Number,
        min,
        max,
        none: "",
        tighter: Tighter::No,
        agent: Agent::Free,
        meaning,
        defaults: same(Num(default)),
    }
}

/// What a bid's score weighs (FLEET_PLAN step 1): a minute to station, a percent used, a percent less left, a second
/// exposed, being taken off another order, and the bonus an expendable asset has for an Engage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssignWeights {
    pub time: f64,
    pub fuel: f64,
    pub left: f64,
    pub exposure: f64,
    pub busy: f64,
    pub expendable: f64,
}

/// The weights `assign_by` names, or the settings' own with custom.
pub fn assign_weights(e: &Effective) -> AssignWeights {
    let n = |k: &str, d: f64| match e.get(k) {
        Some(Value::Num(x)) => *x,
        _ => d,
    };
    let custom = AssignWeights {
        time: n("assign_weight.time", 1.0),
        fuel: n("assign_weight.fuel", 0.1),
        left: n("assign_weight.left", 0.1),
        exposure: n("assign_weight.exposure", 2.0),
        busy: n("assign_weight.busy", 5.0),
        expendable: n("assign_weight.expendable", 10.0),
    };
    let by = match e.get("assign_by") {
        Some(Value::Text(t)) => t.as_str(),
        _ => "soonest",
    };
    match by {
        "custom" => custom,
        "cheapest" => AssignWeights { time: 0.2, fuel: 1.0, left: 0.1, ..custom },
        "most_left" => AssignWeights { time: 0.2, fuel: 0.1, left: 1.0, ..custom },
        _ => AssignWeights { time: 1.0, fuel: 0.1, left: 0.1, ..custom },
    }
}

pub fn find(key: &str) -> Option<&'static Setting> {
    TABLE.iter().find(|s| s.key == key)
}

pub fn preset_index(id: &str) -> Option<usize> {
    PRESETS.iter().position(|p| p.id == id)
}

/// A setting's value once a preset and an order's changes are applied.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Num(f64),
    Text(String),
    /// The setting's `none`.
    None,
}

impl Value {
    fn of(d: Def) -> Value {
        match d {
            Def::Num(n) => Value::Num(n),
            Def::Text(t) => Value::Text(t.to_string()),
            Def::None => Value::None,
        }
    }
}

/// What a plan changes, as an order or a saved preset says it: numbers, and choices (lists, and numbers set to none).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub settings: BTreeMap<String, f64>,
    pub choices: BTreeMap<String, String>,
}

/// How far an agent may move one numeric setting.
#[derive(Debug, Clone, PartialEq)]
pub struct Bounds {
    pub setting: String,
    pub min: f64,
    pub max: f64,
}

/// Every setting's value.
pub type Effective = BTreeMap<&'static str, Value>;

fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        let s = format!("{n:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

struct Shown<'a>(&'a Setting, &'a Value);

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Shown(s, v) = self;
        match v {
            Value::Num(n) if s.unit.is_empty() || s.kind == Kind::Time => write!(f, "{}", number(*n)),
            Value::Num(n) => write!(f, "{} {}", number(*n), s.unit),
            Value::Text(t) if s.kind == Kind::List && !s.unit.is_empty() => write!(f, "{t} {}", s.unit),
            Value::Text(t) => write!(f, "{t}"),
            Value::None => write!(f, "{}", s.none),
        }
    }
}

fn range(s: &Setting) -> String {
    let unit = if s.unit.is_empty() {
        String::new()
    } else {
        format!(" {}", s.unit)
    };
    format!("{}–{}{unit}", number(s.min), number(s.max))
}

/// A list's numbers, each within the setting's bounds.
fn list(s: &Setting, text: &str) -> Result<Vec<f64>, String> {
    text.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| {
            let n: f64 = t
                .parse()
                .map_err(|_| format!("{}: '{t}' is not a number", s.key))?;
            if !(s.min..=s.max).contains(&n) {
                return Err(format!("{}: {} is outside {}", s.key, number(n), range(s)));
            }
            Ok(n)
        })
        .collect()
}

/// Whether the changes name only settings the table has, each within its bounds and of its kind: an unknown name is
/// refused, since a typo must not silently do nothing.
pub fn check(c: &Changes) -> Result<(), String> {
    for (key, &n) in &c.settings {
        let s = find(key).ok_or_else(|| format!("Unknown setting: {key}"))?;
        match s.kind {
            Kind::Number | Kind::Time => {}
            Kind::Choice(options) => {
                return Err(format!("{key} is one of {}, not a number", options.join(", ")));
            }
            Kind::List => return Err(format!("{key} is a list of numbers, given as text")),
        }
        if !n.is_finite() || !(s.min..=s.max).contains(&n) {
            return Err(format!("{key}: {} is outside {}", number(n), range(s)));
        }
    }
    for (key, text) in &c.choices {
        let s = find(key).ok_or_else(|| format!("Unknown setting: {key}"))?;
        match s.kind {
            Kind::Choice(options) if options.contains(&text.as_str()) => {}
            Kind::Choice(options) => {
                return Err(format!(
                    "{key}: '{text}' is not one of {}",
                    options.join(", ")
                ));
            }
            Kind::List if text.is_empty() || text == s.none => {}
            Kind::List => {
                list(s, text)?;
            }
            Kind::Number | Kind::Time if !s.none.is_empty() && text == s.none => {}
            Kind::Number | Kind::Time if s.none.is_empty() => {
                return Err(format!("{key} needs a number"));
            }
            Kind::Number | Kind::Time => {
                return Err(format!("{key} is a number or '{}'", s.none));
            }
        }
        if c.settings.contains_key(key) {
            return Err(format!("{key} is given twice"));
        }
    }
    Ok(())
}

/// Whether an order's bounds name numeric settings, the right way round.
pub fn check_bounds(bounds: &[Bounds]) -> Result<(), String> {
    for b in bounds {
        let s = find(&b.setting).ok_or_else(|| format!("Unknown setting: {}", b.setting))?;
        if !matches!(s.kind, Kind::Number | Kind::Time) {
            return Err(format!("{}: bounds are for numbers only", s.key));
        }
        if !(b.min <= b.max) {
            return Err(format!("{}: bounds {}–{} are the wrong way round", s.key, number(b.min), number(b.max)));
        }
    }
    Ok(())
}

/// Whether the weather closes or costs the route (`weather_constraints`): storm cells, pilot reports and the
/// forecast's icing, turbulence, wind and gust. The wind still times and fuels it either way.
pub fn weather_on(e: &Effective) -> bool {
    !matches!(e.get("weather_constraints"), Some(Value::Text(t)) if t == "off")
}

/// Whether fuel or charge limits the route (`fuel_limits`): off, the vehicle never runs down (`Model::endless`),
/// keeps no reserve, and may fly for `ENDLESS_FLIGHT_MIN`.
pub fn fuel_on(e: &Effective) -> bool {
    !matches!(e.get("fuel_limits"), Some(Value::Text(t)) if t == "off")
}

/// Whether fuel limits range where no order's settings are at hand (who can take an order, the sim): the built-in
/// presets' own value.
pub fn fuel_on_by_default() -> bool {
    fuel_on(&resolve(0, &[]))
}

/// The longest flight with `fuel_limits` off, minutes.
pub const ENDLESS_FLIGHT_MIN: f64 = 48.0 * 60.0;

/// Every setting's value: the built-in preset's, then each layer's changes over it (a saved preset's, then the
/// order's). Assumes the changes passed `check`.
pub fn resolve(preset: usize, layers: &[&Changes]) -> Effective {
    let mut out: Effective = TABLE
        .iter()
        .map(|s| (s.key, Value::of(s.defaults[preset])))
        .collect();
    for c in layers {
        for (key, &n) in &c.settings {
            if let Some(s) = find(key) {
                out.insert(s.key, Value::Num(n));
            }
        }
        for (key, text) in &c.choices {
            let Some(s) = find(key) else { continue };
            let v = match s.kind {
                Kind::Choice(_) => Value::Text(text.clone()),
                Kind::List if text.is_empty() || text == s.none => Value::None,
                Kind::List => Value::Text(text.clone()),
                Kind::Number | Kind::Time => Value::None,
            };
            out.insert(s.key, v);
        }
    }
    out
}

/// The numeric settings, for `Route.settings_used`.
pub fn numbers(e: &Effective) -> BTreeMap<String, f64> {
    e.iter()
        .filter_map(|(k, v)| match v {
            Value::Num(n) => Some((k.to_string(), *n)),
            _ => None,
        })
        .collect()
}

/// Whether `proposed` is at least as tight as `base` for this limit. None is always the loosest.
pub fn as_tight(s: &Setting, proposed: &Value, base: &Value) -> bool {
    if proposed == base {
        return true;
    }
    match (s.tighter, proposed, base) {
        (_, Value::None, _) => false,
        (Tighter::Lower | Tighter::Higher | Tighter::Options, _, Value::None) => true,
        (Tighter::Lower, Value::Num(p), Value::Num(b)) => p <= b,
        (Tighter::Higher, Value::Num(p), Value::Num(b)) => p >= b,
        (Tighter::Options, Value::Text(p), Value::Text(b)) => match s.kind {
            Kind::Choice(options) => {
                let at = |t: &str| options.iter().position(|o| *o == t);
                matches!((at(p), at(b)), (Some(p), Some(b)) if p <= b)
            }
            // A list is tighter as a subset of the altitudes allowed.
            Kind::List => {
                let (Ok(p), Ok(b)) = (list(s, p), list(s, b)) else {
                    return false;
                };
                p.iter().all(|x| b.iter().any(|y| (x - y).abs() < 0.5))
            }
            _ => false,
        },
        _ => false,
    }
}

/// Whether the node's agent may plan with `proposed` where the order it answers to allows `base` (Authority bounds):
/// within the order's bounds where it gives them; otherwise any objective, search or re-plan value, a limit only
/// tightened, and never a person's settings. The first refusal names its setting.
pub fn agent_may(base: &Effective, bounds: &[Bounds], proposed: &Effective) -> Result<(), String> {
    for s in TABLE {
        let (Some(p), Some(b)) = (proposed.get(s.key), base.get(s.key)) else {
            continue;
        };
        if p == b {
            continue;
        }
        if let Some(bound) = bounds.iter().find(|x| x.setting == s.key) {
            match p {
                Value::Num(n) if (bound.min..=bound.max).contains(n) => continue,
                _ => {
                    return Err(format!(
                        "{}: {} is outside the {}–{} the order allows the agent",
                        s.key,
                        Shown(s, p),
                        number(bound.min),
                        number(bound.max)
                    ));
                }
            }
        }
        match s.agent {
            Agent::Free => {}
            Agent::Never => {
                return Err(format!(
                    "{} is a person's to set: {} stays {}",
                    s.key,
                    s.key,
                    Shown(s, b)
                ));
            }
            Agent::Tighten if as_tight(s, p, b) => {}
            Agent::Tighten => {
                return Err(format!(
                    "{}: {} loosens the order's {}; an agent may only tighten it",
                    s.key,
                    Shown(s, p),
                    Shown(s, b)
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(settings: &[(&str, f64)], choices: &[(&str, &str)]) -> Changes {
        Changes {
            settings: settings.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            choices: choices
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn every_preset_is_within_its_own_bounds() {
        for (i, p) in PRESETS.iter().enumerate() {
            for s in TABLE {
                match (s.kind, s.defaults[i]) {
                    (Kind::Number | Kind::Time, Def::Num(n)) => assert!(
                        (s.min..=s.max).contains(&n),
                        "{} {}: {n} outside {}",
                        p.id,
                        s.key,
                        range(s)
                    ),
                    (Kind::Number | Kind::Time | Kind::List, Def::None) => {
                        assert!(!s.none.is_empty(), "{} {} has no none", p.id, s.key)
                    }
                    (Kind::Choice(options), Def::Text(t)) => {
                        assert!(options.contains(&t), "{} {}: {t}", p.id, s.key)
                    }
                    (kind, d) => panic!("{} {}: {d:?} for a {kind:?}", p.id, s.key),
                }
            }
        }
    }

    #[test]
    fn the_table_is_whole() {
        let mut keys: Vec<_> = TABLE.iter().map(|s| s.key).collect();
        keys.sort();
        let before = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), before, "a key is in the table twice");
        for s in TABLE {
            assert!(!s.meaning.is_empty(), "{} has no meaning", s.key);
            assert!(s.min <= s.max, "{}", s.key);
            if s.agent == Agent::Tighten {
                assert_ne!(s.tighter, Tighter::No, "{} tightens which way?", s.key);
            }
            if let Kind::Choice(options) = s.kind {
                assert!(options.len() >= 2, "{}", s.key);
            }
        }
    }

    #[test]
    fn presets_differ_as_the_plan_says() {
        let range = resolve(0, &[]);
        let fastest = resolve(1, &[]);
        let contested = resolve(2, &[]);
        let low = resolve(3, &[]);
        assert_eq!(fastest["cost_index"], Value::Num(5.0));
        let differ = |a: &Effective, b: &Effective| {
            TABLE
                .iter()
                .filter(|s| a[s.key] != b[s.key])
                .map(|s| s.key)
                .collect::<Vec<_>>()
        };
        assert_eq!(differ(&range, &fastest), vec!["cost_index"]);
        assert_eq!(contested["floor"], Value::Num(60.0));
        assert_eq!(contested["max_time_to_divert"], Value::None);
        assert_eq!(
            differ(&contested, &low),
            vec![
                "visibility_cost",
                "masking_bonus",
                "floor",
                "terrain_clearance",
                "terrain_clearance_radius"
            ]
        );
    }

    #[test]
    fn unknown_and_out_of_bounds_settings_are_refused() {
        assert_eq!(
            check(&changes(&[("flor", 100.0)], &[])),
            Err("Unknown setting: flor".into())
        );
        assert_eq!(
            check(&changes(&[("terrain_clearance", 10.0)], &[])),
            Err("terrain_clearance: 10 is outside 30–2000 m".into())
        );
        assert!(check(&changes(&[("icing_tolerance", 1.0)], &[])).is_err());
        assert_eq!(
            check(&changes(&[], &[("icing_tolerance", "heavy")])),
            Err("icing_tolerance: 'heavy' is not one of none, trace, light, moderate".into())
        );
        assert!(check(&changes(&[], &[("floor", "off")])).is_err());
        assert!(check(&changes(&[], &[("bands", "1500,abc")])).is_err());
        assert!(check(&changes(&[], &[("bands", "1500,90000")])).is_err());
        assert!(check(&changes(&[("max_time_to_divert", 20.0)], &[("max_time_to_divert", "off")])).is_err());
        assert!(
            check(&changes(
                &[("floor", 120.0), ("cost_index", 1.0)],
                &[("max_time_to_divert", "off"), ("bands", "1500, 3000"), ("models", "gfs")]
            ))
            .is_ok()
        );
        assert!(check_bounds(&[Bounds { setting: "floor".into(), min: 100.0, max: 50.0 }]).is_err());
        assert!(check_bounds(&[Bounds { setting: "models".into(), min: 0.0, max: 1.0 }]).is_err());
    }

    #[test]
    fn an_agent_may_tighten_but_not_loosen() {
        let base = resolve(0, &[]);
        let may = |c: Changes| agent_may(&base, &[], &resolve(0, &[&c]));
        // Tighter limits pass.
        assert!(may(changes(&[("floor", 500.0), ("reserve_at_b", 20.0)], &[])).is_ok());
        assert!(may(changes(&[("ceiling", 3000.0)], &[("bands", "1500")])).is_ok());
        assert!(may(changes(&[], &[("turbulence_tolerance", "none")])).is_ok());
        // Objective, search and re-plan values are its own.
        assert!(may(changes(&[("cost_index", 2.0), ("budget", 500.0), ("check_every", 30.0)], &[])).is_ok());
        // Looser limits fail, naming the setting.
        let e = may(changes(&[("floor", 100.0)], &[])).unwrap_err();
        assert!(e.starts_with("floor: 100 m AGL loosens the order's 300 m AGL"), "{e}");
        assert!(may(changes(&[], &[("max_time_to_divert", "off")])).is_err());
        assert!(may(changes(&[], &[("icing_tolerance", "light")])).is_err());
        // And a person's settings are never its own.
        let e = may(changes(&[], &[("exposure_mode", "minimise")])).unwrap_err();
        assert!(e.starts_with("exposure_mode is a person's to set"), "{e}");
        assert!(may(changes(&[("exposure_allowance_s", 30.0)], &[])).is_err());
        assert!(may(changes(&[], &[("adopt.better_route", "auto")])).is_err());
    }

    #[test]
    fn a_preset_change_is_judged_by_what_it_sets() {
        // Contested's floor is 60 m: picking it loosens a Range order's 300 m.
        let base = resolve(0, &[]);
        assert!(agent_may(&base, &[], &resolve(2, &[])).unwrap_err().starts_with("floor"));
        // A list narrowed is tighter; one widened is not.
        let banded = changes(&[], &[("bands", "1500,3000")]);
        let base = resolve(0, &[&banded]);
        let narrower = changes(&[], &[("bands", "3000")]);
        let wider = changes(&[], &[("bands", "1500,3000,4500")]);
        assert!(agent_may(&base, &[], &resolve(0, &[&narrower])).is_ok());
        assert!(agent_may(&base, &[], &resolve(0, &[&wider])).is_err());
        assert!(agent_may(&base, &[], &resolve(0, &[])).is_err());
    }

    #[test]
    fn the_operator_can_widen_what_the_agent_may_do() {
        let base = resolve(0, &[]);
        let bounds = [Bounds {
            setting: "floor".into(),
            min: 100.0,
            max: 400.0,
        }];
        let at = |floor: f64| resolve(0, &[&changes(&[("floor", floor)], &[])]);
        // Lower than the order's 300 m, within the bounds: passes.
        assert!(agent_may(&base, &bounds, &at(150.0)).is_ok());
        // Outside them, either way: fails.
        assert!(agent_may(&base, &bounds, &at(50.0)).is_err());
        assert!(agent_may(&base, &bounds, &at(450.0)).is_err());
        // Bounds can open a person's setting too: the operator gave it.
        let allow = [Bounds {
            setting: "exposure_allowance_s".into(),
            min: 0.0,
            max: 30.0,
        }];
        let p = resolve(0, &[&changes(&[("exposure_allowance_s", 20.0)], &[])]);
        assert!(agent_may(&base, &allow, &p).is_ok());
    }
}
