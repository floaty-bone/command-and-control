//! The model's checks (ROUTE_PLANNING_PLAN.md step 2.1, "How it is checked").

use super::*;
use crate::settings::{Changes, Value};

fn delta() -> Model {
    Model::builtin("delta-vtol").expect("delta-vtol")
}
fn heli() -> Model {
    Model::builtin("helicopter").expect("helicopter")
}
fn quad() -> Model {
    Model::builtin("quadcopter").expect("quadcopter")
}

const KT: f64 = 0.514_444;

fn level(distance_m: f64, alt: f64) -> Leg {
    Leg { distance_m, course_deg: 90.0, alt_from_m: alt, alt_to_m: alt }
}

/// Minutes from `start` until the fuel or charge runs out, level at `airspeed` in still air.
fn endurance_min(m: &Model, start: State, alt: f64, temp: Option<f64>, airspeed: f64) -> f64 {
    let mut s = start;
    let mut t = 0.0;
    loop {
        match leg(m, &s, &level(airspeed * 60.0, alt), &Wind::default(), temp, airspeed) {
            Ok(f) => {
                s = f.end;
                t += f.time_s;
            }
            Err(_) => return t / 60.0,
        }
        if t > 24.0 * 3600.0 {
            return t / 60.0;
        }
    }
}

#[test]
fn every_builtin_model_loads_whole() {
    for (id, text) in BUILTIN {
        let f = figures::parse(text, Some(text)).unwrap();
        assert!(f.missing.is_empty() && f.unknown.is_empty(), "{id}: {:?} {:?}", f.missing, f.unknown);
        let m = Model::from_figures(f).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_eq!(m.vehicle(), id);
        assert_eq!(m.figures.source_line(), "Placeholder");
        assert!(m.mass_kg(&m.full(1)) <= m.max_takeoff_kg + 1e-9, "{id} is over its maximum mass full");
    }
}

#[test]
fn the_polar_gives_the_textbook_best_glide_speed() {
    let m = delta();
    let Lift::Jet(j) = &m.lift else { panic!() };
    let s = m.full(0);
    let a = air::at(0.0, None);
    let w = m.mass_kg(&s) * air::G;
    // L/D max where CL = sqrt(CD0 / K): V = sqrt(2W / (rho S CL)).
    let cl = (j.cd0 / j.k).sqrt();
    let v_star = (2.0 * w / (a.density * j.wing_area_m2 * cl)).sqrt();
    let mut best = (0.0, f64::INFINITY);
    let mut v = 25.0;
    while v < 100.0 {
        let d = j.drag_n(w, 0.0, &a, v).unwrap();
        if d < best.1 {
            best = (v, d);
        }
        v += 0.05;
    }
    assert!((best.0 - v_star).abs() < 0.2, "{} vs {v_star}", best.0);
    let ld = w / best.1;
    assert!((ld - 1.0 / (2.0 * (j.cd0 * j.k).sqrt())).abs() < 0.01, "L/D {ld}");
    assert!((8.0..10.0).contains(&ld), "L/D max about 9: {ld}");
}

#[test]
fn the_delta_wing_flies_the_simulators_110_kt_for_120_min() {
    let m = delta();
    let v = 110.0 * KT;
    let t = endurance_min(&m, m.full(1), 0.0, None, v);
    assert!((t - 120.0).abs() <= 6.0, "{t:.1} min at 110 kt");
    // And best range in still air at sea level, as the file records it.
    let (best, _) = best_range(&m, &m.full(1), &air::at(0.0, None), 0.0).unwrap();
    assert!((best - m.figures.num("limits.airspeed_best_range_mps").unwrap()).abs() <= 1.5, "best range {best}");
}

