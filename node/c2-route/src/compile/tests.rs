use super::*;
use crate::geo::destination;
use crate::mesh::{Mesh, Spec};
use crate::settings::{resolve, Changes};

const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;
const KM: f64 = 1000.0;

const VEHICLE: Vehicle = Vehicle {
    ceiling_m: 6000.0,
    wind_limit_mps: 20.0,
    gust_limit_mps: 15.0,
    rcs_m2: crate::compile::RCS_UNIT,
};

fn frame() -> Frame {
    let a = LatLon::new(31.0, -7.0);
    Frame::new(a, destination(a, 90.0, 100.0 * KM))
}

fn params(preset: usize, choices: &[(&str, &str)]) -> Params {
    let c = Changes {
        choices: choices.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        ..Default::default()
    };
    Params::from_settings(&resolve(preset, &[&c]), &VEHICLE)
}

fn window() -> Window {
    Window {
        from_ms: T0,
        to_ms: T0 + 120 * MIN,
    }
}

fn compile(p: Params, inputs: Inputs) -> Constraints {
    Constraints::compile(frame(), 40.0 * KM, p, window(), inputs)
}

/// A point in the frame, km.
fn at(s: f64, d: f64) -> Sd {
    Sd::new(s * KM, d * KM)
}

fn ll(s: f64, d: f64) -> LatLon {
    frame().to_latlon(at(s, d))
}

fn square(s0: f64, d0: f64, s1: f64, d1: f64) -> Vec<LatLon> {
    vec![ll(s0, d0), ll(s1, d0), ll(s1, d1), ll(s0, d1)]
}

fn what(c: &Constraints, p: Sd, alt: f64, t: i64) -> Option<What> {
    c.at(p, alt, t).blocked.map(|b| b.what)
}

fn zone(kind: ZoneKind, outline: Outline) -> Zone {
    Zone {
        id: "z-1".into(),
        name: "R-12".into(),
        kind,
        outline,
        floor: None,
        ceiling: None,
        windows: Vec::new(),
        hostile: false,
    }
}

#[test]
fn a_windowed_zone_blocks_only_inside_its_window() {
    let mut z = zone(ZoneKind::KeepOut, Outline::Circle { c: ll(50.0, 0.0), r: 3.0 * KM });
    z.windows = vec![(T0 + 30 * MIN, T0 + 60 * MIN)];
    z.ceiling = Some(Alt::msl(2000.0));
    let zones = [z];
    let c = compile(params(0, &[]), Inputs { zones: &zones, ..Default::default() });
    let inside = at(50.0, 0.0);
    assert_eq!(what(&c, inside, 1000.0, T0 + 10 * MIN), None);
    assert_eq!(what(&c, inside, 1000.0, T0 + 45 * MIN), Some(What::KeepOut));
    assert_eq!(what(&c, inside, 1000.0, T0 + 60 * MIN), None, "the window's end is open");
    // The buffer (500 m) is hard, the soft band (1 km beyond) costed.
    let t = T0 + 45 * MIN;
    assert_eq!(what(&c, at(53.4, 0.0), 1000.0, t), Some(What::KeepOut));
    let soft = c.at(at(53.8, 0.0), 1000.0, t);
    assert!(soft.blocked.is_none() && soft.soft.zone && soft.rate == 0.5);
    assert!(!c.at(at(55.0, 0.0), 1000.0, t).soft.zone);
    // Over its ceiling, past the vertical buffer (150 m), it is flown over.
    assert_eq!(what(&c, inside, 2100.0, t), Some(What::KeepOut));
    assert_eq!(what(&c, inside, 2200.0, t), None);
    let b = c.at(inside, 1000.0, t).blocked.unwrap();
    assert_eq!(c.describe(&b), "Keep-out R-12");
}

#[test]
fn a_keep_in_closes_everything_outside_it_while_active() {
    let mut z = zone(ZoneKind::KeepIn, Outline::Polygon(square(-5.0, -10.0, 60.0, 10.0)));
    z.windows = vec![(T0, T0 + 60 * MIN)];
    let zones = [z];
    let c = compile(params(0, &[]), Inputs { zones: &zones, ..Default::default() });
    let t = T0 + MIN;
    assert_eq!(what(&c, at(30.0, 0.0), 1000.0, t), None);
    assert!(!c.at(at(30.0, 0.0), 1000.0, t).soft.zone);
    assert_eq!(what(&c, at(70.0, 0.0), 1000.0, t), Some(What::OutsideKeepIn));
    assert_eq!(what(&c, at(59.8, 0.0), 1000.0, t), Some(What::OutsideKeepIn), "inside its buffer");
    assert!(c.at(at(59.0, 0.0), 1000.0, t).soft.zone, "inside its soft band");
    assert_eq!(what(&c, at(70.0, 0.0), 1000.0, T0 + 90 * MIN), None, "past its window");
}

