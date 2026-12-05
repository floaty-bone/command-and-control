use std::collections::BTreeSet;
use std::sync::OnceLock;

use super::*;
use crate::geo::{bearing_deg, distance_m};
use crate::check::Waypoint;
use crate::compile::{Ground, Inputs, Outline, Params, Vehicle, Window, Zone, ZoneKind};
use crate::geo::{destination, Frame};
use crate::mesh::Spec;
use crate::reach::{Aloft, Calm, Winds};
use crate::settings::{resolve, Changes};

const T0: i64 = 1_800_000_000_000;
const KM: f64 = 1000.0;

fn jet() -> &'static (Model, Tables) {
    static JET: OnceLock<(Model, Tables)> = OnceLock::new();
    JET.get_or_init(|| {
        let m = Model::builtin("delta-vtol").expect("the delta wing");
        let t = Tables::build(&m);
        (m, t)
    })
}

fn changes(nums: &[(&str, f64)], choices: &[(&str, &str)]) -> Changes {
    Changes {
        settings: nums.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        choices: choices.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    }
}

struct Scene {
    c: Constraints,
    mesh: Mesh,
    air: AirGrid,
    settings: Settings,
}

fn scene(a: LatLon, b: LatLon, width: f64, ch: &Changes, inputs: Inputs, winds: &dyn Winds) -> Scene {
    let (m, _) = jet();
    let e = resolve(0, &[ch]);
    let v = Vehicle { ceiling_m: m.limits.ceiling_m, wind_limit_mps: m.limits.wind_mps, gust_limit_mps: m.limits.gust_mps, rcs_m2: m.nav.rcs_m2 };
    let frame = Frame::new(a, b);
    let window = Window { from_ms: T0, to_ms: T0 + 3 * 3_600_000 };
    let c = Constraints::compile(frame.clone(), width, Params::from_settings(&e, &v), window, inputs);
    let mesh = Mesh::build(frame.clone(), &Spec::from_settings(&e, width, frame.length), &c.outlines()).expect("a mesh");
    let air = AirGrid::build(&frame, c.area, winds, c.params.ceiling, c.params.band_step, window);
    let mut settings = Settings::from_settings(&e, m);
    settings.budget_ms = 120_000.0;
    // Optimal on the mesh, so the tests can compare against Dijkstra's.
    settings.inflation = 1.0;
    Scene { c, mesh, air, settings }
}

fn run(sc: &Scene, share: f64, alt: f64, s: &Settings, h: Option<&Heuristic>) -> Outcome {
    let (m, t) = jet();
    let start = m.at_share(share, 0);
    let p = Problem { model: m, tables: t, start, alt_m: alt, depart_ms: T0 };
    let built;
    let h = match h {
        Some(h) => h,
        None => {
            built = Heuristic::build(&sc.mesh, &sc.c, m, t, &sc.air, &start, s);
            &built
        }
    };
    search(&sc.mesh, &sc.c, &sc.air, h, &p, s)
}

/// Flies waypoints through a forecast a kilometre at a time, at each waypoint's airspeed: time (s) and fuel.
fn fly(winds: &dyn Winds, share: f64, route: &[Waypoint]) -> (f64, f64) {
    let (m, _) = jet();
    let mut s = m.at_share(share, 0);
    let (mut time, mut used) = (0.0, 0.0);
    for w in route.windows(2) {
        let (a, b) = (w[0], w[1]);
        let d = distance_m(a.at, b.at);
        if d < 1.0 {
            continue;
        }
        let n = (d / 1000.0).ceil() as usize;
        let course = bearing_deg(a.at, b.at);
        for k in 0..n {
            let (f0, f1) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
            let mid = destination(a.at, course, d * (f0 + f1) / 2.0);
            let (h0, h1) = (a.alt_m + (b.alt_m - a.alt_m) * f0, a.alt_m + (b.alt_m - a.alt_m) * f1);
            let air = winds.aloft(mid, (h0 + h1) / 2.0, T0 + (time * 1000.0) as i64).unwrap_or_default();
            let leg = Leg { distance_m: d / n as f64, course_deg: bearing_deg(a.at, b.at), alt_from_m: h0, alt_to_m: h1 };
            let f = perf::leg(m, &s, &leg, &air.wind, air.temp_c, b.airspeed_mps).expect("flyable");
            time += f.time_s;
            used += f.used;
            s = f.end;
        }
    }
    (time, used)
}

/// A jet stream blowing east left of the frame's line: `mps` at its core `core_m` away, falling evenly to nothing
/// `half_m` either side. Its corners fall on the air grid's points, so the grid holds it exactly.
struct Band {
    frame: Frame,
    core_m: f64,
    half_m: f64,
    mps: f64,
}

impl Winds for Band {
    fn aloft(&self, at: LatLon, _: f64, _: i64) -> Option<Aloft> {
        let d = -self.frame.to_sd(at).d;
        let east = self.mps * (1.0 - (d - self.core_m).abs() / self.half_m).max(0.0);
        Some(Aloft { wind: Wind { east_mps: east, north_mps: 0.0 }, temp_c: None, gust_mps: None })
    }
}

#[test]
fn a_jet_stream_to_one_side_bends_the_route_into_it_and_saves_the_time_predicted() {
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 300.0 * KM);
    // 0.05 kg a minute, as this test was set when the cost index was in kilograms.
    let ch = changes(&[("cost_index", 0.17)], &[("bands", "3000")]);
    let band = Band { frame: Frame::new(a, b), core_m: 30.0 * KM, half_m: 20.0 * KM, mps: 20.0 };
    let windy = scene(a, b, 100.0 * KM, &ch, Inputs::default(), &band);
    let calm = scene(a, b, 100.0 * KM, &ch, Inputs::default(), &Calm);
    let w = run(&windy, 0.9, 3000.0, &windy.settings, None);
    let c = run(&calm, 0.9, 3000.0, &calm.settings, None);
    let (w, c) = (w.found.expect("a windy route"), c.found.expect("a calm route"));
    assert!(w.proven && c.proven);
    // Calm, it flies the line; with the band north of it, it goes up into the band.
    assert!(c.visits.iter().all(|v| v.sd.d.abs() < 1.0), "the calm route is the line");
    let north = w.visits.iter().map(|v| -v.sd.d).fold(f64::NEG_INFINITY, f64::max);
    assert!(north > 15.0 * KM, "goes into the stream: {north:.0} m");
    // Flown through the band itself, it takes what the search said, and saves on the line flown through it.
    let (t_route, f_route) = fly(&band, 0.9, &waypoints(&w));
    let (t_line, _) = fly(&band, 0.9, &waypoints(&c));
    assert!((t_route / w.cost.time_s - 1.0).abs() < 0.02, "flown {t_route:.0} s, priced {:.0} s", w.cost.time_s);
    assert!((f_route / w.cost.fuel - 1.0).abs() < 0.02, "flown {f_route:.2} kg, priced {:.2} kg", w.cost.fuel);
    let saved = t_line - t_route;
    assert!(saved > 120.0, "saves {saved:.0} s");
    assert!(((c.cost.time_s - w.cost.time_s) / saved - 1.0).abs() < 0.05, "predicted {:.0} s, saved {saved:.0} s", c.cost.time_s - w.cost.time_s);
}

fn label(cost: f64, left: f64, exposed: f32, visible: f32, t: i64) -> Label {
    Label {
        cost,
        left,
        used: 0.0,
        t,
        state: State { fuel_kg: left, soc: 0.0, v_rc: 0.0, stores: 0 },
        alt: 0.0,
        soft: 0.0,
        levels: 0.0,
        turns: 0.0,
        exposed,
        visible,
        seen: 0.0,
        heading: 0.0,
        airspeed: 0.0,
        change_m: 0.0,
        change_s: 0.0,
        changes: 0,
        kind: JOIN,
        level: 0,
        node: 0,
        prev: NONE,
        next: NONE,
        dead: false,
    }
}

