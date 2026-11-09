//! Each vehicle's performance model (ROUTE_PLANNING_PLAN.md step 2.1): what one leg costs it in time and fuel or
//! energy, through the wind and the day's temperature, at the airspeed chosen. Everything above it in the planner
//! calls only [`leg`], [`hover`] and [`transition`].
//!
//! A model is the vehicle's file in `node/vehicles/`, every figure with its source. The built-in placeholder files
//! are compiled in, so a figure a file leaves out falls back to its placeholder and says so.

pub mod air;
mod battery;
pub mod burn;
pub mod figures;
pub mod fit;
mod jet;
mod limits;
mod rotor;
pub mod tables;

use std::collections::BTreeMap;
use std::path::Path;

pub use air::Air;
pub use battery::Battery;
pub use figures::{Figures, Source};
pub use jet::Jet;
pub use limits::{clamp, vehicle_limits, within_vehicle};
pub use rotor::{Helicopter, Multirotor};

use air::G;

/// The placeholder files, compiled in: the model every vehicle file falls back to.
pub const BUILTIN: [(&str, &str); 3] = [
    ("delta-vtol", include_str!("../../../vehicles/delta-vtol.toml")),
    ("helicopter", include_str!("../../../vehicles/helicopter.toml")),
    ("quadcopter", include_str!("../../../vehicles/quadcopter.toml")),
];

/// Why a leg can't be flown, named by the setting or part it runs into: `airspeed_max`, `max_climb_rate`,
/// `ceiling`, `wind_limit`, `thrust`, `power`, `fuel`, `energy`, `temperature`, `stall`, `blade_stall`, `hover`.
#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    pub what: &'static str,
    pub why: String,
}

pub(crate) fn refuse<T>(what: &'static str, why: impl Into<String>) -> Result<T, Refused> {
    Err(Refused { what, why: why.into() })
}

/// What carries the weight.
#[derive(Debug, Clone)]
pub enum Lift {
    Jet(Jet),
    Helicopter(Helicopter, Battery),
    Multirotor(Multirotor, Battery),
}

#[derive(Debug, Clone)]
pub struct Store {
    pub mass_kg: f64,
    pub drag_area_m2: f64,
    /// Where it may be released, for one with a release envelope: speed, bank, height above ground.
    pub release: Option<Release>,
}

#[derive(Debug, Clone)]
pub struct Release {
    pub speed_mps: (f64, f64),
    pub bank_max_deg: f64,
    pub agl_m: (f64, f64),
}

/// The vehicle's own limits, which an order may tighten and never loosen.
#[derive(Debug, Clone)]
pub struct Limits {
    pub climb_mps: f64,
    pub descent_mps: f64,
    pub bank_deg: f64,
    pub load_factor_max: f64,
    pub airspeed_min_mps: f64,
    pub airspeed_max_mps: f64,
    pub wind_mps: f64,
    pub gust_mps: f64,
    pub ceiling_m: f64,
    pub icing: String,
    pub turbulence: String,
    pub flight_time_min: f64,
}

/// How well it knows where it is, and how well it is seen.
#[derive(Debug, Clone)]
pub struct Nav {
    pub performance_factor: f64,
    pub gnss_h_m: f64,
    pub gnss_v_m: f64,
    pub baro_m: f64,
    pub tracking_m: f64,
    /// Radar cross-section front, side, rear, m².
    pub rcs_m2: [f64; 3],
    pub landing: String,
}

#[derive(Debug, Clone)]
pub struct Model {
    pub figures: Figures,
    pub empty_kg: f64,
    /// Carried throughout, not released: the helicopter's extra batteries.
    pub payload_kg: f64,
    pub max_takeoff_kg: f64,
    pub store: Option<Store>,
    pub lift: Lift,
    pub limits: Limits,
    pub nav: Nav,
    /// Never runs down (`fuel_limits` off, `settings::fuel_on`): what each leg uses is counted, but what it has
    /// left, and so its weight, stays as it started. For development only.
    pub endless: bool,
}