#[test]
fn a_watch_zone_is_costed_along_a_leg() {
    let zones = [zone(ZoneKind::Watch, Outline::Polygon(square(40.0, -20.0, 60.0, 20.0)))];
    let c = compile(params(0, &[]), Inputs { zones: &zones, ..Default::default() });
    // 40 km at 100 m/s: 200 s of it inside.
    let leg = c.leg(at(30.0, 0.0), 1000.0, T0, at(70.0, 0.0), 1000.0, T0 + 400_000);
    assert!(leg.blocked.is_none());
    assert!((leg.soft_s - 200.0).abs() < 2.0, "{}", leg.soft_s);
    assert!((leg.cost - 200.0 / 60.0 * 0.5).abs() < 0.02, "{}", leg.cost);
    assert!(!leg.terrain_held && !leg.weather_held);
}

fn sigmet(kind: &str, severity: &str, product: &str, base: f64, top: f64) -> Hazard {
    Hazard {
        id: "h-1".into(),
        kind: kind.into(),
        severity: severity.into(),
        product: product.into(),
        base_m: base,
        top_m: top,
        valid_from_ms: T0,
        valid_to_ms: T0 + 60 * MIN,
        area: square(40.0, -20.0, 60.0, 20.0),
        ..Default::default()
    }
}

#[test]
fn briefing_areas_leave_the_route_to_the_models_cells_and_reports() {
    // Aircraft are flown inside SIGMETs, AIRMETs and G-AIRMETs: none of them closes or costs anything.
    let hazards = [
        sigmet("TS", "", "SIGMET", 3000.0, 9000.0),
        sigmet("VA", "", "SIGMET", 0.0, 0.0),
        sigmet("TURB", "SEV", "AIRMET", 0.0, 0.0),
        sigmet("ICE", "MOD", "G-AIRMET", 0.0, 4000.0),
        sigmet("IFR", "", "G-AIRMET", 0.0, 0.0),
    ];
    let c = compile(params(0, &[]), Inputs { hazards: &hazards, ..Default::default() });
    let t = T0 + 10 * MIN;
    for alt in [1000.0, 5000.0] {
        let here = c.at(at(50.0, 0.0), alt, t);
        assert!(here.blocked.is_none() && !here.soft.any(), "{alt}");
    }
    let leg = c.leg(at(10.0, 0.0), 5000.0, t, at(90.0, 0.0), 5000.0, t + 10 * MIN);
    assert!(leg.blocked.is_none() && leg.cost == 0.0);
    // Nothing for the mesh to refine round.
    assert!(c.outlines().is_empty());
}

#[test]
fn a_storm_cell_moves_and_has_its_bands() {
    let hazards = [Hazard {
        id: "rdt-1".into(),
        kind: "TS".into(),
        product: "RDT".into(),
        top_m: 10_000.0,
        valid_from_ms: T0,
        valid_to_ms: T0 + 120 * MIN,
        // Moving along the track at 20 m/s.
        moving_to_deg: 90.0,
        speed_mps: 20.0,
        area: square(49.0, -1.0, 51.0, 1.0),
        ..Default::default()
    }];
    let c = compile(params(0, &[]), Inputs { hazards: &hazards, ..Default::default() });
    // Standoff 37 km, then a 20 km band.
    assert_eq!(what(&c, at(51.0 + 30.0, 0.0), 3000.0, T0), Some(What::Convective));
    let band = c.at(at(51.0 + 50.0, 0.0), 3000.0, T0);
    assert!(band.blocked.is_none() && band.soft.convection && band.rate == 2.0);
    assert!(!c.at(at(51.0 + 60.0, 0.0), 3000.0, T0).soft.any());
    // Half an hour later it has moved 36 km towards that point.
    assert_eq!(what(&c, at(51.0 + 60.0, 0.0), 3000.0, T0 + 30 * MIN), Some(What::Convective));
    // Behind it, clear.
    assert_eq!(what(&c, at(20.0, 0.0), 3000.0, T0 + 30 * MIN), None);
    // The mesh refines round it where it is at the window's start.
    let o = c.outlines();
    assert_eq!(o.len(), 1);
    assert!(o[0].edge_dist(at(51.0, 0.0)) < 10.0);
}

#[test]
fn a_report_at_a_point_needs_its_levels() {
    let pirep = |base, top| Hazard {
        kind: "TURB".into(),
        severity: "SEV".into(),
        product: "PIREP".into(),
        base_m: base,
        top_m: top,
        at: ll(50.0, 0.0),
        ..Default::default()
    };
    let hazards = [pirep(0.0, 0.0), pirep(2000.0, 3000.0)];
    let c = compile(params(0, &[]), Inputs { hazards: &hazards, ..Default::default() });
    assert_eq!(c.outlines().len(), 1, "the one with no level is dropped");
    // 10 km round it, costed.
    let here = c.at(at(58.0, 0.0), 2500.0, T0);
    assert!(here.blocked.is_none() && here.soft.turbulence);
    assert!(!c.at(at(62.0, 0.0), 2500.0, T0).soft.any());
    assert!(!c.at(at(50.0, 0.0), 3500.0, T0).soft.any());
}