#[test]
fn the_jet_goes_further_high_and_the_rotorcraft_barely_so() {
    let gain = |m: &Model, stores: u32, high: f64| {
        let s = m.full(stores);
        let lo = best_range(m, &s, &air::at(0.0, None), 0.0).unwrap().1;
        let hi = best_range(m, &s, &air::at(high, None), 0.0).unwrap().1;
        hi / lo
    };
    let jet = gain(&delta(), 1, 5000.0);
    assert!(jet > 1.4, "the jet's specific range at 5,000 m over sea level: {jet:.2}");
    // A multirotor's best specific range hardly moves with height (momentum and parasite power scale together);
    // the helicopter gains a little as its blades' profile drag thins, far less than the jet.
    let q = gain(&quad(), 0, 2000.0);
    assert!((q - 1.0).abs() < 0.05, "quadcopter {q:.3}");
    let h = gain(&heli(), 0, 2500.0);
    assert!(h < 1.0 + (jet - 1.0) / 3.0, "helicopter {h:.3}");
    // What does fall with height for both is the hover: it costs more the thinner the air.
    for m in [heli(), quad()] {
        let s = m.full(0);
        let lo = m.point(&s, &air::at(0.0, None), 0.0, 0.0).unwrap().rate;
        let hi = m.point(&s, &air::at(2000.0, None), 0.0, 0.0).unwrap().rate;
        assert!(hi > lo * 1.02, "{}: hover {lo:.0} W at sea level, {hi:.0} W at 2,000 m", m.vehicle());
    }
}

#[test]
fn fuel_over_a_leg_matches_the_breguet_integral() {
    // With a flat TSFC (flow proportional to thrust) and no store, level at constant airspeed, the fuel burnt is
    // the closed form of dW/dt = -c (a + b W^2): t = [atan(W0 sqrt(b/a)) - atan(W1 sqrt(b/a))] / (c sqrt(ab)).
    let mut m = delta();
    let Lift::Jet(j) = &mut m.lift else { panic!() };
    j.map = vec![(0.001, 0.001), (1.0, 1.0)];
    j.flow_mach = 0.0;
    j.flow_scale = 1.0;
    let j = j.clone();
    let a = air::at(0.0, None);
    let v = 60.0;
    let q = 0.5 * a.density * v * v;
    let s = j.wing_area_m2;
    let c = j.flow_max_kg_h / 3600.0 / j.thrust_available_n(&a, v / a.sound_mps) / air::G; // per second, per N of weight
    let (aa, bb) = (q * s * j.cd0, j.k / (q * s));
    let start = m.full(0);
    let f = leg(&m, &start, &level(v * 3600.0, 0.0), &Wind::default(), None, v).unwrap();
    let w0 = m.mass_kg(&start) * air::G;
    let w1 = m.mass_kg(&f.end) * air::G;
    let r = (bb / aa).sqrt();
    let t = ((w0 * r).atan() - (w1 * r).atan()) / (c * air::G * (aa * bb).sqrt()) / air::G;
    assert!((t - 3600.0).abs() / 3600.0 < 0.01, "closed form gives {t:.0} s for the burn the leg took 3,600 s over");
}

#[test]
fn hover_at_maximum_mass_runs_out_of_thrust_up_high() {
    let m = delta();
    let heavy = State { fuel_kg: 40.0, soc: 0.0, v_rc: 0.0, stores: 1 };
    // The heaviest it may take off, about 1,000 m of density altitude.
    let ceiling = (0..80).map(|i| i as f64 * 100.0).find(|h| can_hover(&m, &heavy, &air::at(*h, None)).is_err()).unwrap();
    assert!((700.0..=1600.0).contains(&ceiling), "hover ceiling at maximum mass {ceiling}");
    assert!(hover(&m, &heavy, 60.0, ceiling + 200.0, None).unwrap_err().what == "hover");
    // At landing mass, the store gone and a reserve left, it hovers far higher.
    let light = State { fuel_kg: 4.0, soc: 0.0, v_rc: 0.0, stores: 0 };
    assert!(can_hover(&m, &light, &air::at(5000.0, None)).is_ok());
    // A hot day takes the same mass's hover ceiling down.
    let hot = (0..80).map(|i| i as f64 * 100.0).find(|h| can_hover(&m, &heavy, &air::isa_dev(*h, 20.0)).is_err()).unwrap();
    assert!(hot < ceiling, "{hot} on a hot day, {ceiling} on a standard one");
    // A minute's hover costs about 20 km of cruise fuel (survey).
    let h = hover(&m, &heavy, 60.0, 0.0, None).unwrap();
    let cruise = leg(&m, &heavy, &level(10_000.0, 0.0), &Wind::default(), None, 110.0 * KT).unwrap();
    let km = h.used / cruise.used * 10.0;
    assert!((12.0..30.0).contains(&km), "a minute's hover costs {km:.1} km of cruise");
}