/// Where a vehicle stands: what it has left, and what it still carries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    /// Usable fuel left, kg (a jet).
    pub fuel_kg: f64,
    /// The pack's state of charge, 0–1 (a battery).
    pub soc: f64,
    /// The voltage across the pack's RC pair, V: what the last minutes' load left in it.
    pub v_rc: f64,
    /// Stores still carried.
    pub stores: u32,
}

/// What it uses: fuel in kg, or energy from the pack in Wh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Kg,
    Wh,
}

impl Unit {
    pub fn id(self) -> &'static str {
        match self {
            Unit::Kg => "kg",
            Unit::Wh => "Wh",
        }
    }
}

/// One leg: a distance along a course, from one height to another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leg {
    pub distance_m: f64,
    /// Degrees true.
    pub course_deg: f64,
    pub alt_from_m: f64,
    pub alt_to_m: f64,
}

/// The wind, towards which it blows (east and north components), m/s.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Wind {
    pub east_mps: f64,
    pub north_mps: f64,
}

impl Wind {
    pub fn speed(&self) -> f64 {
        self.east_mps.hypot(self.north_mps)
    }
}

/// What a leg, a hover or a transition cost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flown {
    pub time_s: f64,
    /// Fuel (kg) or energy from the pack (Wh).
    pub used: f64,
    pub unit: Unit,
    pub end: State,
    pub ground_mps: f64,
    /// Fuel flow (kg/h) or electrical power (W), averaged.
    pub rate: f64,
}

/// What one instant of flight takes: fuel flow or electrical power, and the forces behind it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// kg/h for a jet, W for a battery.
    pub rate: f64,
    pub thrust_n: f64,
    pub drag_n: f64,
}

impl Model {
    pub fn from_figures(f: Figures) -> Result<Model, String> {
        let n = |k: &str| f.num(k);
        let limits = Limits {
            climb_mps: n("limits.climb_mps")?,
            descent_mps: n("limits.descent_mps")?,
            bank_deg: n("limits.bank_deg")?,
            load_factor_max: n("limits.load_factor_max")?,
            airspeed_min_mps: n("limits.airspeed_min_mps")?,
            airspeed_max_mps: n("limits.airspeed_max_mps")?,
            wind_mps: n("limits.wind_mps")?,
            gust_mps: n("limits.gust_mps")?,
            ceiling_m: match f.kind.as_str() {
                "jet" => n("engine.ceiling_m")?,
                _ => n("limits.ceiling_m")?,
            },
            icing: f.text("limits.icing")?,
            turbulence: f.text("limits.turbulence")?,
            flight_time_min: n("limits.flight_time_min")?,
        };
        let nav = Nav {
            performance_factor: n("nav.performance_factor")?,
            gnss_h_m: n("nav.gnss_h_m")?,
            gnss_v_m: n("nav.gnss_v_m")?,
            baro_m: n("nav.baro_m")?,
            tracking_m: n("nav.tracking_m")?,
            rcs_m2: [n("nav.rcs_front_m2")?, n("nav.rcs_side_m2")?, n("nav.rcs_rear_m2")?],
            landing: f.text("nav.landing")?,
        };
        let store = match f.all.contains_key("stores.mass_kg") {
            true => Some(Store {
                mass_kg: n("stores.mass_kg")?,
                drag_area_m2: n("stores.drag_area_m2")?,
                release: match f.all.contains_key("stores.release_speed_min_mps") {
                    true => Some(Release {
                        speed_mps: (n("stores.release_speed_min_mps")?, n("stores.release_speed_max_mps")?),
                        bank_max_deg: n("stores.release_bank_max_deg")?,
                        agl_m: (n("stores.release_agl_min_m")?, n("stores.release_agl_max_m")?),
                    }),
                    false => None,
                },
            }),
            false => None,
        };
        let lift = match f.kind.as_str() {
            "jet" => Lift::Jet(Jet::from(&f)?),
            "helicopter" => Lift::Helicopter(Helicopter::from(&f)?, Battery::from(&f)?),
            "multirotor" => Lift::Multirotor(Multirotor::from(&f)?, Battery::from(&f)?),
            k => return Err(format!("{}: kind '{k}' is not jet, helicopter or multirotor", f.vehicle)),
        };
        Ok(Model {
            empty_kg: n("mass.empty_kg")?,
            payload_kg: if f.all.contains_key("mass.payload_kg") { n("mass.payload_kg")? } else { 0.0 },
            max_takeoff_kg: n("mass.max_takeoff_kg")?,
            store,
            lift,
            limits,
            nav,
            figures: f,
            endless: false,
        })
    }