#[test]
fn threats_expose_to_their_ceiling_and_grow_at_their_speed() {
    let threats = [
        Threat {
            id: "t-1".into(),
            name: "T-0412".into(),
            at: ll(50.0, 0.0),
            range_m: 10.0 * KM,
            ceiling_m: 3000.0,
            ceiling_agl: false,
            line_of_sight: true,
            antenna_m: 0.0,
            speed_mps: 0.0,
            seen_ms: T0,
            uncertainty_m: 0.0,
        },
        Threat {
            id: "t-2".into(),
            name: "T-0413".into(),
            at: ll(20.0, 15.0),
            range_m: 2.0 * KM,
            ceiling_m: 0.0,
            ceiling_agl: false,
            line_of_sight: false,
            antenna_m: 0.0,
            speed_mps: 10.0,
            seen_ms: T0,
            uncertainty_m: 0.0,
        },
    ];
    let c = compile(params(0, &[]), Inputs { threats: &threats, ..Default::default() });
    // Ring 10 km plus the 2 km buffer.
    let h = c.at(at(61.0, 0.0), 1000.0, T0);
    assert!(h.blocked.is_none(), "exposure is the search's to judge");
    assert_eq!((h.exposed, h.first_exposed.map(|v| c.name(v))), (1, Some("T-0412")));
    assert!(c.line_of_sight(h.first_exposed.unwrap()));
    assert_eq!(c.at(at(63.0, 0.0), 1000.0, T0).exposed, 0);
    assert_eq!(c.at(at(61.0, 0.0), 3500.0, T0).exposed, 0, "over its ceiling");
    // The moving one: 4 km ring, grown 10 km in 1,000 s.
    assert_eq!(c.at(at(20.0, 5.0), 1000.0, T0).exposed, 0);
    assert_eq!(c.at(at(20.0, 5.0), 1000.0, T0 + 1_000_000).exposed, 1);
    // Exposure seconds along a leg: 24 km of ring across at 100 m/s.
    let leg = c.leg(at(30.0, 0.0), 1000.0, T0, at(70.0, 0.0), 1000.0, T0 + 400_000);
    assert!((leg.exposed_s - 240.0).abs() < 2.0, "{}", leg.exposed_s);
    // The mesh refines round the ring with its buffer.
    match &c.outlines()[0] {
        Shape::Circle { c: centre, r } => assert!(centre.dist(at(50.0, 0.0)) < 0.01 && *r == 12.0 * KM),
        o => panic!("{o:?}"),
    }
}

/// A ridge 200 m wide across the track at 50 km, 1,000 m high, on ground at 100 m; no ground held before 10 km.
struct Ridge(Frame);

impl Ground for Ridge {
    fn ground_msl(&self, p: LatLon) -> Option<f64> {
        let q = self.0.to_sd(p);
        if q.s < 10.0 * KM {
            return None;
        }
        Some(if (q.s - 50.0 * KM).abs() <= 100.0 { 1000.0 } else { 100.0 })
    }
}

#[test]
fn a_line_of_sight_threat_does_not_see_behind_the_ridge() {
    use crate::mask::{Masks, SharedGround};
    let g: SharedGround = std::sync::Arc::new(Ridge(frame()));
    let masks = Masks::default();
    let threat = |id: &str, los: bool, speed: f64| Threat {
        id: id.into(),
        name: id.into(),
        at: ll(40.0, 0.0),
        range_m: 20.0 * KM,
        ceiling_m: 0.0,
        ceiling_agl: false,
        line_of_sight: los,
        antenna_m: 0.0,
        speed_mps: speed,
        seen_ms: T0,
        uncertainty_m: 0.0,
    };
    let exposure = |t: Threat, s: f64, alt: f64, time: i64| {
        let threats = [t];
        let inputs = Inputs {
            threats: &threats,
            ground: Some(g.as_ref()),
            masking: Some(Masking { masks: &masks, ground: &g, generation: 0 }),
            ..Default::default()
        };
        let h = compile(params(0, &[]), inputs).at(at(s, 0.0), alt, time);
        (h.exposed, h.masked)
    };
    // 10 km behind its antenna (110 m MSL) the ridge's 1,000 m top casts shade to about 1,460 m at 55 km.
    assert_eq!(exposure(threat("r", true, 0.0), 55.0, 400.0, T0), (0, 1));
    assert_eq!(exposure(threat("r", true, 0.0), 55.0, 1600.0, T0), (1, 0));
    assert_eq!(exposure(threat("r", true, 0.0), 45.0, 400.0, T0), (1, 0), "in front of the ridge");
    // A ceiling 500 m above the ground: over the ridge (1,000 m) it reaches 1,500 m, over the plain (100 m) 600 m.
    let low = Threat { ceiling_m: 500.0, ceiling_agl: true, ..threat("a", false, 0.0) };
    assert_eq!(exposure(low.clone(), 45.0, 550.0, T0), (1, 0));
    assert_eq!(exposure(low.clone(), 45.0, 650.0, T0), (0, 0), "over its ceiling above the plain");
    assert_eq!(exposure(low, 50.0, 1400.0, T0), (1, 0), "under it above the ridge");
    // Not by line of sight: terrain hides nothing from it.
    assert_eq!(exposure(threat("n", false, 0.0), 55.0, 400.0, T0), (1, 0));
    // A threat that may have moved past 500 m since seen is masked no longer.
    assert_eq!(exposure(threat("m", true, 1.0), 55.0, 400.0, T0 + 400_000), (0, 1));
    assert_eq!(exposure(threat("m", true, 1.0), 55.0, 400.0, T0 + 600_000), (1, 0));
}