#[test]
fn releasing_the_store_lowers_the_burn_by_its_drag_and_mass() {
    let m = delta();
    let Lift::Jet(j) = &m.lift else { panic!() };
    let a = air::at(1000.0, None);
    let v = 60.0;
    let on = m.full(1);
    let off = release(&on);
    let p_on = m.point(&on, &a, v, 0.0).unwrap();
    let p_off = m.point(&off, &a, v, 0.0).unwrap();
    // The drag it sheds: the store's drag area, and the lift-induced drag of its mass.
    let q = 0.5 * a.density * v * v;
    let st = m.store.as_ref().unwrap();
    let w_on = m.mass_kg(&on) * air::G;
    let w_off = m.mass_kg(&off) * air::G;
    let predicted = q * st.drag_area_m2 + j.k / (q * j.wing_area_m2) * (w_on * w_on - w_off * w_off);
    assert!((p_on.drag_n - p_off.drag_n - predicted).abs() < 0.01, "{} vs {predicted}", p_on.drag_n - p_off.drag_n);
    assert!(p_off.rate < p_on.rate);
    let f_on = leg(&m, &on, &level(20_000.0, 1000.0), &Wind::default(), None, v).unwrap();
    let f_off = leg(&m, &off, &level(20_000.0, 1000.0), &Wind::default(), None, v).unwrap();
    let expect = j.flow_kg_h(p_off.thrust_n, &a, v / a.sound_mps) / j.flow_kg_h(p_on.thrust_n, &a, v / a.sound_mps);
    assert!((f_off.used / f_on.used - expect).abs() < 0.01, "{} vs {expect}", f_off.used / f_on.used);
}

#[test]
fn a_cold_battery_leg_ends_with_less_left() {
    for m in [heli(), quad()] {
        let s = m.full(0);
        let l = level(15_000.0, 500.0);
        let warm = leg(&m, &s, &l, &Wind::default(), Some(25.0), 15.0).unwrap();
        let cold = leg(&m, &s, &l, &Wind::default(), Some(-15.0), 15.0).unwrap();
        assert!(cold.end.soc < warm.end.soc - 0.005, "{}: {} cold, {} warm", m.vehicle(), cold.end.soc, warm.end.soc);
        // Too cold for the pack at all.
        assert_eq!(leg(&m, &s, &l, &Wind::default(), Some(-30.0), 15.0).unwrap_err().what, "temperature");
    }
}