    pub fn builtin(vehicle: &str) -> Option<Model> {
        let (_, text) = BUILTIN.iter().find(|(id, _)| *id == vehicle)?;
        Model::from_figures(figures::parse(text, Some(text)).ok()?).ok()
    }

    pub fn vehicle(&self) -> &str {
        &self.figures.vehicle
    }

    /// Whether a figure ("limits.gust_mps") comes from somewhere better than a placeholder: what may refuse an order.
    pub fn trusted(&self, key: &str) -> bool {
        self.figures.all.get(key).is_some_and(|(_, s)| *s != figures::Source::Placeholder)
    }

    /// The key of its ceiling figure: the engine's for a jet, else its limit.
    pub fn ceiling_key(&self) -> &'static str {
        match self.lift {
            Lift::Jet(_) => "engine.ceiling_m",
            _ => "limits.ceiling_m",
        }
    }

    /// Whether every figure comes from somewhere better than a placeholder: its fuel may refuse an order.
    pub fn all_trusted(&self) -> bool {
        self.figures.all.values().all(|(_, s)| *s != figures::Source::Placeholder)
    }

    pub fn unit(&self) -> Unit {
        match self.lift {
            Lift::Jet(_) => Unit::Kg,
            _ => Unit::Wh,
        }
    }

    pub fn battery(&self) -> Option<&Battery> {
        match &self.lift {
            Lift::Jet(_) => None,
            Lift::Helicopter(_, b) | Lift::Multirotor(_, b) => Some(b),
        }
    }

    /// Full, with `stores` carried.
    pub fn full(&self, stores: u32) -> State {
        self.at_share(1.0, stores)
    }

    /// With `share` (0–1) of its fuel or usable charge left, as an asset reports its percentage.
    pub fn at_share(&self, share: f64, stores: u32) -> State {
        let share = share.clamp(0.0, 1.0);
        match &self.lift {
            Lift::Jet(j) => State { fuel_kg: j.fuel_usable_kg * share, soc: 0.0, v_rc: 0.0, stores },
            Lift::Helicopter(_, b) | Lift::Multirotor(_, b) => State {
                fuel_kg: 0.0,
                soc: b.soc_min + share * (b.soc_max - b.soc_min),
                v_rc: 0.0,
                stores,
            },
        }
    }

    pub fn mass_kg(&self, s: &State) -> f64 {
        let fuel = match &self.lift {
            Lift::Jet(j) => j.fuel_unusable_kg + s.fuel_kg.max(0.0),
            _ => 0.0,
        };
        let stores = self.store.as_ref().map_or(0.0, |st| st.mass_kg * s.stores as f64);
        self.empty_kg + self.payload_kg + fuel + stores
    }

    /// Fuel (kg) or usable energy (Wh) left, at 25 °C.
    pub fn left(&self, s: &State) -> f64 {
        match &self.lift {
            Lift::Jet(_) => s.fuel_kg.max(0.0),
            Lift::Helicopter(_, b) | Lift::Multirotor(_, b) => b.energy_wh(s.soc, 25.0),
        }
    }

    fn store_drag_m2(&self, s: &State) -> f64 {
        self.store.as_ref().map_or(0.0, |st| st.drag_area_m2 * s.stores as f64)
    }

    /// What flying at `airspeed` and `vs` (climb positive) takes, at this mass in this air: the fuel flow or the
    /// electrical power. The leg, the hover and the tables all ask this.
    pub fn point(&self, s: &State, air: &Air, airspeed: f64, vs: f64) -> Result<Point, Refused> {
        let mass = self.mass_kg(s);
        let drag_area = self.store_drag_m2(s);
        let mut p = match &self.lift {
            Lift::Jet(j) => j.point(mass, drag_area, air, airspeed, vs)?,
            Lift::Helicopter(h, _) => h.point(mass, drag_area, air, airspeed, vs)?,
            Lift::Multirotor(m, _) => m.point(mass, drag_area, air, airspeed, vs, self.limits.bank_deg)?,
        };
        p.rate *= self.nav.performance_factor;
        Ok(p)
    }

    /// The speed it stalls at, level, at this mass in this air; 0 for a rotorcraft.
    pub fn stall_mps(&self, s: &State, air: &Air) -> f64 {
        match &self.lift {
            Lift::Jet(j) => (2.0 * self.mass_kg(s) * G / (air.density * j.wing_area_m2 * j.cl_max)).sqrt(),
            _ => 0.0,
        }
    }

    /// The radius of a level turn at `airspeed` and `bank`.
    pub fn turn_radius_m(airspeed: f64, bank_deg: f64) -> f64 {
        airspeed * airspeed / (G * bank_deg.to_radians().tan().max(1e-3))
    }

    /// Spend `rate` (kg/h or W) for `dt` seconds in this air: the state after it, and what was used.
    fn spend(&self, s: &mut State, rate: f64, dt: f64, air: &Air) -> Result<f64, Refused> {
        if self.endless {
            let mut t = *s;
            return self.spend_from(&mut t, rate, dt, air);
        }
        self.spend_from(s, rate, dt, air)
    }

    fn spend_from(&self, s: &mut State, rate: f64, dt: f64, air: &Air) -> Result<f64, Refused> {
        match &self.lift {
            Lift::Jet(_) => {
                let used = rate * dt / 3600.0;
                s.fuel_kg -= used;
                if s.fuel_kg < 0.0 {
                    return refuse("fuel", "Out of fuel");
                }
                Ok(used)
            }
            Lift::Helicopter(_, b) | Lift::Multirotor(_, b) => b.draw(s, rate, dt, air.temp_c()),
        }
    }

    fn check_air(&self, air: &Air) -> Result<(), Refused> {
        if air.alt_m > self.limits.ceiling_m + 0.5 {
            return refuse("ceiling", format!("Above its ceiling of {:.0} m", self.limits.ceiling_m));
        }
        if let Lift::Jet(j) = &self.lift {
            let t = air.temp_c();
            if t < j.temp_min_c || t > j.temp_max_c {
                return refuse(
                    "temperature",
                    format!("{t:.0} °C is outside the engine's {:.0} to {:.0} °C", j.temp_min_c, j.temp_max_c),
                );
            }
        }
        Ok(())
    }
}