#[test]
fn the_terrain_floor_over_a_ridge() {
    let ridge = Ridge(frame());
    let inputs = Inputs { ground: Some(&ridge), ..Default::default() };
    // Range: 150 m over anything within 1 km, or 300 m over the ground.
    let c = compile(params(0, &[]), inputs);
    let floor = |s: f64| c.at(at(s, 0.0), 0.0, T0).floor.unwrap();
    assert_eq!(floor(50.0), 1300.0, "on the ridge, 300 m over it is higher");
    assert_eq!(floor(51.0), 1150.0, "within the radius of the ridge's edge");
    assert_eq!(floor(48.9), 1150.0);
    assert_eq!(floor(51.4), 400.0, "past it");
    assert_eq!(floor(30.0), 400.0);
    assert_eq!(what(&c, at(50.0, 5.0), 1250.0, T0), Some(What::Terrain));
    assert_eq!(what(&c, at(50.0, 5.0), 1350.0, T0), None);
    assert_eq!(what(&c, at(51.0, 5.0), 1100.0, T0), Some(What::Terrain));
    assert_eq!(what(&c, at(51.0, 5.0), 1200.0, T0), None);
    // Bands start at the lowest floor's band (400 m → 500 m) and run to the vehicle's ceiling.
    assert_eq!(c.levels.first(), Some(&500.0));
    assert_eq!(c.levels.last(), Some(&6000.0));
    assert!(c.floor_level);
    // A leg across it below the floor is closed short of the ridge, by the radius.
    let leg = c.leg(at(40.0, 0.0), 1100.0, T0, at(60.0, 0.0), 1100.0, T0 + 200_000);
    let (b, f) = leg.blocked.unwrap();
    assert_eq!(b.what, What::Terrain);
    let met = 40.0 + 20.0 * f;
    assert!((48.7..=48.95).contains(&met), "{met}");
    // Where no ground is held there is no floor, and nothing is closed for it.
    let none = c.at(at(5.0, 0.0), 50.0, T0);
    assert!(!none.terrain_held && none.floor.is_none() && none.blocked.is_none());
    // Contested low: 30 m within 150 m.
    let c = compile(params(3, &[]), inputs);
    let floor = |s: f64| c.at(at(s, 0.0), 0.0, T0).floor.unwrap();
    assert_eq!(floor(50.0), 1030.0);
    assert_eq!(floor(50.5), 130.0);
}

/// Moderate icing from 3,000 to 4,000 m, a 12 m/s gust under 1,000 m, 25 m/s of wind over 5,000 m, rain under 2,000 m;
/// nothing held after two hours.
struct Forecast;

impl Weather for Forecast {
    fn at(&self, _: LatLon, alt: f64, t: i64) -> Option<Wx> {
        if t > T0 + 120 * MIN {
            return None;
        }
        Some(Wx {
            wind_mps: if alt > 5000.0 { 25.0 } else { 8.0 },
            gust_mps: (alt < 1000.0).then_some(12.0),
            icing: if (3000.0..=4000.0).contains(&alt) { 2 } else { 0 },
            edr: 0.05,
            precip_mm_h: if alt < 2000.0 { 1.0 } else { 0.0 },
        })
    }
}

#[test]
fn the_models_hazards() {
    let inputs = Inputs { weather: Some(&Forecast), ..Default::default() };
    let c = compile(params(0, &[]), inputs);
    let p = at(50.0, 0.0);
    assert_eq!(what(&c, p, 3500.0, T0), Some(What::Icing));
    assert_eq!(what(&c, p, 2900.0, T0), Some(What::Icing), "the worse of the levels either side");
    assert_eq!(what(&c, p, 2500.0, T0), None);
    assert_eq!(what(&c, p, 5600.0, T0), Some(What::Wind));
    let low = c.at(p, 500.0, T0);
    assert!(low.weather_held && low.blocked.is_none());
    assert!(low.soft.gust && low.soft.precipitation, "12 m/s is over 70% of 15");
    assert!((low.rate - 0.7).abs() < 1e-9);
    // Tightened under the gust: closed.
    let tight = Changes {
        settings: [("gust_limit".to_string(), 10.0)].into(),
        ..Default::default()
    };
    let c2 = compile(Params::from_settings(&resolve(0, &[&tight]), &VEHICLE), inputs);
    assert_eq!(what(&c2, p, 500.0, T0), Some(What::Gust));
    // Moderate icing tolerated: costed.
    let c3 = compile(params(0, &[("icing_tolerance", "moderate")]), inputs);
    assert!(c3.at(p, 3500.0, T0).soft.icing);
    // Past the hours held, nothing is said.
    let late = c.at(p, 3500.0, T0 + 160 * MIN);
    assert!(!late.weather_held && late.blocked.is_none());
}