#[test]
fn pruning_keeps_exactly_the_non_dominated_labels() {
    // Hand-built labels at one state, on small grids so that ties and equal labels come up.
    let mut seed = 12345u64;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    for time in [false, true] {
        let mut all = Vec::new();
        for _ in 0..400 {
            // Paying more buys fuel left or less exposure, as the search's labels trade them.
            let cost = next(20);
            let left = cost / 2 + next(6);
            let exposed = 4u64.saturating_sub(cost / 5).saturating_add(next(2));
            all.push(label(cost as f64, left as f64, exposed as f32, next(3) as f32, next(5) as i64 * 60_000));
        }
        let mut labels = Vec::new();
        let mut head = NONE;
        for l in &all {
            file(&mut labels, &mut head, *l, &Tolerance::exact(), time, usize::MAX);
        }
        let key = |l: &Label| (l.cost as i64, -(l.left as i64), l.exposed as i64, l.visible as i64, if time { l.t } else { 0 });
        let kept: BTreeSet<_> = labels.iter().filter(|l| !l.dead).map(key).collect();
        assert_eq!(kept.len(), labels.iter().filter(|l| !l.dead).count(), "no two kept are the same");
        let strictly = |a: &Label, b: &Label| dominates(a, b, &Tolerance::exact(), time) && key(a) != key(b);
        let front: BTreeSet<_> = all.iter().filter(|l| !all.iter().any(|o| strictly(o, l))).map(key).collect();
        assert_eq!(kept, front, "time in state: {time}");
        assert!(front.len() > 3, "a front worth the name: {}", front.len());
    }
    // Past the cap, the costliest goes.
    let mut labels = Vec::new();
    let mut head = NONE;
    for k in 0..5 {
        file(&mut labels, &mut head, label(k as f64, k as f64, 0.0, 0.0, 0), &Tolerance::exact(), false, 3);
    }
    let kept: Vec<f64> = labels.iter().filter(|l| !l.dead).map(|l| l.cost).collect();
    assert_eq!(kept, vec![0.0, 1.0, 2.0]);
}

/// The heuristic where the route is once its start's level change is made, and what the route pays from there.
fn h_after_start(sc: &Scene, h: &Heuristic, f: &Found) -> (f64, f64) {
    let (m, _) = jet();
    let v = f.visits.iter().take_while(|v| v.node == sc.mesh.a).last().unwrap();
    let level = match v.level {
        Level::Cruise(k) => k,
        Level::Floor => sc.c.levels.len() as u16,
        Level::Start => panic!("no level"),
    };
    let state = State { fuel_kg: v.left, soc: 0.0, v_rc: 0.0, stores: 0 };
    (h.cost(m, sc.mesh.a, level, &state), f.cost.total - v.cost)
}

fn keep_out(c: LatLon, r: f64) -> Zone {
    Zone {
        id: "z".into(),
        name: "R-1".into(),
        kind: ZoneKind::KeepOut,
        outline: Outline::Circle { c, r },
        floor: None,
        ceiling: None,
        windows: Vec::new(),
        hostile: false,
    }
}

#[test]
fn the_heuristic_changes_only_the_work_and_inflation_stays_within_its_bound() {
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 45.0, 80.0 * KM);
    let zones = [keep_out(destination(a, 45.0, 40.0 * KM), 8.0 * KM)];
    let ch = changes(&[("cost_index", 0.3)], &[("bands", "1500,2100,2700")]);
    let sc = scene(a, b, 40.0 * KM, &ch, Inputs { zones: &zones, ..Default::default() }, &Calm);
    let with = run(&sc, 0.8, 1500.0, &sc.settings, None);
    let without = run(&sc, 0.8, 1500.0, &sc.settings, Some(&Heuristic::none(sc.mesh.len(), sc.c.levels.len() + sc.c.floor_level as usize)));
    let (fw, fo) = (with.found.as_ref().unwrap(), without.found.as_ref().unwrap());
    assert!((fw.cost.total / fo.cost.total - 1.0).abs() < 1e-3, "{} vs {}", fw.cost.total, fo.cost.total);
    assert!(with.stats.expanded * 2 < without.stats.expanded, "{} vs {}", with.stats.expanded, without.stats.expanded);
    // Round the zone, not through it.
    let centre = sc.c.frame.to_sd(zones[0].outline_centre());
    assert!(fw.visits.iter().all(|v| v.sd.dist(centre) > 8.0 * KM));
    // Admissible where it starts.
    let (m, t) = jet();
    let h = Heuristic::build(&sc.mesh, &sc.c, m, t, &sc.air, &m.at_share(0.8, 0), &sc.settings);
    let (h_there, rest) = h_after_start(&sc, &h, fw);
    assert!(h_there <= rest + 1e-9, "{h_there} > {rest}");
    assert!(h_there > 0.8 * rest, "and worth having: {h_there} of {rest}");
    // Weighted: no worse than the inflation allows, for less work.
    let mut s = sc.settings.clone();
    s.inflation = 1.5;
    let w = run(&sc, 0.8, 1500.0, &s, None);
    let fwi = w.found.as_ref().unwrap();
    assert!(fwi.cost.total <= 1.5 * fw.cost.total + 1e-9, "{} vs {}", fwi.cost.total, fw.cost.total);
    assert!(w.stats.expanded <= with.stats.expanded, "{} vs {}", w.stats.expanded, with.stats.expanded);
}

impl Zone {
    fn outline_centre(&self) -> LatLon {
        match &self.outline {
            Outline::Circle { c, .. } => *c,
            Outline::Polygon(r) => r[0],
        }
    }
}

/// A ridge across the line, 40 km from A: 2,600 m at its crest, a kilometre each side to the plain at 400 m.
struct Ridge(Frame);

impl Ground for Ridge {
    fn ground_msl(&self, p: LatLon) -> Option<f64> {
        let s = self.0.to_sd(p).s;
        Some(400.0 + 2200.0 * (1.0 - ((s - 40.0 * KM).abs() / 1000.0)).max(0.0))
    }
}

#[test]
fn over_a_ridge_the_waypoints_clear_everything_the_search_checked() {
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 0.0, 70.0 * KM);
    let frame = Frame::new(a, b);
    let ridge = Ridge(frame.clone());
    // Airspace from 2,000 m up over the first 30 km: it must stay low, then climb between that and the ridge.
    let shelf = [(-15.0, -15.0), (30.0, -15.0), (30.0, 15.0), (-15.0, 15.0)].map(|(s, d)| frame.to_latlon(Sd::new(s * KM, d * KM)));
    let zones = [Zone { outline: Outline::Polygon(shelf.to_vec()), floor: Some(crate::compile::Alt::msl(2000.0)), ..keep_out(a, 0.0) }];
    let ch = changes(&[("cost_index", 0.3)], &[]);
    let sc = scene(a, b, 20.0 * KM, &ch, Inputs { ground: Some(&ridge), zones: &zones, ..Default::default() }, &Calm);
    let out = run(&sc, 0.8, 1000.0, &sc.settings, None);
    let f = out.found.expect("a route over the ridge");
    assert!(f.cost.changes >= 1, "climbs on the way: {:?}", f.cost);
    let route = waypoints(&f);
    // Under the shelf until it ends.
    for w in &route {
        if frame.to_sd(w.at).s < 29.0 * KM {
            assert!(w.alt_m < 2000.0 - 150.0 + 1.0, "under the shelf: {w:?}");
        }
    }
    // Every piece between waypoints, walked through the compile at the times the search gave, meets nothing hard.
    let mut t = T0;
    for w in route.windows(2) {
        let (p, q) = (frame.to_sd(w[0].at), frame.to_sd(w[1].at));
        let dt = (distance_m(w[0].at, w[1].at) / w[1].airspeed_mps.max(1.0) * 1000.0) as i64;
        let lc = sc.c.leg(p, w[0].alt_m, t, q, w[1].alt_m, t + dt);
        assert!(lc.blocked.is_none(), "{:?} from {:?} to {:?}", lc.blocked, w[0], w[1]);
        t += dt;
    }
    let top = route.iter().map(|w| w.alt_m).fold(0.0, f64::max);
    assert!(top >= 2600.0 + 150.0, "over the crest with its clearance: {top}");
    // Priced as flown, within a few per cent, but for the change made on the spot at A (the departure: step 4.2's).
    let at_a = f.visits.iter().take_while(|v| v.node == f.visits[0].node).last().unwrap();
    let (fuel, time_s) = (f.cost.fuel - (f.visits[0].left - at_a.left), f.cost.time_s - (at_a.t_ms - T0) as f64 / 1000.0);
    let (time, used) = fly(&Calm, 0.8, &route);
    assert!((used / fuel - 1.0).abs() < 0.03, "flown {used:.3} kg, priced {fuel:.3} kg");
    assert!((time / time_s - 1.0).abs() < 0.03, "flown {time:.0} s, priced {time_s:.0} s");
}