/// Along-track and cross-track wind for a course.
fn components(wind: &Wind, course_deg: f64) -> (f64, f64) {
    let (s, c) = course_deg.to_radians().sin_cos();
    (wind.east_mps * s + wind.north_mps * c, wind.east_mps * c - wind.north_mps * s)
}

/// The ground speed along a course at `airspeed` through `wind`, if it makes way at all.
pub fn ground_speed(wind: &Wind, course_deg: f64, airspeed: f64) -> Option<f64> {
    let (along, cross) = components(wind, course_deg);
    if cross.abs() >= airspeed {
        return None;
    }
    let gs = (airspeed * airspeed - cross * cross).sqrt() + along;
    (gs > 0.5).then_some(gs)
}

const STEP_S: f64 = 10.0;

/// One leg flown at `airspeed` (true, m/s) through `wind`, at the day's `temp_c` at the leg's middle height where
/// the forecast gives it (the standard's otherwise; the same departure from standard is held along the leg): its
/// time, fuel or energy, and the state at its end. Refused, with the limit it runs into, if it can't be flown.
pub fn leg(m: &Model, start: &State, leg: &Leg, wind: &Wind, temp_c: Option<f64>, airspeed: f64) -> Result<Flown, Refused> {
    let l = &m.limits;
    if wind.speed() > l.wind_mps + 1e-9 {
        return refuse("wind_limit", format!("Wind {:.0} m/s is past its {:.0} m/s", wind.speed(), l.wind_mps));
    }
    let rotor = !matches!(m.lift, Lift::Jet(_));
    let dh = leg.alt_to_m - leg.alt_from_m;
    let (time, gs, v) = if leg.distance_m < 1.0 {
        // Straight up or down: a rotorcraft's alone.
        if !rotor {
            return refuse("airspeed_min", "A jet can't climb or descend on the spot");
        }
        let rate = if dh >= 0.0 { l.climb_mps } else { l.descent_mps };
        (dh.abs() / rate.max(0.1), 0.0, 0.0)
    } else {
        if airspeed < l.airspeed_min_mps - 1e-9 {
            return refuse("airspeed_min", format!("{airspeed:.0} m/s is below its {:.0} m/s", l.airspeed_min_mps));
        }
        if airspeed > l.airspeed_max_mps + 1e-9 {
            return refuse("airspeed_max", format!("{airspeed:.0} m/s is past its {:.0} m/s", l.airspeed_max_mps));
        }
        let gs = ground_speed(wind, leg.course_deg, airspeed)
            .ok_or_else(|| Refused { what: "wind_limit", why: format!("Makes no way at {airspeed:.0} m/s into this wind") })?;
        (leg.distance_m / gs, gs, airspeed)
    };
    let vs = if time > 0.0 { dh / time } else { 0.0 };
    if vs > l.climb_mps + 1e-6 {
        return refuse("max_climb_rate", format!("Climbs {vs:.1} m/s, past its {:.0} m/s", l.climb_mps));
    }
    if -vs > l.descent_mps + 1e-6 {
        return refuse("max_descent_rate", format!("Descends {:.1} m/s, past its {:.0} m/s", -vs, l.descent_mps));
    }
    // The day's departure from standard, held along the leg.
    let mid = (leg.alt_from_m + leg.alt_to_m) / 2.0;
    let dev = temp_c.map_or(0.0, |t| t + 273.15 - air::isa_temp_k(mid));
    let n = ((time / STEP_S).ceil() as usize).clamp(1, 20_000);
    let dt = time / n as f64;
    let mut s = *start;
    let mut used = 0.0;
    for i in 0..n {
        let h = leg.alt_from_m + dh * (i as f64 + 0.5) / n as f64;
        let a = air::isa_dev(h, dev);
        m.check_air(&a)?;
        let p = m.point(&s, &a, v, vs)?;
        used += m.spend(&mut s, p.rate, dt, &a)?;
    }
    Ok(Flown {
        time_s: time,
        used,
        unit: m.unit(),
        end: s,
        ground_mps: gs,
        rate: rate_of(m, used, time),
    })
}