#[test]
fn the_settings_and_the_vehicle() {
    let p = params(0, &[]);
    assert_eq!((p.ceiling, p.wind_limit, p.gust_limit), (6000.0, 20.0, 15.0));
    assert_eq!((p.convective_standoff, p.threat_buffer), (37_000.0, 2000.0));
    assert_eq!((p.icing_tolerance, p.turbulence_tolerance), (ICE_NONE, TURB_LIGHT));
    let looser = Changes {
        settings: [("ceiling".to_string(), 9000.0)].into(),
        choices: [("bands".to_string(), "3000, 1500".to_string())].into(),
    };
    let p = Params::from_settings(&resolve(0, &[&looser]), &VEHICLE);
    assert_eq!(p.ceiling, 6000.0, "never above the vehicle's");
    assert_eq!(p.bands, Some(vec![1500.0, 3000.0]));
    let c = compile(p, Inputs::default());
    assert_eq!((c.levels.clone(), c.floor_level), (vec![1500.0, 3000.0], false));
    assert_eq!(what(&c, at(50.0, 0.0), 6100.0, T0), Some(What::Ceiling));
    assert_eq!(c.step, 125.0);
    assert!(c.in_corridor(at(50.0, 19.0)) && !c.in_corridor(at(50.0, 21.0)));
}

#[test]
fn the_mesh_refines_round_what_was_compiled() {
    let zones = [zone(ZoneKind::KeepOut, Outline::Circle { c: ll(50.0, 0.0), r: 5.0 * KM })];
    let c = compile(params(0, &[]), Inputs { zones: &zones, ..Default::default() });
    let spec = Spec::from_settings(&resolve(0, &[]), 40.0 * KM, 0.0);
    let m = Mesh::build(c.frame.clone(), &spec, &c.outlines()).unwrap();
    let edge = m.nearest(at(45.0, 0.0));
    assert_eq!(m.nodes[edge as usize].spacing, 500.0);
    let far = m.nearest(at(25.0, 15.0));
    assert_eq!(m.nodes[far as usize].spacing, 2000.0);
    // No node inside the keep-out is open.
    let t = T0;
    let open_inside = m
        .nodes
        .iter()
        .filter(|n| n.at.dist(at(50.0, 0.0)) < 5.0 * KM && c.at(n.at, 1000.0, t).blocked.is_none())
        .count();
    assert_eq!(open_inside, 0);
}

/// Sizes and times for the plan: `cargo test -p c2-route --release -- --ignored --nocapture bench`.
#[test]
#[ignore]
fn bench_mesh_and_compile() {
    struct Hills;
    impl Ground for Hills {
        fn ground_msl(&self, p: LatLon) -> Option<f64> {
            Some(500.0 + 400.0 * (p.lat * 40.0).sin() * (p.lon * 37.0).cos())
        }
    }
    for km in [50.0, 200.0, 500.0] {
        let a = LatLon::new(31.0, -7.0);
        let f = Frame::new(a, destination(a, 60.0, km * KM));
        let width = crate::mesh::auto_widths(km * KM)[0];
        let zones = [zone(ZoneKind::KeepOut, Outline::Circle { c: f.to_latlon(at(km / 2.0, 3.0)), r: 8.0 * KM })];
        let threats = [Threat {
            id: "t".into(),
            name: "t".into(),
            at: f.to_latlon(at(km / 3.0, -5.0)),
            range_m: 15.0 * KM,
            ceiling_m: 0.0,
            ceiling_agl: false,
            line_of_sight: true,
            antenna_m: 0.0,
            speed_mps: 0.0,
            seen_ms: T0,
            uncertainty_m: 0.0,
        }];
        let t = std::time::Instant::now();
        let c = Constraints::compile(
            f.clone(),
            width,
            params(0, &[]),
            window(),
            Inputs { zones: &zones, threats: &threats, ground: Some(&Hills), weather: Some(&Forecast), ..Default::default() },
        );
        let compiled = t.elapsed();
        let t = std::time::Instant::now();
        let m = Mesh::build(f, &Spec::from_settings(&resolve(0, &[]), width, 0.0), &c.outlines()).unwrap();
        let meshed = t.elapsed();
        println!(
            "{km} km, corridor {:.0} km: compile {:?}, mesh {:?}, {} points, {} joins, {} levels",
            width / KM,
            compiled,
            meshed,
            m.len(),
            m.edges(),
            c.levels.len()
        );
    }
}