#[test]
fn past_its_budget_it_says_so() {
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 120.0 * KM);
    let sc = scene(a, b, 40.0 * KM, &changes(&[], &[]), Inputs::default(), &Calm);
    let mut s = sc.settings.clone();
    s.budget_ms = 0.0;
    let out = run(&sc, 0.8, 1000.0, &s, None);
    assert!(out.stats.budget_hit);
    match out.found {
        Some(f) => assert!(!f.proven),
        None => assert!(out.why_none.unwrap().contains("budget")),
    }
}

#[test]
fn ends_outside_every_keep_in_are_refused_at_once_with_the_nearest() {
    let (m, t) = jet();
    let ao = LatLon::new(31.05, -7.91);
    let zones = [Zone { name: "AO".into(), kind: ZoneKind::KeepIn, ..keep_out(ao, 4.0 * KM) }];
    let e = resolve(0, &[]);
    let plan = |a: LatLon, b: LatLon| {
        let r = Request { inputs: Inputs { zones: &zones, ..Default::default() }, ..request(m, t, a, b, 1000.0, 0.8, &Calm, &e) };
        let began = std::time::Instant::now();
        let o = options(&r);
        (o.why_none, began.elapsed())
    };
    // From 55 km north of the AO across the Atlantic, as the demo's order was: said at once, not after minutes.
    let (why, took) = plan(destination(ao, 0.0, 55.0 * KM), LatLon::new(50.3, -73.1));
    let why = why.expect("refused");
    assert!(why.starts_with("Starts outside every keep-in: AO is 51.0 km away"), "{why}");
    assert!(took.as_secs_f64() < 1.0, "{took:?}");
    // From inside it to outside: the end.
    let (why, _) = plan(ao, destination(ao, 90.0, 30.0 * KM));
    assert!(why.unwrap().starts_with("Ends outside every keep-in: AO is 26.0 km away"));
    // Just inside its edge, within its buffer.
    let (why, _) = plan(destination(ao, 180.0, 3.9 * KM), ao);
    assert!(why.unwrap().contains("inside AO's edge, within its"));
}

#[test]
fn a_closed_corridor_names_what_closed_it() {
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 40.0 * KM);
    // A wall across the corridor, wider than it.
    let f = Frame::new(a, b);
    let wall = [(15.0, -50.0), (25.0, -50.0), (25.0, 50.0), (15.0, 50.0)].map(|(s, d)| f.to_latlon(Sd::new(s * KM, d * KM)));
    let zones = [Zone { outline: Outline::Polygon(wall.to_vec()), ..keep_out(a, 0.0) }];
    let sc = scene(a, b, 20.0 * KM, &changes(&[], &[("bands", "1500")]), Inputs { zones: &zones, ..Default::default() }, &Calm);
    let out = run(&sc, 0.8, 1500.0, &sc.settings, None);
    assert!(out.found.is_none());
    let why = out.why_none.unwrap();
    assert_eq!(why, "No route: keep-out R-1");
}


#[test]
fn auto_widens_the_corridor_until_a_route_gets_round() {
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 60.0 * KM);
    let f = Frame::new(a, b);
    // A wall 30 km wide across the line: the first corridor (20 km) can't get round it, the second (40 km) can.
    let wall = [(25.0, -15.0), (35.0, -15.0), (35.0, 15.0), (25.0, 15.0)].map(|(s, d)| f.to_latlon(Sd::new(s * KM, d * KM)));
    let zones = [Zone { outline: Outline::Polygon(wall.to_vec()), ..keep_out(a, 0.0) }];
    let (m, t) = jet();
    let e = resolve(0, &[&changes(&[("budget", 60_000.0)], &[("bands", "1500")])]);
    let r = Request {
        a,
        b,
        alt_m: 1500.0,
        depart_ms: T0,
        start: m.at_share(0.8, 0),
        model: m,
        tables: t,
        winds: &Calm,
        inputs: Inputs { zones: &zones, ..Default::default() },
        settings: &e,
    };
    let p = plan(&r);
    let widths: Vec<f64> = p.tries.iter().map(|t| t.width_m / KM).collect();
    assert_eq!(widths, vec![20.0, 40.0]);
    assert_eq!(p.tries[0].outcome.why_none.as_deref(), Some("No route: keep-out R-1"));
    let found = p.outcome().unwrap().found.as_ref().expect("round the wall");
    let side = found.visits.iter().map(|v| f.to_sd(v.at).d.abs()).fold(0.0, f64::max);
    assert!(side > 15.0 * KM, "{side}");
}

/// Planning time and memory for 50, 200 and 500 km routes at three spacings, over hills with a keep-out on the line,
/// through a wind that turns and strengthens with height and time: `cargo test -p c2-route --release bench_search --
/// --ignored --nocapture`. The table is kept in ROUTE_PLANNING_PLAN step 4.1.
#[test]
#[ignore]
fn bench_search() {
    struct Hills;
    impl Ground for Hills {
        fn ground_msl(&self, p: LatLon) -> Option<f64> {
            Some(500.0 + 400.0 * (p.lat * 40.0).sin() * (p.lon * 37.0).cos())
        }
    }
    struct Westerly;
    impl Winds for Westerly {
        fn aloft(&self, at: LatLon, alt: f64, t: i64) -> Option<Aloft> {
            let hours = (t - T0) as f64 / 3_600_000.0;
            let speed = 5.0 + alt / 400.0 + 2.0 * hours + 3.0 * (at.lat * 3.0).sin();
            let from = (250.0 + 10.0 * hours + 20.0 * (at.lon * 2.0).cos()).to_radians();
            Some(Aloft { wind: Wind { east_mps: -speed * from.sin(), north_mps: -speed * from.cos() }, temp_c: None, gust_mps: None })
        }
    }
    let (m, t) = jet();
    println!("| Route | Spacing | Corridor | Points | States | Compile | Mesh | Air | Heuristic | Search | Expanded | Labels | Memory | Route |");
    println!("| ----- | ------- | -------- | ------ | ------ | ------- | ---- | --- | --------- | ------ | -------- | ------ | ------ | ----- |");
    for km in [50.0, 200.0, 500.0] {
        for spacing in [4000.0, 2000.0, 1000.0] {
            let a = LatLon::new(31.0, -7.0);
            let b = destination(a, 60.0, km * KM);
            let f = Frame::new(a, b);
            let zones = [keep_out(f.to_latlon(Sd::new(km * KM / 2.0, 3.0 * KM)), 8.0 * KM)];
            let inflation = std::env::var("INFLATION").ok().and_then(|v| v.parse().ok()).unwrap_or(1.2);
            let e = resolve(0, &[&changes(&[("budget", 60_000.0), ("lateral_spacing", spacing), ("heuristic_inflation", inflation)], &[])]);
            let r = Request {
                a,
                b,
                alt_m: 1500.0,
                depart_ms: T0,
                start: m.at_share(1.0, 0),
                model: m,
                tables: t,
                winds: &Westerly,
                inputs: Inputs { zones: &zones, ground: Some(&Hills), ..Default::default() },
                settings: &e,
            };
            let p = plan(&r);
            let Some(tr) = p.tries.last() else {
                println!("| {km} km | {spacing} m | refused: {:?} |", p.refused);
                continue;
            };
            let o = &tr.outcome;
            let route = match &o.found {
                Some(f) => format!(
                    "{:.1} kg, {:.0} min{}",
                    f.cost.fuel,
                    f.cost.time_s / 60.0,
                    if f.proven { "" } else { ", not proven" }
                ),
                None => o.why_none.clone().unwrap_or_default(),
            };
            println!(
                "| {km} km | {:.0} m | {:.0} km | {} | {} | {:.0} ms | {:.0} ms | {:.0} ms | {:.0} ms | {:.0} ms | {} | {} | {:.0} MB | {route} |",
                spacing,
                tr.width_m / KM,
                tr.nodes,
                tr.nodes * tr.levels,
                tr.compile_ms,
                tr.mesh_ms,
                tr.air_ms,
                tr.heuristic_ms,
                o.stats.ms,
                o.stats.expanded,
                o.stats.labels,
                o.stats.bytes as f64 / 1e6,
            );
        }
    }
}