#[test]
fn the_wind_and_the_limits() {
    let m = delta();
    let s = m.full(1);
    let l = level(30_000.0, 1000.0);
    let still = leg(&m, &s, &l, &Wind::default(), None, 60.0).unwrap();
    // Course 090: a westerly wind blowing towards the east is a tailwind.
    let tail = leg(&m, &s, &l, &Wind { east_mps: 15.0, north_mps: 0.0 }, None, 60.0).unwrap();
    let head = leg(&m, &s, &l, &Wind { east_mps: -15.0, north_mps: 0.0 }, None, 60.0).unwrap();
    assert!(tail.used < still.used && still.used < head.used);
    assert!((tail.ground_mps - 75.0).abs() < 1e-9 && (head.ground_mps - 45.0).abs() < 1e-9);
    assert_eq!(leg(&m, &s, &l, &Wind { east_mps: 30.0, north_mps: 0.0 }, None, 60.0).unwrap_err().what, "wind_limit");
    assert_eq!(leg(&m, &s, &l, &Wind::default(), None, 115.0).unwrap_err().what, "airspeed_max");
    assert_eq!(leg(&m, &s, &l, &Wind::default(), None, 25.0).unwrap_err().what, "airspeed_min");
    let steep = Leg { distance_m: 2000.0, course_deg: 0.0, alt_from_m: 0.0, alt_to_m: 1000.0 };
    assert_eq!(leg(&m, &s, &steep, &Wind::default(), None, 60.0).unwrap_err().what, "max_climb_rate");
    let high = level(10_000.0, 7000.0);
    assert_eq!(leg(&m, &s, &high, &Wind::default(), None, 60.0).unwrap_err().what, "ceiling");
    // A climb costs more than the level leg it replaces.
    let climb = Leg { distance_m: 30_000.0, course_deg: 90.0, alt_from_m: 1000.0, alt_to_m: 3000.0 };
    assert!(leg(&m, &s, &climb, &Wind::default(), None, 60.0).unwrap().used > still.used);
    // The rotorcraft climb on the spot.
    let h = heli();
    let up = Leg { distance_m: 0.0, course_deg: 0.0, alt_from_m: 100.0, alt_to_m: 400.0 };
    let f = leg(&h, &h.full(0), &up, &Wind::default(), None, 0.0).unwrap();
    assert!((f.time_s - 50.0).abs() < 1e-9 && f.used > 0.0);
    // The quadcopter tilts too far before its airspeed limit in a strong headwind's need for speed.
    let q = quad();
    assert!(q.point(&q.full(0), &air::at(0.0, None), 19.0, 0.0).is_ok());
}

#[test]
fn transitions_cost_what_the_file_says() {
    let m = delta();
    let s = m.full(1);
    let f = transition(&m, &s, Transition::Forward).unwrap();
    assert_eq!((f.time_s, f.used), (15.0, 0.5));
    assert!((f.end.fuel_kg - 39.5).abs() < 1e-9);
    let h = heli();
    assert_eq!(transition(&h, &h.full(0), Transition::Back).unwrap().used, 0.0);
}

#[test]
fn the_limits_an_order_may_not_loosen() {
    let m = delta();
    let mut c = Changes::default();
    c.settings.insert("max_bank".into(), 50.0);
    assert!(within_vehicle(&m, &c).is_ok());
    c.settings.insert("max_bank".into(), 70.0);
    assert_eq!(within_vehicle(&m, &c).unwrap_err(), "max_bank: 70 ° is past the delta wing's 60 °");
    let mut c = Changes::default();
    c.choices.insert("icing_tolerance".into(), "light".into());
    assert_eq!(within_vehicle(&m, &c).unwrap_err(), "icing_tolerance: light is past the delta wing's none");
    // Set to the vehicle's own, it is never looser.
    let mut c = Changes::default();
    c.choices.insert("ceiling".into(), "vehicle".into());
    assert!(within_vehicle(&m, &c).is_ok());
    // A built-in preset past the helicopter's 30° bank is held to it; none becomes the vehicle's value.
    let h = heli();
    let mut e = crate::settings::resolve(crate::settings::preset_index("fastest").unwrap(), &[]);
    clamp(&h, &mut e);
    assert_eq!(e["max_bank"], Value::Num(30.0));
    assert_eq!(e["ceiling"], Value::Num(3000.0));
    assert_eq!(e["wind_limit"], Value::Num(18.0));
}