#[test]
fn a_line_of_sight_threat_sees_past_its_reach_by_the_side_it_is_shown() {
    // Reach 10 km plus the 2 km buffer; a 1 m² target detected to 20 km (`detection_ratio` 2).
    let threats = [Threat {
        id: "r".into(),
        name: "RADAR-1".into(),
        at: ll(50.0, 0.0),
        range_m: 10.0 * KM,
        ceiling_m: 0.0,
        ceiling_agl: false,
        line_of_sight: true,
        antenna_m: 0.0,
        speed_mps: 0.0,
        seen_ms: T0,
        uncertainty_m: 0.0,
    }];
    let mut p = params(0, &[]);
    // The delta wing's: front 0.05 m² (seen to 9.5 km), side 0.5 (16.8 km), rear 0.1 (11.2 km).
    p.rcs_m2 = [0.05, 0.5, 0.1];
    let c = compile(p, Inputs { threats: &threats, ..Default::default() });
    let here = at(65.0, 0.0);
    let seen = |course: Option<Sd>| {
        let h = c.at_course(here, 1000.0, T0, course);
        (h.exposed, h.visible, h.in_view, h.unhidden)
    };
    assert_eq!(seen(Some(Sd::new(-1.0, 0.0))), (0, false, true, true), "nose on: too small to see at 15 km");
    assert_eq!(seen(Some(Sd::new(0.0, 1.0))), (0, true, true, true), "side on");
    assert_eq!(seen(Some(Sd::new(1.0, 0.0))), (0, false, true, true), "tail on");
    assert_eq!(seen(None), (0, true, true, true), "no course: its largest side");
    let h = c.at(at(65.0, 0.0), 1000.0, T0);
    assert_eq!(h.first_visible.map(|v| c.name(v)), Some("RADAR-1"));
    // Past 20 km nothing sees it; inside the reach it is exposed, not visible.
    let far = c.at(at(71.0, 0.0), 1000.0, T0);
    assert!(!far.in_view && !far.visible);
    let near = c.at(at(60.0, 0.0), 1000.0, T0);
    assert_eq!((near.exposed, near.visible), (1, false));
    // A leg flown side on past it counts its seconds.
    let lc = c.leg(at(65.0, -5.0), 1000.0, T0, at(65.0, 5.0), 1000.0, T0 + 100_000);
    assert!(lc.visible_s > 90.0 && lc.exposed_s == 0.0, "{lc:?}");
    assert!((lc.in_view_s - lc.unhidden_s).abs() < 1e-9 && lc.in_view_s > 99.0);
}

#[test]
fn a_threat_not_sure_where_it_is_reaches_the_further_for_it() {
    let threat = |u: f64| Threat {
        id: "t".into(),
        name: "T".into(),
        at: ll(50.0, 0.0),
        range_m: 10.0 * KM,
        ceiling_m: 0.0,
        ceiling_agl: false,
        line_of_sight: false,
        antenna_m: 0.0,
        speed_mps: 0.0,
        seen_ms: T0,
        uncertainty_m: u,
    };
    let exposed = |u: f64| {
        let threats = [threat(u)];
        compile(params(0, &[]), Inputs { threats: &threats, ..Default::default() }).at(at(63.5, 0.0), 1000.0, T0).exposed
    };
    // 13.5 km off: past its 12 km, inside 12 km and its ±3 km.
    assert_eq!(exposed(0.0), 0);
    assert_eq!(exposed(3.0 * KM), 1);
}