// ---------------------------------------------------------------------------------------------------------------
// Step 4.2: the route and its options

/// `band`, and from `late_ms` on a gale blowing east everywhere: behind an eastbound route, but long after it lands.
struct Later {
    band: Band,
    late_ms: i64,
    mps: f64,
}

impl Winds for Later {
    fn aloft(&self, at: LatLon, alt: f64, t: i64) -> Option<Aloft> {
        if t >= self.late_ms {
            return Some(Aloft { wind: Wind { east_mps: self.mps, north_mps: 0.0 }, temp_c: None, gust_mps: None });
        }
        self.band.aloft(at, alt, t)
    }
}

#[test]
fn the_tailwind_bound_to_a_horizon_takes_only_the_hours_to_it() {
    let a = LatLon::new(31.0, -8.0);
    let frame = Frame::new(a, destination(a, 90.0, 100.0 * KM));
    let calm_then_gale = Later { band: Band { frame: frame.clone(), core_m: 0.0, half_m: 1.0, mps: 0.0 }, late_ms: T0 + 6 * 3_600_000, mps: 60.0 };
    let area = crate::shape::Bbox { s0: -20.0 * KM, d0: -20.0 * KM, s1: 120.0 * KM, d1: 20.0 * KM };
    let window = Window { from_ms: T0, to_ms: T0 + 24 * 3_600_000 };
    let grid = AirGrid::build(&frame, area, &calm_then_gale, 3000.0, 1000.0, window);
    let east = AirGrid::bin(90.0);
    let at = grid.cell_of(crate::geo::Sd::new(50.0 * KM, 0.0));
    assert!(grid.tail_near(at, at, 1, east) >= 59.0, "the whole window holds the gale");
    // Landed by 3 hours in: calm all the way, so nothing off the bound.
    assert_eq!(grid.until(T0 + 3 * 3_600_000).tail_near(at, at, 1, east), 0.0);
    // To 5½ hours the hour after (6) is read too, so the gale is in it; past the window it is the whole window's.
    assert!(grid.until(T0 + 5 * 3_600_000 + 1_800_000).tail_near(at, at, 1, east) >= 59.0);
    assert_eq!(grid.until(T0 + 30 * 3_600_000).tail_near(at, at, 1, east), grid.tail_near(at, at, 1, east));
}

#[test]
fn within_the_horizon_the_route_is_the_same_for_less_work() {
    let (m, t) = jet();
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 300.0 * KM);
    // Fuel limits off: the window is two days, as on the live stack while they are off.
    let e = resolve(0, &[&changes(&[("cost_index", 0.17)], &[("bands", "3000"), ("fuel_limits", "off")])]);
    let band = Band { frame: Frame::new(a, b), core_m: 30.0 * KM, half_m: 20.0 * KM, mps: 20.0 };
    let winds = Later { band, late_ms: T0 + 12 * 3_600_000, mps: 60.0 };
    let r = request(m, t, a, b, 3000.0, 0.9, &winds, &e);
    let (k, _) = Corridor::build(&r, 100.0 * KM).expect("a corridor");
    let s = Settings { budget_ms: 120_000.0, inflation: 1.0, ..Settings::from_settings(&e, m) };
    let (_, _, whole) = k.search(&r, &s);
    let f = whole.found.as_ref().expect("a route");
    assert!(f.proven);
    let flow = tables::least_per_s(m, &t.alts);
    assert!(flow > 0.0);
    let until = plan::horizon(&r, flow, s.cost_index, f.cost.total).expect("a horizon");
    assert!(until >= T0 + (f.cost.time_s * 1000.0) as i64, "the route itself flies within it");
    assert!(until < T0 + 12 * 3_600_000, "the gale is past it: {} h", (until - T0) as f64 / 3.6e6);
    let (_, _, bounded) = k.search(&r, &Settings { horizon_ms: Some(until), ..s.clone() });
    let g = bounded.found.as_ref().expect("a route within it");
    assert!(g.proven);
    let path = |f: &Found| f.visits.iter().map(|v| (v.node, v.alt_m.round() as i64)).collect::<Vec<_>>();
    assert_eq!(path(g), path(f));
    assert_eq!(g.cost.total, f.cost.total);
    assert!(bounded.stats.expanded < whole.stats.expanded, "{} against {}", bounded.stats.expanded, whole.stats.expanded);
}

/// A wind blowing east at `mps` from `from_m` up, calm below.
struct Shear {
    from_m: f64,
    mps: f64,
}

impl Winds for Shear {
    fn aloft(&self, _: LatLon, alt: f64, _: i64) -> Option<Aloft> {
        let east = if alt >= self.from_m { self.mps } else { 0.0 };
        Some(Aloft { wind: Wind { east_mps: east, north_mps: 0.0 }, temp_c: None, gust_mps: None })
    }
}

fn request<'a>(m: &'a Model, t: &'a Tables, a: LatLon, b: LatLon, alt: f64, share: f64, winds: &'a dyn Winds, e: &'a Effective) -> Request<'a> {
    Request { a, b, alt_m: alt, depart_ms: T0, start: m.at_share(share, 0), model: m, tables: t, winds, inputs: Inputs::default(), settings: e }
}

/// The height it cruises at halfway along.
fn cruise_alt(d: &Described) -> f64 {
    let half = (d.points[0].t_ms + d.points.last().unwrap().t_ms) / 2;
    let k = d.points.partition_point(|p| p.t_ms < half).clamp(1, d.points.len() - 1);
    d.points[k].alt_m
}