#[test]
fn a_file_over_the_builtin() {
    let dir = std::env::temp_dir().join(format!("c2-route-vehicles-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("delta-vtol.toml"),
        "[mass]\nempty_kg = 47.0\nempty_kgs = 1\n[sources]\n\"mass.empty_kg\" = \"measured\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("helicopter.toml"), "[rotor]\nradius_m = \"big\"\n").unwrap();
    let lib = Library::load(&dir);
    let d = lib.get("delta-vtol").unwrap();
    assert_eq!(d.empty_kg, 47.0);
    assert!(d.figures.missing.len() > 50);
    assert_eq!(d.figures.source_line(), "Measured");
    assert!(lib.warnings.iter().any(|w| w.contains("mass.empty_kgs")), "{:?}", lib.warnings);
    // A bad figure keeps the built-in model, and says why.
    assert!(lib.warnings.iter().any(|w| w.contains("rotor.radius_m")), "{:?}", lib.warnings);
    assert_eq!(lib.get("helicopter").unwrap().figures.missing.len(), 0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_inspector_summary() {
    let m = delta();
    let s = summary(&m, 0.5, 1, 500.0, 110.0 * KT);
    assert_eq!(s.source, "Placeholder");
    assert_eq!(s.unit, Unit::Kg);
    assert!((s.left - 20.0).abs() < 1e-9);
    assert!((s.mass_kg - 85.5).abs() < 1e-9);
    assert!(s.hover_per_min > 1.0 && s.hover_refused.is_none(), "{s:?}");
    // V^2 / (g tan 60°) at 56.6 m/s.
    assert!((s.turn_radius_m - 188.5).abs() < 1.0, "{}", s.turn_radius_m);
    let full = summary(&m, 1.0, 1, 2000.0, 56.0);
    assert!(full.hover_refused.is_some(), "a full delta can't hover at 2,000 m");
    let h = summary(&heli(), 1.0, 0, 0.0, 36.0);
    assert_eq!(h.unit, Unit::Wh);
    assert!((2700.0..3300.0).contains(&h.left), "{}", h.left);
}

/// What the models give, printed for the plan: `cargo test -p c2-route figures_for_the_plan -- --nocapture`.
#[test]
fn figures_for_the_plan() {
    let d = delta();
    let s = d.full(1);
    let a0 = air::at(0.0, None);
    println!("delta: stall {:.1} m/s at {:.0} kg", d.stall_mps(&s, &a0), d.mass_kg(&s));
    println!("delta: 110 kt endurance {:.1} min", endurance_min(&d, s, 0.0, None, 110.0 * KT));
    for h in [0.0, 1000.0, 2000.0, 3000.0, 4000.0, 5000.0, 6000.0] {
        let (v, sr) = best_range(&d, &s, &air::at(h, None), 0.0).unwrap();
        let p = d.point(&s, &air::at(h, None), v, 0.0).unwrap();
        println!("delta: {h:>5.0} m best range {v:.1} m/s, {:.2} km/kg, {:.1} kg/h", sr / 1000.0, p.rate);
    }
    let hv = hover(&d, &s, 60.0, 0.0, None).unwrap();
    println!("delta: hover {:.2} kg/min at {:.0} kg", hv.used, d.mass_kg(&s));
    for m in [heli(), quad()] {
        let s = m.full(0);
        let hover_w = m.point(&s, &a0, 0.0, 0.0).unwrap().rate;
        let mut least = (0.0, f64::INFINITY);
        for v in 1..40 {
            if let Ok(p) = m.point(&s, &a0, v as f64, 0.0)
                && p.rate < least.1
            {
                least = (v as f64, p.rate);
            }
        }
        let (bv, sr) = best_range(&m, &s, &a0, 0.0).unwrap();
        println!(
            "{}: hover {hover_w:.0} W, least {:.0} W at {:.0} m/s, best range {bv:.1} m/s {:.2} km/Wh, {:.0} Wh usable",
            m.vehicle(),
            least.1,
            least.0,
            sr / 1000.0,
            m.left(&s)
        );
    }
}