#[test]
fn a_join_profile_checks_as_the_full_check_would() {
    use crate::mask::{Masks, SharedGround};
    let g: SharedGround = std::sync::Arc::new(Ridge(frame()));
    let masks = Masks::default();
    let zones = [
        zone(ZoneKind::KeepOut, Outline::Circle { c: ll(30.0, 5.0), r: 4.0 * KM }),
        Zone { id: "w".into(), ..zone(ZoneKind::Watch, Outline::Polygon(square(60.0, -12.0, 70.0, -2.0))) },
    ];
    let threat = |id: &str, at: LatLon, los: bool, speed: f64| Threat {
        id: id.into(),
        name: id.into(),
        at,
        range_m: 6.0 * KM,
        ceiling_m: 0.0,
        ceiling_agl: false,
        line_of_sight: los,
        antenna_m: 0.0,
        speed_mps: speed,
        seen_ms: T0,
        uncertainty_m: 0.0,
    };
    let threats = [threat("s", ll(45.0, 0.0), true, 0.0), threat("m", ll(80.0, 10.0), false, 2.0)];
    let c = compile(
        params(0, &[]),
        Inputs {
            zones: &zones,
            threats: &threats,
            ground: Some(g.as_ref()),
            masking: Some(Masking { masks: &masks, ground: &g, generation: 0 }),
            ..Default::default()
        },
    );
    // A deterministic spread of joins over the corridor, some flown past the window.
    let mut x: u64 = 12345;
    let mut rnd = || {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 11) as f64 / (1u64 << 53) as f64
    };
    let (mut quiet, mut near) = (0, 0);
    for _ in 0..6000 {
        let p0 = at(rnd() * 100.0, rnd() * 40.0 - 20.0);
        let (len, dir) = (300.0 + rnd() * 1500.0, rnd() * std::f64::consts::TAU);
        let p1 = Sd::new(p0.s + len * dir.cos(), p0.d + len * dir.sin());
        let (a0, a1) = (100.0 + rnd() * 2500.0, 100.0 + rnd() * 2500.0);
        let t0 = T0 + (rnd() * 130.0 * MIN as f64) as i64;
        let t1 = t0 + 60_000;
        let pr = c.profile(p0, p1);
        if pr.quiet {
            quiet += 1;
        } else {
            near += 1;
        }
        assert_eq!(c.leg_profile(&pr, a0, t0, a1, t1), c.leg(p0, a0, t0, p1, a1, t1));
        // Part of it, backwards, as a ramp is checked.
        let (f0, f1) = (rnd(), rnd());
        let q = |f: f64| Sd::new(p0.s + (p1.s - p0.s) * f, p0.d + (p1.d - p0.d) * f);
        assert_eq!(c.leg_near(&pr.vols, q(f1), a1, t1, q(f0), a0, t0), c.leg(q(f1), a1, t1, q(f0), a0, t0));
        // The floor along it errs high: no point of it has a higher floor.
        let top = c.floor_max_along(p0, p1).unwrap_or(f64::NEG_INFINITY);
        for k in 0..=100 {
            let fl = c.floor(q(k as f64 / 100.0));
            assert!(fl.is_none_or(|fl| fl <= top), "{fl:?} over {top}");
        }
    }
    assert!(quiet > 500 && near > 500, "{quiet} quiet, {near} not");
    // What closes a join at every time, for the heuristic, never closes or prices one the check would fly.
    let (mut by_zone, mut by_floor, mut soft) = (0, 0, 0);
    for _ in 0..6000 {
        let p0 = at(rnd() * 100.0, rnd() * 40.0 - 20.0);
        let (len, dir) = (300.0 + rnd() * 1500.0, rnd() * std::f64::consts::TAU);
        let p1 = Sd::new(p0.s + len * dir.cos(), p0.d + len * dir.sin());
        let al = c.always_along(p0, p1);
        for _ in 0..4 {
            let a = 100.0 + rnd() * 2500.0;
            let t0 = T0 + (rnd() * 130.0 * MIN as f64) as i64;
            let t1 = t0 + 60_000;
            let lc = c.leg(p0, a, t0, p1, a, t1);
            if al.closed.is_some() {
                by_zone += 1;
                assert!(lc.blocked.is_some(), "closed at every height, flown at {a}");
            } else if a < al.floor - 1e-3 {
                by_floor += 1;
                assert!(lc.blocked.is_some(), "under the floor {} at {a}", al.floor);
            } else if lc.blocked.is_none() && al.zone_share > 0.0 {
                soft += 1;
                // A minute flown: the soft band costs its share of a minute at the least.
                let least = c.params.costs.zone * al.zone_share;
                assert!(lc.cost >= least - 1e-9, "{} under {least}", lc.cost);
            }
        }
    }
    assert!(by_zone > 50 && by_floor > 50 && soft > 50, "{by_zone} closed, {by_floor} under the floor, {soft} soft");
    // Through the keep-out or into the watch zone, never quiet.
    assert!(c.profile(at(20.0, 5.0), at(40.0, 5.0)).vols.contains(&0));
    assert!(c.profile(at(65.0, -20.0), at(65.0, -10.0)).vols.contains(&1));
}

/// Zones measured on the Earth, not the sheet (GEODESY_PLAN step 6): circles on a 5,000 km line, on it and 250 and
/// 1,000 km off it, read by the compile against Karney's geodesic distance from points round each, from 3 to 80 km
/// past the edge. The sheet alone is off by the cross-track cosine and the sphere's metres (1.2% and more at 1,000 km).
#[test]
fn a_zone_far_off_the_line_is_measured_on_the_ground() {
    use crate::geo::{distance_m, Sd};
    let a = LatLon::new(31.5, -7.9);
    let b = destination(a, 300.0, 5_000.0 * KM);
    let f = Frame::new(a, b);
    let r = 30.0 * KM;
    let mut worst_new = 0.0f64;
    let mut worst_sheet = 0.0f64;
    let (mut metres_new, mut metres_sheet) = (0.0f64, 0.0f64);
    let mut by_gap = [0.0f64; 3];
    for off in [0.0, 250.0, 1000.0] {
        let centre = f.to_latlon(Sd::new(2_500.0 * KM, off * KM));
        let zones = [Zone {
            id: "far".into(),
            name: "FAR".into(),
            kind: ZoneKind::KeepOut,
            outline: Outline::Circle { c: centre, r },
            floor: None,
            ceiling: None,
            windows: Vec::new(),
            hostile: false,
        }];
        let c = Constraints::compile(f.clone(), 2_400.0 * KM, params(0, &[]), window(), Inputs { zones: &zones, ..Default::default() });
        let v = &c.vols[0];
        for course in (0..360).step_by(20) {
            for (g, past) in [3.0, 20.0, 80.0].into_iter().enumerate() {
                let p = destination(centre, course as f64, r + past * KM);
                let truth = distance_m(centre, p) - r;
                let sd = f.to_sd(p);
                let (e_new, e_sheet) = ((v.dist(sd, T0) - truth).abs(), (Shape::Circle { c: f.to_sd(centre), r }.signed_dist(sd) - truth).abs());
                worst_new = worst_new.max(e_new / truth);
                worst_sheet = worst_sheet.max(e_sheet / truth);
                metres_new = metres_new.max(e_new);
                by_gap[g] = by_gap[g].max(e_new);
                metres_sheet = metres_sheet.max(e_sheet);
            }
        }
    }
    assert!(worst_sheet > 0.01, "the sheet alone should be off by over 1%: {worst_sheet}");
    // Near the edge, where the buffers and soft bands are read, a few metres.
    assert!(by_gap[0] < 10.0, "3 km past the edge: {} m", by_gap[0]);
    println!("by the gap: 3 km {:.1} m, 20 km {:.1} m, 80 km {:.1} m", by_gap[0], by_gap[1], by_gap[2]);
    assert!(worst_new < 0.002, "on the ground: {:.4}% at worst (the sheet: {:.2}%)", worst_new * 100.0, worst_sheet * 100.0);
    println!("zone distances: {:.4}% of the gap, {metres_new:.1} m at worst; the sheet alone {:.2}%, {metres_sheet:.0} m", worst_new * 100.0, worst_sheet * 100.0);
}