fn rate_of(m: &Model, used: f64, time: f64) -> f64 {
    match (m.unit(), time > 0.0) {
        (_, false) => 0.0,
        (Unit::Kg, true) => used / time * 3600.0,
        (Unit::Wh, true) => used / time * 3600.0,
    }
}

/// Whether it can hover at this mass in this air, and if not why: the jet's thrust margin, a rotor's blade loading
/// or its power margin.
pub fn can_hover(m: &Model, s: &State, air: &Air) -> Result<(), Refused> {
    let mass = m.mass_kg(s);
    match &m.lift {
        Lift::Jet(j) => j.can_hover(mass, air),
        Lift::Helicopter(h, _) => {
            let p = m.point(s, air, 0.0, 0.0)?;
            rotor::power_margin(p.rate, h.power_continuous_w, h.hover_power_margin, air)
        }
        Lift::Multirotor(r, _) => {
            let p = m.point(s, air, 0.0, 0.0)?;
            rotor::power_margin(p.rate, r.power_max_w, r.hover_power_margin, air)
        }
    }
}

/// Hovering for `seconds` at a height, at the day's temperature there.
pub fn hover(m: &Model, start: &State, seconds: f64, alt_m: f64, temp_c: Option<f64>) -> Result<Flown, Refused> {
    let a = air::at(alt_m, temp_c);
    m.check_air(&a)?;
    can_hover(m, start, &a)?;
    let n = ((seconds / STEP_S).ceil() as usize).clamp(1, 20_000);
    let dt = seconds / n as f64;
    let mut s = *start;
    let mut used = 0.0;
    for _ in 0..n {
        let p = match &m.lift {
            Lift::Jet(j) => {
                let mut p = j.hover_point(m.mass_kg(&s), &a)?;
                p.rate *= m.nav.performance_factor;
                p
            }
            _ => m.point(&s, &a, 0.0, 0.0)?,
        };
        used += m.spend(&mut s, p.rate, dt, &a)?;
    }
    Ok(Flown { time_s: seconds, used, unit: m.unit(), end: s, ground_mps: 0.0, rate: rate_of(m, used, seconds) })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// Hover to wing-borne flight, after take-off.
    Forward,
    /// Wing-borne to hover, before landing.
    Back,
}