#[test]
fn with_the_wind_changing_with_height_it_cruises_at_the_band_the_arithmetic_picks() {
    let (m, t) = jet();
    // The search's band arithmetic: the MINCO refinement is free to fly between the bands.
    let e = resolve(0, &[&changes(&[("options", 4.0)], &[("bands", "1500,4500"), ("refine", "off")])]);
    let shear = Shear { from_m: 3000.0, mps: 25.0 };
    let a = LatLon::new(31.0, -8.0);
    for course in [90.0, 270.0] {
        let b = destination(a, course, 200.0 * KM);
        let r = request(m, t, a, b, 1500.0, 0.9, &shear, &e);
        let o = options(&r);
        let route = o.route.as_ref().expect("a route");
        // The arithmetic: what a metre costs at each band through its wind, at the plan's cost index.
        let s = m.at_share(0.9, 0);
        let ci = Settings::from_settings(&e, m).cost_index;
        let head = |alt: f64| shear.aloft(a, alt, T0).unwrap().wind.east_mps * -(course as f64).to_radians().sin();
        let per_m = |alt: f64| tables::best_speed(m, &s, &atmos::at(alt, None), head(alt), ci).unwrap().1;
        let pick = if per_m(4500.0) < per_m(1500.0) { 4500.0 } else { 1500.0 };
        assert!((cruise_alt(route) - pick).abs() < 1.0, "course {course}: cruises at {}, the arithmetic picks {pick}", cruise_alt(route));
        // Every point is placed in time and fuel, in order, and says why it is there.
        assert!(route.points.windows(2).all(|w| w[1].t_ms >= w[0].t_ms && w[1].left <= w[0].left + 1e-6));
        assert!(route.points.iter().all(|p| !p.why.is_empty()));
        if pick == 4500.0 {
            // Said where the climb starts: with no ground held the corridor is open and its points 16 km apart, so the
            // climb's ramp passes one and is said in two pieces ("Climbs to 3,056 m: 49 kt more tailwind", then
            // "Climbs to 4,500 m: burns less up there").
            assert!(route.points.iter().any(|p| p.why.starts_with("Climbs to ") && p.why.contains("kt more tailwind")), "{:?}", route.points.iter().map(|p| &p.why).collect::<Vec<_>>());
            assert!(route.points.iter().any(|p| p.why.starts_with("Climbs to 4,500 m")));
        }
        // The direct line is offered when options are asked for.
        assert!(o.options.iter().any(|d| d.label == "Direct"));
    }
}

#[test]
fn as_fuel_burns_off_it_steps_up() {
    let (m0, _) = jet();
    // Its best height for range rises as it lightens: held to its top airspeed, lighter it flies best in thinner air
    // (15.75 km full, 17.5 km half empty). A step of 1,000 m costs about 0.2 kg over its cruise and saves 2 to 6% a
    // metre, so it pays only over hundreds of kilometres: here a long flight, high, with the fuel its maximum
    // take-off mass allows and an engine that runs in the cold up there.
    let mut m = m0.clone();
    m.limits.ceiling_m = 20_000.0;
    m.limits.flight_time_min = 600.0;
    if let crate::perf::Lift::Jet(j) = &mut m.lift {
        j.temp_min_c = -80.0;
        j.fuel_usable_kg = 60.0;
    }
    let t = Tables::build(&m);
    let e = resolve(0, &[&changes(&[("cost_index", 0.0), ("level_change_cost", 0.0)], &[("bands", "15000,16000,17000,18000,19000")])]);
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 2200.0 * KM);
    let r = request(&m, &t, a, b, 15_000.0, 1.0, &Calm, &e);
    let (k, _) = Corridor::build(&r, 1.0).expect("a corridor");
    let mut s = Settings::from_settings(&e, &m);
    s.budget_ms = 120_000.0;
    s.inflation = 1.0;
    let (_, _, o) = k.search(&r, &s);
    let f = o.found.unwrap_or_else(|| panic!("a route: {:?} {:?}", o.why_none, o.stats));
    // The levels it cruises at, in order: up a step at a time to its highest, then only down, to B (a descent at
    // the end gives back what the climbs cost).
    let mut levels: Vec<i64> = f.visits.iter().filter(|v| v.level != Level::Start).map(|v| v.alt_m.round() as i64).collect();
    levels.dedup();
    let top = levels.iter().position(|&l| l == *levels.iter().max().unwrap()).unwrap();
    assert!(levels[..=top].windows(2).all(|w| w[1] > w[0]) && levels[top..].windows(2).all(|w| w[1] < w[0]), "steps {levels:?}");
    assert!(top >= 2, "two steps up: {levels:?}");
    // Each step is made where the arithmetic says it pays: lighter, higher.
    let d = describe(&f, &k, &r, "Best");
    assert!(d.points.iter().any(|p| p.why.starts_with("Climbs to 16,000 m")), "{:?}", d.points.iter().map(|p| &p.why).collect::<Vec<_>>());
}

#[test]
fn it_arrives_when_asked_by_its_cost_index_then_by_a_hold() {
    let (m, t) = jet();
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 150.0 * KM);
    let arrive = |ch: &[(&str, f64)]| -> (i64, Options) {
        let e = resolve(0, &[&changes(ch, &[("bands", "3000")])]);
        let r = request(m, t, a, b, 3000.0, 0.9, &Calm, &e);
        let o = options(&r);
        (o.route.as_ref().expect("a route").points.last().unwrap().t_ms, o)
    };
    let (slow, _) = arrive(&[("cost_index", 0.0)]);
    let (fast, _) = arrive(&[("cost_index", 5.0)]);
    assert!(slow - fast > 120_000, "the cost index moves the arrival: {} s", (slow - fast) / 1000);
    // Between the two: met by the cost index, within the tolerance.
    let due = (slow + fast) / 2;
    let (t, o) = arrive(&[("arrive_at", due as f64), ("arrival_tolerance", 30.0)]);
    assert!((t - due).abs() <= 30_000, "{} s off: {}", (t - due) / 1000, o.note);
    assert!(!o.note.contains("late") && !o.note.contains("early"), "{}", o.note);
    assert!(o.cost_index > 0.0 && o.cost_index < 5.0);
    // Ten minutes after its slowest: a hold makes it up.
    let due = slow + 600_000;
    let (t, o) = arrive(&[("arrive_at", due as f64)]);
    assert!((t - due).abs() <= 60_000, "{} s off", (t - due) / 1000);
    assert!(o.note.starts_with("Holds 10 min"), "{}", o.note);
    assert!(o.route.unwrap().points.iter().any(|p| p.why.starts_with("Holds")));
    // Before its fastest: it says how late.
    let (_, o) = arrive(&[("arrive_at", (fast - 600_000) as f64)]);
    assert!(o.note.contains("late at the top cost index"), "{}", o.note);
}





#[test]
fn round_a_keep_out_filling_its_corridor_it_plans_within_a_tight_budget() {
    struct Hills;
    impl Ground for Hills {
        fn ground_msl(&self, p: LatLon) -> Option<f64> {
            Some(500.0 + 400.0 * (p.lat * 40.0).sin() * (p.lon * 37.0).cos())
        }
    }
    let (m, t) = jet();
    // The bench's slowest case (a 50 km route round a keep-out filling its corridor) with a budget a loaded node
    // might have (it needs about 2 s on an idle machine; the margin is for one busy with the demo stack): planned round it
    // in time.
    let a = LatLon::new(31.0, -7.0);
    let b = destination(a, 60.0, 50.0 * KM);
    let f = Frame::new(a, b);
    let zones = [keep_out(f.to_latlon(Sd::new(25.0 * KM, 3.0 * KM)), 8.0 * KM)];
    // With the fast, inexact search (`heuristic_inflation` 1.2) a short budget is for.
    let e = resolve(0, &[&changes(&[("budget", 12000.0), ("heuristic_inflation", 1.2)], &[])]);
    let r = Request {
        a,
        b,
        alt_m: 1500.0,
        depart_ms: T0,
        start: m.at_share(1.0, 0),
        model: m,
        tables: t,
        winds: &Calm,
        inputs: Inputs { zones: &zones, ground: Some(&Hills), ..Default::default() },
        settings: &e,
    };
    let o = options(&r);
    let route = o.route.unwrap_or_else(|| panic!("a route: {:?}", o.why_none));
    // Round the keep-out all the same.
    let c = f.to_latlon(Sd::new(25.0 * KM, 3.0 * KM));
    assert!(route.points.iter().all(|p| distance_m(p.at, c) > 8.0 * KM - 1.0));
    assert!(route.points.iter().any(|p| p.why.contains("Round")), "{:?}", route.points.iter().map(|p| &p.why).collect::<Vec<_>>());
}

