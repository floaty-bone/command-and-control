use super::*;
use crate::compile::{Inputs, Outline, Params, Vehicle, Window, Zone, ZoneKind};
use crate::geo::{destination, Frame};
use crate::perf::{Model, Wind};
use crate::reach::{disc_spec, field, Aloft, Speed, Uniform, Way};
use crate::settings::resolve;

const T0: i64 = 1_800_000_000_000;
const KM: f64 = 1000.0;

fn site(id: &str, kind: Kind, from: LatLon, course: f64, km: f64) -> Site {
    Site { id: id.into(), name: id.into(), kind, at: destination(from, course, km * KM), elevation_m: Some(0.0) }
}

fn keep_out(from: LatLon, corners: &[(f64, f64)]) -> Zone {
    // Corners as km east and north of `from`.
    let pt = |&(e, n): &(f64, f64)| destination(destination(from, 90.0, e * KM), 0.0, n * KM);
    Zone {
        id: "z-1".into(),
        name: "R-12".into(),
        kind: ZoneKind::KeepOut,
        outline: Outline::Polygon(corners.iter().map(pt).collect()),
        floor: None,
        ceiling: None,
        windows: Vec::new(),
        hostile: false,
    }
}

struct Fixed {
    m: Model,
    from: LatLon,
    zones: Vec<Zone>,
    alt: f64,
}

impl Fixed {
    fn new() -> Fixed {
        let from = LatLon::new(31.0, -7.5);
        // A wall right across the disc 5 km south, and a box round a point 5 km east.
        let zones = vec![
            keep_out(from, &[(-40.0, -5.0), (40.0, -5.0), (40.0, -6.0), (-40.0, -6.0)]),
            keep_out(from, &[(3.0, -2.0), (7.0, -2.0), (7.0, 2.0), (3.0, 2.0)]),
        ];
        Fixed { m: Model::builtin("quadcopter").unwrap(), from, zones, alt: 400.0 }
    }

    fn table(&self, sites: &[Site], landing: Landing, reserve: f64) -> Vec<Divert> {
        let w = Uniform(Aloft { wind: Wind { east_mps: 4.0, north_mps: 0.0 }, temp_c: None, gust_mps: Some(6.0) });
        let f = Flyer::new(&self.m, &w, Speed::BestRange, self.alt);
        let spec = disc_spec(20.0 * KM);
        let frame = Frame::new(self.from, self.from);
        let v = Vehicle { ceiling_m: 3000.0, wind_limit_mps: 12.0, gust_limit_mps: 15.0, rcs_m2: crate::compile::RCS_UNIT };
        let p = Params::from_settings(&resolve(0, &[]), &v);
        let window = Window { from_ms: T0, to_ms: T0 + 3_600_000 };
        let c = Constraints::compile(frame.clone(), spec.width, p, window, Inputs { zones: &self.zones, ..Default::default() });
        let mut features = c.outlines();
        features.extend(sites.iter().map(|s| crate::shape::Shape::Point(frame.to_sd(s.at))));
        let mesh = Mesh::build(frame, &spec, &features).unwrap();
        let start = self.m.at_share(0.5, 0);
        let fl = field(&mesh, &c, &f, &start, mesh.a, Way::Out, T0, self.m.left(&start));
        let sc = Scene {
            mesh: &mesh,
            constraints: &c,
            flyer: &f,
            field: &fl,
            start,
            t_ms: T0,
            full: self.m.left(&self.m.full(0)),
            reserve,
            landing,
        };
        table(&sc, sites)
    }
}

fn whys(t: &[Divert]) -> Vec<(&str, &str)> {
    t.iter().map(|d| (d.site.id.as_str(), d.why.as_str())).collect()
}