/// A jet's transition between hover and the wing, a fixed cost each way; nothing for a rotorcraft.
pub fn transition(m: &Model, start: &State, which: Transition) -> Result<Flown, Refused> {
    let Lift::Jet(j) = &m.lift else {
        return Ok(Flown { time_s: 0.0, used: 0.0, unit: m.unit(), end: *start, ground_mps: 0.0, rate: 0.0 });
    };
    let (t, d, kg) = match which {
        Transition::Forward => (j.forward_s, j.forward_m, j.forward_kg),
        Transition::Back => (j.back_s, j.back_m, j.back_kg),
    };
    let kg = kg * m.nav.performance_factor;
    let mut s = *start;
    s.fuel_kg -= kg;
    if s.fuel_kg < 0.0 {
        return refuse("fuel", "Out of fuel in the transition");
    }
    Ok(Flown { time_s: t, used: kg, unit: Unit::Kg, end: s, ground_mps: d / t, rate: kg / t * 3600.0 })
}

/// Releasing one store: its mass and drag go at once.
pub fn release(s: &State) -> State {
    State { stores: s.stores.saturating_sub(1), ..*s }
}

/// Metres flown over the ground per kg of fuel or Wh of energy, level, at `airspeed` into `headwind`.
pub fn specific_range(m: &Model, s: &State, air: &Air, airspeed: f64, headwind: f64) -> Option<f64> {
    let gs = airspeed - headwind;
    if gs <= 0.0 {
        return None;
    }
    let p = m.point(s, air, airspeed, 0.0).ok()?;
    let per_s = match m.unit() {
        Unit::Kg => p.rate / 3600.0,
        Unit::Wh => m.battery()?.chemical_w(s, p.rate, air.temp_c())? / 3600.0,
    };
    (per_s > 0.0).then_some(gs / per_s)
}

/// The airspeed that goes furthest on its fuel or energy, level, into `headwind`, and how far a unit takes it.
pub fn best_range(m: &Model, s: &State, air: &Air, headwind: f64) -> Option<(f64, f64)> {
    tables::best_speed(m, s, air, headwind, 0.0).map(|(v, c)| (v, if c > 0.0 { 1.0 / c } else { 0.0 }))
}

/// The inspector's Performance section, worked out for where the asset is now.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub vehicle: String,
    pub name: String,
    /// `Placeholder`, `Manufacturer`, `Measured` or `Fitted · 14 flights`.
    pub source: String,
    pub figures: usize,
    pub placeholders: usize,
    /// Left out of its file: the placeholder stands in.
    pub missing: Vec<String>,
    pub mass_kg: f64,
    pub max_takeoff_kg: f64,
    /// Fuel (kg) or usable energy (Wh) left.
    pub left: f64,
    pub unit: Unit,
    /// Hover burn per minute, here, in `unit`; 0 when it can't hover here.
    pub hover_per_min: f64,
    /// Why it can't hover here, when it can't.
    pub hover_refused: Option<String>,
    pub cruise_mps: f64,
    pub turn_radius_m: f64,
    pub max_bank_deg: f64,
    /// The best-range airspeed in still air here, and how far a unit of fuel or energy takes it, m.
    pub best_range_mps: f64,
    pub range_per_unit_m: f64,
    /// Where it is, and its ceiling: above it the figures are worked out at the ceiling.
    pub alt_m: f64,
    pub ceiling_m: f64,
    /// Altitude, metres a unit of fuel or energy takes it and the airspeed it does so at, sea level to the ceiling:
    /// at its mass now, in still air in the standard atmosphere. And the altitude it goes furthest at.
    pub range_by_altitude: Vec<(f64, f64, f64)>,
    pub best_alt_m: f64,
}