/// A whole order's planning (the route and its options, as the node plans it) at the default mesh and at finer ones,
/// for the same three routes as `bench_search`: `cargo test -p c2-route --release bench_spacing -- --ignored
/// --nocapture`. `MESHES` picks rows: `fine/lateral/band/radius/inflation;...`.
#[test]
#[ignore]
fn bench_spacing() {
    struct Hills;
    impl Ground for Hills {
        fn ground_msl(&self, p: LatLon) -> Option<f64> {
            Some(500.0 + 400.0 * (p.lat * 40.0).sin() * (p.lon * 37.0).cos())
        }
    }
    struct Westerly;
    impl Winds for Westerly {
        fn aloft(&self, at: LatLon, alt: f64, t: i64) -> Option<Aloft> {
            let hours = (t - T0) as f64 / 3_600_000.0;
            let speed = 5.0 + alt / 400.0 + 2.0 * hours + 3.0 * (at.lat * 3.0).sin();
            let from = (250.0 + 10.0 * hours + 20.0 * (at.lon * 2.0).cos()).to_radians();
            Some(Aloft { wind: Wind { east_mps: -speed * from.sin(), north_mps: -speed * from.cos() }, temp_c: None, gust_mps: None })
        }
    }
    let meshes: Vec<[f64; 5]> = std::env::var("MESHES")
        .unwrap_or_else(|_| "1000/2000/300/3000/1.2".into())
        .split(';')
        .map(|r| {
            let v: Vec<f64> = r.split('/').map(|x| x.trim().parse().unwrap()).collect();
            [v[0], v[1], v[2], v[3], v[4]]
        })
        .collect();
    let (m, t) = jet();
    println!("| Route | Fine | Lateral | Band | Radius | Infl | Order | Compile | Mesh | Air | Heur | Search | Points | Levels | Best | Proven |");
    println!("| ----- | ---- | ------- | ---- | ------ | ---- | ----- | ------- | ---- | --- | ---- | ------ | ------ | ------ | ---- | ------ |");
    for km in [50.0, 200.0, 500.0] {
        for [fine, lateral, band, radius, infl] in &meshes {
            let a = LatLon::new(31.0, -7.0);
            let b = destination(a, 60.0, km * KM);
            let f = Frame::new(a, b);
            let zones = [keep_out(f.to_latlon(Sd::new(km * KM / 2.0, 3.0 * KM)), 8.0 * KM)];
            let e = resolve(0, &[&changes(
                &[
                    ("budget", 60_000.0),
                    ("fine_spacing", *fine),
                    ("lateral_spacing", *lateral),
                    ("band_step", *band),
                    ("fine_radius", *radius),
                    ("heuristic_inflation", *infl),
                ],
                &[],
            )]);
            let r = Request {
                a,
                b,
                alt_m: 1500.0,
                depart_ms: T0,
                start: m.at_share(1.0, 0),
                model: m,
                tables: t,
                winds: &Westerly,
                inputs: Inputs { zones: &zones, ground: Some(&Hills), ..Default::default() },
                settings: &e,
            };
            let t0 = std::time::Instant::now();
            let o = options(&r);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let tr = o.plan.tries.last();
            let (best, proven) = match &o.route {
                Some(d) => (format!("{:.2} kg {:.1} min", d.cost.fuel_used, d.cost.time_s / 60.0), d.proven),
                None => (o.why_none.clone().unwrap_or_default(), false),
            };
            println!(
                "| {km} km | {fine} | {lateral} | {band} | {radius} | {infl} | {ms:.0} ms | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} | {} | {} | {best} | {proven} |",
                tr.map_or(0.0, |t| t.compile_ms),
                tr.map_or(0.0, |t| t.mesh_ms),
                tr.map_or(0.0, |t| t.air_ms),
                tr.map_or(0.0, |t| t.heuristic_ms),
                tr.map_or(0.0, |t| t.outcome.stats.ms),
                tr.map_or(0, |t| t.nodes),
                tr.map_or(0, |t| t.levels),
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Contested (step 4.3)

fn threat(id: &str, at: LatLon, range_m: f64, line_of_sight: bool) -> crate::compile::Threat {
    crate::compile::Threat {
        id: id.into(),
        name: id.into(),
        at,
        range_m,
        ceiling_m: 0.0,
        ceiling_agl: false,
        line_of_sight,
        antenna_m: 0.0,
        speed_mps: 0.0,
        seen_ms: T0,
        uncertainty_m: 0.0,
    }
}

/// Where a described route crosses `s` metres along the frame, across it (m).
fn across_at(f: &Frame, d: &Described, s: f64) -> f64 {
    let sd: Vec<Sd> = d.points.iter().map(|p| f.to_sd(p.at)).collect();
    let k = sd.windows(2).position(|w| (w[0].s - s) * (w[1].s - s) <= 0.0).expect("crosses it");
    let (p, q) = (sd[k], sd[k + 1]);
    let x = if (q.s - p.s).abs() > 1e-9 { (s - p.s) / (q.s - p.s) } else { 0.0 };
    p.d + (q.d - p.d) * x
}

/// A plain at 200 m with a wall 2,000 m high along the line, 4 km to its north, from 10 to 70 km.
struct Wall(Frame);

impl Ground for Wall {
    fn ground_msl(&self, p: LatLon) -> Option<f64> {
        let q = self.0.to_sd(p);
        let on = (q.d - 4.0 * KM).abs() <= 150.0 && q.s >= 10.0 * KM && q.s <= 70.0 * KM;
        Some(if on { 2000.0 } else { 200.0 })
    }
}

#[test]
fn a_line_of_sight_threat_behind_a_ridge_lets_the_route_through_on_the_masked_side() {
    use crate::compile::Masking;
    use crate::mask::{Masks, SharedGround};
    let (m, t) = jet();
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 80.0 * KM);
    let f = Frame::new(a, b);
    let g: SharedGround = std::sync::Arc::new(Wall(f.clone()));
    let masks = Masks::default();
    // 8 km north of the line, its reach (12 km and the 2 km buffer) over the line, the wall between them.
    let threats = [threat("RADAR-1", f.to_latlon(Sd::new(40.0 * KM, 8.0 * KM)), 12.0 * KM, true)];
    let e = resolve(0, &[&changes(&[("corridor_width", 60.0)], &[])]);
    let plan = |masking: Option<Masking>| {
        let r = Request {
            inputs: Inputs { threats: &threats, ground: Some(g.as_ref()), masking, ..Default::default() },
            ..request(m, t, a, b, 1000.0, 0.8, &Calm, &e)
        };
        options(&r).route.expect("a route")
    };
    let hidden = plan(Some(Masking { masks: &masks, ground: &g, generation: 0 }));
    assert_eq!(hidden.cost.exposed_s, 0.0);
    let off = hidden.points.iter().map(|p| f.to_sd(p.at).d.abs()).fold(0.0, f64::max);
    assert!(off < 2.0 * KM, "along the line, in the wall's shade: {off:.0} m off it");
    // Without the ground's shade it must go round the reach, south of it.
    let round = plan(None);
    assert_eq!(round.cost.exposed_s, 0.0);
    assert!(across_at(&f, &round, 40.0 * KM) < -6.0 * KM, "{:.0} m", across_at(&f, &round, 40.0 * KM));
    assert!(hidden.cost.fuel_used < round.cost.fuel_used);
}

#[test]
fn between_two_reaches_the_route_takes_the_gap() {
    let (m, t) = jet();
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 80.0 * KM);
    let f = Frame::new(a, b);
    // Rings of 9 km (7 km and the buffer) at 15 and -5 km across: the line runs through the southern one, and a
    // 2 km gap between them is centred 5 km north of it.
    let threats = [
        threat("N", f.to_latlon(Sd::new(40.0 * KM, 15.0 * KM)), 7.0 * KM, false),
        threat("S", f.to_latlon(Sd::new(40.0 * KM, -5.0 * KM)), 7.0 * KM, false),
    ];
    let e = resolve(0, &[&changes(&[("corridor_width", 80.0)], &[])]);
    let r = Request { inputs: Inputs { threats: &threats, ..Default::default() }, ..request(m, t, a, b, 1500.0, 0.8, &Calm, &e) };
    let o = options(&r);
    let d = o.route.expect("a route");
    assert_eq!(d.cost.exposed_s, 0.0);
    let x = across_at(&f, &d, 40.0 * KM);
    // Between the rings' edges at 4 and 6 km, within what the leg's samples (1 km apart) can graze.
    assert!((3.9 * KM..6.1 * KM).contains(&x), "through the gap: {x:.0} m across");
}

#[test]
fn an_exposure_allowance_saves_what_its_option_says() {
    let (m, t) = jet();
    let a = LatLon::new(31.0, -8.0);
    // A 4 km reach (2 km and the buffer) across the middle of a 20 km route: round it is some 8% further, and two
    // minutes inside it take the route nearly straight through.
    let b = destination(a, 90.0, 20.0 * KM);
    let f = Frame::new(a, b);
    let threats = [threat("SAM-1", f.to_latlon(Sd::new(10.0 * KM, 0.0)), 2.0 * KM, false)];
    let e = resolve(0, &[&changes(&[("corridor_width", 20.0), ("exposure_allowance_s", 120.0)], &[])]);
    let r = Request { inputs: Inputs { threats: &threats, ..Default::default() }, ..request(m, t, a, b, 1500.0, 0.8, &Calm, &e) };
    // By default the plan alone: no other route is planned.
    let alone = options(&r);
    assert!(alone.route.is_some() && alone.options.is_empty(), "{:?}", alone.options.iter().map(|x| &x.label).collect::<Vec<_>>());
    let e = resolve(0, &[&changes(&[("corridor_width", 20.0), ("exposure_allowance_s", 120.0), ("options", 4.0)], &[])]);
    let r = Request { inputs: Inputs { threats: &threats, ..Default::default() }, ..request(m, t, a, b, 1500.0, 0.8, &Calm, &e) };
    let o = options(&r);
    let best = o.route.expect("a route round it");
    assert_eq!(best.cost.exposed_s, 0.0, "avoided");
    let allow = o.options.iter().find(|x| x.label == "allow 120 s").unwrap_or_else(|| {
        panic!("the option: {:?}", o.options.iter().map(|x| &x.label).collect::<Vec<_>>())
    });
    assert_eq!(allow.settings, vec![("exposure_allowance_s", 120.0)]);
    assert!(allow.cost.exposed_s > 0.0 && allow.cost.exposed_s <= 125.0, "{}", allow.cost.exposed_s);
    assert!(allow.cost.fuel_used < best.cost.fuel_used * 0.99, "{} vs {}", allow.cost.fuel_used, best.cost.fuel_used);
    // Where it goes in and comes out is said.
    let whys: Vec<&str> = allow.points.iter().map(|p| p.why.as_str()).collect();
    assert!(whys.contains(&"Into SAM-1's reach") && whys.iter().any(|w| w.starts_with("Out of reach")), "{whys:?}");
    let into = allow.points.iter().position(|p| p.why == "Into SAM-1's reach").unwrap();
    assert!(allow.points[into].exposed && !allow.points[into - 1].exposed);
}

#[test]
fn where_nothing_avoids_a_reach_the_refusal_says_what_the_least_exposed_route_takes() {
    let (m, t) = jet();
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 60.0 * KM);
    let f = Frame::new(a, b);
    // 14 km across a corridor held at 20 km wide.
    let threats = [threat("SAM-1", f.to_latlon(Sd::new(30.0 * KM, 0.0)), 12.0 * KM, false)];
    let e = resolve(0, &[&changes(&[("corridor_width", 20.0)], &[])]);
    let r = Request { inputs: Inputs { threats: &threats, ..Default::default() }, ..request(m, t, a, b, 1500.0, 0.8, &Calm, &e) };
    let o = options(&r);
    assert!(o.route.is_none() && !o.out_of_time);
    let why = o.why_none.unwrap();
    assert!(why.starts_with("No route avoids SAM-1's reach: the least exposed is "), "{why}");
    // Minimised, it is flown through: the same corridor with exposure a cost.
    let e = resolve(0, &[&changes(&[("corridor_width", 20.0)], &[("exposure_mode", "minimise")])]);
    let r = Request { settings: &e, ..r };
    let d = options(&r).route.expect("the least exposed");
    assert!(d.cost.exposed_s > 0.0);
    assert!(why.contains(&format!("is {:.0} s inside it", d.cost.exposed_s)), "{why} vs {}", d.cost.exposed_s);
}

#[test]
fn an_objective_inside_a_reach_is_reached_with_the_least_exposure_and_said() {
    let (m, t) = jet();
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 60.0 * KM);
    let f = Frame::new(a, b);
    let threats = [threat("SAM-1", f.to_latlon(Sd::new(57.0 * KM, 0.0)), 6.0 * KM, false)];
    let e = resolve(0, &[]);
    let r = Request { inputs: Inputs { threats: &threats, ..Default::default() }, ..request(m, t, a, b, 1500.0, 0.8, &Calm, &e) };
    let o = options(&r);
    let d = o.route.unwrap_or_else(|| panic!("{:?}", o.why_none));
    // In through the nearest edge: the reach (8 km) from 49 km, about 11 km at the jet's speed.
    assert!(d.cost.exposed_s > 0.0 && d.cost.exposed_s < 11.0 * KM / 100.0, "{}", d.cost.exposed_s);
    assert!(o.note.starts_with("B is inside SAM-1's reach: "), "{}", o.note);
}