#[test]
fn the_divert_table_on_a_fixed_scene() {
    let fx = Fixed::new();
    let from = fx.from;
    let sites = [
        site("GMMX", Kind::Airport(3), from, 0.0, 12.0),
        site("home", Kind::Home, from, 270.0, 6.0),
        site("H-1", Kind::Heliport, from, 90.0, 5.0),
        site("LS-002", Kind::Marked, from, 180.0, 8.0),
        site("FAR", Kind::Airport(2), from, 45.0, 60.0),
        site("LS-003", Kind::Marked, from, 300.0, 9.0),
    ];
    let landing = Landing { wind_mps: 12.0, gust_mps: 15.0, runway_only: false };
    let t = fx.table(&sites, landing, 0.05);
    assert_eq!(
        whys(&t),
        [
            ("home", ""),
            // 3 km further than LS-003, but an airport.
            ("GMMX", ""),
            ("LS-003", ""),
            ("H-1", "Inside Keep-out R-12"),
            ("LS-002", "Behind Keep-out R-12"),
            ("FAR", "Out of reach"),
        ]
    );
    let home = &t[0];
    assert!(home.time_s > 0.0 && home.used > 0.0 && home.left_share < 0.5 && home.left_share > 0.35, "{home:?}");
    assert!((home.wind_mps - 4.0).abs() < 1e-9 && (home.gust_mps - 6.0).abs() < 1e-9);
    assert!(t[1].merit < t[2].merit);
    // Upwind it uses more than downwind at the same distance.
    let east = fx.table(&[site("E", Kind::Marked, from, 60.0, 10.0), site("W", Kind::Marked, from, 300.0, 10.0)], landing, 0.05);
    let used = |id: &str| east.iter().find(|d| d.site.id == id).unwrap().used;
    assert!(used("E") < used("W"), "{} {}", used("E"), used("W"));
}

#[test]
fn the_filter_says_why_a_site_fails() {
    let fx = Fixed::new();
    let from = fx.from;
    let near = [site("H-2", Kind::Heliport, from, 0.0, 3.0), site("GMAD", Kind::Airport(1), from, 0.0, 4.0)];
    let runway = Landing { wind_mps: 12.0, gust_mps: 15.0, runway_only: true };
    assert_eq!(whys(&fx.table(&near, runway, 0.05)), [("GMAD", ""), ("H-2", "Needs a runway")]);
    let calm_only = Landing { wind_mps: 3.0, gust_mps: 15.0, runway_only: false };
    assert_eq!(fx.table(&near[..1], calm_only, 0.05)[0].why, "Wind 4 m/s · limit 3");
    let gusty = Landing { wind_mps: 12.0, gust_mps: 5.0, runway_only: false };
    assert_eq!(fx.table(&near[..1], gusty, 0.05)[0].why, "Gust 6 m/s · limit 5");
    let t = fx.table(&near[..1], Landing { wind_mps: 12.0, gust_mps: 15.0, runway_only: false }, 0.6);
    assert!(t[0].why.starts_with("Reserve 4") && t[0].why.ends_with("· minimum 60%"), "{}", t[0].why);
    // High enough, it can't hover at the mass it arrives with.
    let s = fx.m.at_share(0.5, 0);
    let high = (0..80)
        .map(|k| k as f64 * 250.0)
        .find(|&h| perf::can_hover(&fx.m, &s, &air::at(h, None)).is_err())
        .expect("a height it can't hover at");
    let mut up = near[0].clone();
    up.elevation_m = Some(high + 500.0);
    let why = &fx.table(&[up], Landing { wind_mps: 12.0, gust_mps: 15.0, runway_only: false }, 0.05)[0].why;
    assert!(why.starts_with("Can't hover at ") && why.ends_with(" m density altitude"), "{why}");
}

#[test]
fn over_the_ceiling_it_says_so_not_inside() {
    let mut fx = Fixed::new();
    fx.alt = 3500.0;
    let t = fx.table(&[site("GMAD", Kind::Airport(1), fx.from, 0.0, 4.0)], Landing { wind_mps: 12.0, gust_mps: 15.0, runway_only: false }, 0.05);
    assert_eq!(t[0].why, "Above the ceiling, 3000 m");
}

#[test]
fn density_altitude_is_the_standard_height_of_the_density() {
    for h in [0.0, 1000.0, 3000.0] {
        assert!((density_altitude_m(&air::at(h, None)) - h).abs() < 15.0, "{h}");
    }
    // 20 °C over the standard at 2,000 m reads some 2,700 m.
    let hot = density_altitude_m(&air::at(2000.0, Some(2.0 + 20.0)));
    assert!((2500.0..2900.0).contains(&hot), "{hot}");
}