/// The Performance section for an asset with `share` of its fuel or charge left and `stores` carried, at `alt_m`
/// in the standard atmosphere (the weather along the route is the planner's), cruising at `cruise_mps`.
pub fn summary(m: &Model, share: f64, stores: u32, alt_m: f64, cruise_mps: f64) -> Summary {
    let s = m.at_share(share, stores);
    let alt = alt_m.clamp(0.0, m.limits.ceiling_m);
    let a = air::at(alt, None);
    let hovered = hover(m, &s, 60.0, alt, None);
    let best = best_range(m, &s, &a, 0.0);
    let counts = m.figures.counts();
    let bank = m.limits.bank_deg;
    let by_alt = tables::range_by_altitude(m, &s);
    let best_alt_m = by_alt.iter().fold((0.0, 0.0), |b, r| if r.1 > b.1 { (r.0, r.1) } else { b }).0;
    Summary {
        vehicle: m.vehicle().to_string(),
        name: m.figures.name.clone(),
        source: m.figures.source_line(),
        figures: m.figures.all.len(),
        placeholders: counts.get(&Source::Placeholder).copied().unwrap_or(0),
        missing: m.figures.missing.clone(),
        mass_kg: m.mass_kg(&s),
        max_takeoff_kg: m.max_takeoff_kg,
        left: m.left(&s),
        unit: m.unit(),
        hover_per_min: hovered.as_ref().map_or(0.0, |f| f.used),
        hover_refused: hovered.err().map(|r| r.why),
        cruise_mps,
        turn_radius_m: if cruise_mps > 0.0 { Model::turn_radius_m(cruise_mps, bank) } else { 0.0 },
        max_bank_deg: bank,
        best_range_mps: best.map_or(0.0, |b| b.0),
        range_per_unit_m: best.map_or(0.0, |b| b.1),
        alt_m,
        ceiling_m: m.limits.ceiling_m,
        range_by_altitude: by_alt,
        best_alt_m,
    }
}

/// Every vehicle's model this node flies with: the built-in placeholders, each under its file in the vehicles
/// folder when there is one, and any other vehicle a file there describes in full.
#[derive(Debug, Clone, Default)]
pub struct Library {
    pub models: BTreeMap<String, Model>,
    /// What was wrong with a file: a typo, a figure that isn't a number. The model falls back where it can.
    pub warnings: Vec<String>,
}

impl Library {
    pub fn builtin() -> Library {
        let models = BUILTIN
            .iter()
            .filter_map(|(id, _)| Some((id.to_string(), Model::builtin(id)?)))
            .collect();
        Library { models, warnings: Vec::new() }
    }

    /// The built-in models with the vehicles folder's files over them.
    pub fn load(dir: &Path) -> Library {
        let mut lib = Library::builtin();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return lib;
        };
        let mut paths: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .collect();
        paths.sort();
        for p in paths {
            let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let text = match std::fs::read_to_string(&p) {
                Ok(t) => t,
                Err(e) => {
                    lib.warnings.push(format!("{}: {e}", p.display()));
                    continue;
                }
            };
            let builtin = BUILTIN.iter().find(|(id, _)| *id == name).map(|(_, t)| *t);
            match figures::parse(&text, builtin).and_then(Model::from_figures) {
                Ok(m) => {
                    for u in &m.figures.unknown {
                        lib.warnings.push(format!("{}: unknown figure {u}, ignored", p.display()));
                    }
                    lib.models.insert(name, m);
                }
                Err(e) => lib.warnings.push(format!("{}: {e}; the built-in model stands", p.display())),
            }
        }
        lib
    }

    pub fn get(&self, vehicle: &str) -> Option<&Model> {
        self.models.get(vehicle)
    }
}

#[cfg(test)]
mod tests;