/// What `heuristic::LEVEL_MARGIN` covers: a level metre's least cost between temperatures 1 K apart, and a tailwind's
/// share of it between the lightest and the heaviest, for every vehicle.
#[test]
fn a_level_metre_is_bounded_between_its_samples() {
    for v in ["delta-vtol", "helicopter", "quadcopter"] {
        let m = Model::builtin(v).unwrap();
        let unit = tables::ci_unit(&m);
        let mut worst = 1.0f64;
        for ci in [0.0, 1.0, 5.0] {
            for share in [0.1, 0.55, 1.0] {
                let st = m.at_share(share, 0);
                let mut alt = 0.0;
                while alt <= m.limits.ceiling_m {
                    for head in [0.0, -20.0, 10.0] {
                        let at = |d: f64| tables::best_speed(&m, &st, &atmos::isa_dev(alt, d), head, ci * unit).map(|b| b.1);
                        for k in -10..10 {
                            let (Some(p), Some(q)) = (at(k as f64), at(k as f64 + 1.0)) else { continue };
                            for j in 1..4 {
                                if let Some(x) = at(k as f64 + j as f64 / 4.0) {
                                    worst = worst.min(x / p.min(q));
                                }
                            }
                        }
                    }
                    let a0 = atmos::isa_dev(alt, 0.0);
                    let ratio = |share: f64, w: f64| {
                        let st = m.at_share(share, 0);
                        Some(tables::best_speed(&m, &st, &a0, -w, ci * unit)?.1 / tables::best_speed(&m, &st, &a0, 0.0, ci * unit)?.1)
                    };
                    for w in [4.0, 20.0] {
                        if let (Some(lo), Some(hi), Some(mid)) = (ratio(0.1, w), ratio(1.0, w), ratio(share, w)) {
                            worst = worst.min(mid / lo.min(hi));
                        }
                    }
                    alt += 1000.0;
                }
            }
        }
        assert!(worst >= heuristic::LEVEL_MARGIN, "{v}: {worst}");
    }
}
/// A plateau at 2,000 m.
struct Plateau;