/// The clearance radius on the ground, not the sheet (GEODESY_PLAN step 6): a lone peak 1,000 km off a 5,000 km
/// line raises the floor everywhere within `terrain_clearance_radius` of it by Karney's distance, and not much past.
/// The sheet's shortfall there is 1.2% of the radius, under a cell at these radii: the raster before this usually
/// covered it by where a peak fell in its cell; now the radius is taken at the true scale, so it always does.
#[test]
fn the_clearance_radius_is_measured_on_the_ground_far_off_the_line() {
    use crate::geo::{distance_m, Sd};
    struct Peak(LatLon);
    impl Ground for Peak {
        fn ground_msl(&self, p: LatLon) -> Option<f64> {
            Some(if distance_m(self.0, p) < 60.0 { 2000.0 } else { 0.0 })
        }
    }
    let a = LatLon::new(31.5, -7.9);
    let f = Frame::new(a, destination(a, 300.0, 5_000.0 * KM));
    let at = Sd::new(2_500.0 * KM, 1_000.0 * KM);
    let peak = f.to_latlon(at);
    let area = Bbox { s0: at.s - 5.0 * KM, d0: at.d - 5.0 * KM, s1: at.s + 5.0 * KM, d1: at.d + 5.0 * KM };
    // Exactly twelve cells: no rounding up to hide a sheet radius short of the true one.
    let (radius, clearance) = (12.0 * terrain::TERRAIN_CELL_M, 150.0);
    let r = terrain::Raster::build(&f, area, &Peak(peak), 300.0, clearance, radius, terrain::TERRAIN_CELL_M);
    let raised = |p: LatLon| r.floor(f.to_sd(p)).is_some_and(|fl| fl >= 2000.0 + clearance - 1.0);
    for course in (0..360).step_by(10) {
        // Inside the radius on the ground, every way: raised.
        let inside = destination(peak, course as f64, radius - 1.0);
        assert!(raised(inside), "{course}°: {} m from the peak, not raised", distance_m(peak, inside));
        // Four cells past it, along the axes: not (a corner of the square reaches √2 out, and a cell's quantisation
        // and the rounding up at the true scale add up to three cells).
        if course % 90 == 0 {
            let out = destination(peak, course as f64, radius + 4.0 * r.cell);
            assert!(!raised(out), "{course}°: {} m out, raised", distance_m(peak, out));
        }
    }
}

#[test]
fn a_bent_tube_compiles_the_ground_only_along_it() {
    struct Plain;
    impl Ground for Plain {
        fn ground_msl(&self, _: LatLon) -> Option<f64> {
            Some(100.0)
        }
    }
    let f = frame();
    let spine = vec![at(0.0, 0.0), at(50.0, -60.0), at(100.0, 0.0)];
    let tube = crate::tube::Tube::along(spine, f.length, 20.0 * KM, 3.0 * KM);
    let inputs = Inputs { ground: Some(&Plain), ..Default::default() };
    let c = Constraints::compile_tube(f.clone(), tube, params(0, &[]), window(), inputs);
    // Its box holds the bend; along the spine the ground is held, far off it (the straight line's middle) not.
    assert!(c.area.d0 <= -70.0 * KM + 1.0 && c.area.d1 >= 10.0 * KM - 1.0);
    assert!(c.in_corridor(at(50.0, -60.0)) && !c.in_corridor(at(50.0, 0.0)));
    assert!(c.floor(at(50.0, -60.0)).is_some() && c.floor(at(25.0, -30.0)).is_some());
    assert_eq!(c.floor(at(50.0, -5.0)), None);
    // Straight, every point of its box is held, as before.
    let s = Constraints::compile(f, 20.0 * KM, params(0, &[]), window(), inputs);
    assert!(s.floor(at(50.0, 0.0)).is_some() && s.in_corridor(at(50.0, 9.0)));
}