impl Ground for Plateau {
    fn ground_msl(&self, _: LatLon) -> Option<f64> {
        Some(2000.0)
    }
}

#[test]
fn a_start_under_the_ground_inside_a_reach_still_leaves_it() {
    // A given under the ground (a height the ground masks), inside a reach every level over the ground is in: it is
    // judged at the levels it can leave on, so the least exposed way out is flown, not every way refused.
    let (m, t) = jet();
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 40.0 * KM);
    let f = Frame::new(a, b);
    let threats = [threat("MAN-02", f.to_latlon(Sd::new(2.0 * KM, 0.0)), 12.0 * KM, false)];
    let e = resolve(0, &[&changes(&[("corridor_width", 20.0)], &[])]);
    let r = Request {
        inputs: Inputs { threats: &threats, ground: Some(&Plateau), ..Default::default() },
        ..request(m, t, a, b, 1000.0, 0.8, &Calm, &e)
    };
    let o = options(&r);
    let d = o.route.unwrap_or_else(|| panic!("{:?}", o.why_none));
    assert!(d.cost.exposed_s > 0.0);
    assert!(o.note.starts_with("Starts inside MAN-02's reach: "), "{}", o.note);
}

/// TRACK_PLAN step 4: a jet stream too far to one side for the straight corridor to reach, on a route long enough
/// for the track pass. With it, the plan rides the stream in a tube along the track, and costs less.
#[test]
fn the_track_pass_finds_a_jet_stream_the_straight_corridor_cannot_reach() {
    let (m, t) = jet();
    // Fuel limits as the settings say (off while path planning is developed): the node makes the model endless then,
    // and the delta wing can't fly 1,000 km on its charge.
    let mut m = m.clone();
    m.endless = !crate::settings::fuel_on(&resolve(0, &[]));
    let m = &m;
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 1_000.0 * KM);
    // The straight corridor is 250 km wide (±125 km) and the track pass's 400 km (±200 km); the stream blows east
    // 130–230 km north of the line, past the one and within the other.
    let band = Band { frame: Frame::new(a, b), core_m: 180.0 * KM, half_m: 50.0 * KM, mps: 30.0 };
    let plan_of = |track: &str, width: Option<f64>| {
        let mut nums = vec![("cost_index", 0.17), ("budget", 60_000.0)];
        nums.extend(width.map(|w| ("corridor_width", w)));
        let e = resolve(0, &[&changes(&nums, &[("bands", "3000"), ("track", track), ("refine", "off")])]);
        plan(&request(m, t, a, b, 3000.0, 0.9, &band, &e))
    };
    // Today's corridor, the track pass, and for reference one straight corridor wide enough to hold the whole stream.
    let (off, on, wide) = (plan_of("off", None), plan_of("auto", None), plan_of("off", Some(500.0)));
    assert!(off.track.is_none());
    let track = on.track.as_ref().expect("the track pass ran");
    assert!(track.off_m > 150.0 * KM, "the track goes into the stream: {:.0} km", track.off_m / KM);
    let tube = &on.tries[0];
    assert!(tube.bent_m > 150.0 * KM, "the first corridor is the tube along it");
    let found = |p: &Plan| p.outcome().and_then(|o| o.found.clone()).expect("a route");
    let (f_off, f_on, f_wide) = (found(&off), found(&on), found(&wide));
    assert!(f_on.proven && f_wide.proven);
    let north = f_on.visits.iter().map(|v| -v.sd.d).fold(f64::NEG_INFINITY, f64::max);
    assert!(north > 140.0 * KM, "rides the stream: {:.0} km north", north / KM);
    // Cheaper than the straight corridor's route, and as cheap as the wide corridor's.
    assert!(f_on.cost.total < 0.99 * f_off.cost.total, "{:.3} against {:.3}", f_on.cost.total, f_off.cost.total);
    assert!(f_on.cost.total <= 1.001 * f_wide.cost.total, "{:.3} against the wide {:.3}", f_on.cost.total, f_wide.cost.total);
    // No bigger than the straight corridor (the tube is half its width), and smaller than the wide one. Not half its
    // size any more: since the open mesh is 32 km (2026-11-17) the wide corridor's extra width is mostly open and cheap.
    assert!(tube.nodes <= off.tries[0].nodes, "{} points against {}", tube.nodes, off.tries[0].nodes);
    assert!(tube.nodes < wide.tries[0].nodes, "{} points against the wide {}", tube.nodes, wide.tries[0].nodes);
}

/// TRACK_PLAN step 4: a long route with the stream on the line. The track pass runs and stays near the line, so no
/// tube is taken and the plan is today's, route for route.
#[test]
fn with_the_stream_on_the_line_the_plan_is_the_straight_one() {
    let (m, t) = jet();
    let mut m = m.clone();
    m.endless = !crate::settings::fuel_on(&resolve(0, &[]));
    let m = &m;
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 1_000.0 * KM);
    let band = Band { frame: Frame::new(a, b), core_m: 0.0, half_m: 60.0 * KM, mps: 20.0 };
    let plan_of = |track: &str| {
        let e = resolve(0, &[&changes(&[("cost_index", 0.17), ("budget", 60_000.0)], &[("bands", "3000"), ("track", track), ("refine", "off")])]);
        plan(&request(m, t, a, b, 3000.0, 0.9, &band, &e))
    };
    let (off, on) = (plan_of("off"), plan_of("auto"));
    let track = on.track.as_ref().expect("the track pass ran");
    assert!(track.skipped.is_none() && track.spine.is_some(), "it found a track");
    assert!(on.tries.iter().all(|t| t.bent_m == 0.0), "no tube: the track stays {:.0} km off", track.off_m / KM);
    let route = |p: &Plan| p.outcome().and_then(|o| o.found.clone()).expect("a route");
    let (f_off, f_on) = (route(&off), route(&on));
    assert_eq!(f_on.cost.total, f_off.cost.total);
    assert_eq!(f_on.visits.iter().map(|v| v.sd).collect::<Vec<_>>(), f_off.visits.iter().map(|v| v.sd).collect::<Vec<_>>());
}

#[test]
fn in_calm_air_or_on_a_short_route_the_plan_is_the_straight_one() {
    let (m, t) = jet();
    let a = LatLon::new(31.0, -8.0);
    let e = resolve(0, &[&changes(&[("budget", 60_000.0)], &[("bands", "3000"), ("refine", "off")])]);
    // Calm and long: the track pass looks at the air and stops.
    let b = destination(a, 90.0, 1_000.0 * KM);
    let p = plan(&request(m, t, a, b, 3000.0, 0.9, &Calm, &e));
    assert_eq!(p.track.as_ref().and_then(|t| t.skipped.clone()).as_deref(), Some("calm"));
    assert!(p.tries.iter().all(|t| t.bent_m == 0.0));
    // Short: it doesn't run.
    let b = destination(a, 90.0, 300.0 * KM);
    let band = Band { frame: Frame::new(a, b), core_m: 60.0 * KM, half_m: 30.0 * KM, mps: 20.0 };
    assert!(plan(&request(m, t, a, b, 3000.0, 0.9, &band, &e)).track.is_none());
}
