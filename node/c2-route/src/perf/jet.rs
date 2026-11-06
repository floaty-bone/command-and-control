//! The turbojet delta wing: a point mass with a drag polar, thrust and fuel flow from a part-throttle map in
//! corrected parameters (thrust/δ, flow/(δ√θ)), the BADA structure, and a VTOL hover on its engine.

use super::air::{Air, G};
use super::figures::Figures;
use super::{Point, Refused, refuse};

#[derive(Debug, Clone)]
pub struct Jet {
    pub fuel_usable_kg: f64,
    pub fuel_unusable_kg: f64,
    pub fuel_density_kg_l: f64,
    pub thrust_max_n: f64,
    pub flow_max_kg_h: f64,
    pub idle_thrust_n: f64,
    pub idle_flow_kg_h: f64,
    pub spool_s: f64,
    pub installation_loss: f64,
    /// Thrust and flow shares of maximum, idle first.
    pub map: Vec<(f64, f64)>,
    pub thrust_lapse_mach: f64,
    pub thrust_theta_exp: f64,
    pub flow_mach: f64,
    pub flow_scale: f64,
    pub temp_min_c: f64,
    pub temp_max_c: f64,
    pub relight_alt_max_m: f64,
    pub relight_speed_mps: (f64, f64),
    pub generator_w: f64,
    pub wing_area_m2: f64,
    pub span_m: f64,
    pub cd0: f64,
    pub k: f64,
    pub cl_max: f64,
    pub mach_drag_rise: f64,
    pub drag_rise_k: f64,
    pub hover_margin: f64,
    pub control_reserve: f64,
    pub forward_s: f64,
    pub forward_m: f64,
    pub forward_kg: f64,
    pub forward_climb_m: f64,
    pub back_s: f64,
    pub back_m: f64,
    pub back_kg: f64,
    pub back_entry_mps: f64,
    pub transition_wind_mps: f64,
    pub transition_min_agl_m: f64,
    pub landing_crosswind_mps: f64,
}

impl Jet {
    pub fn from(f: &Figures) -> Result<Jet, String> {
        let n = |k: &str| f.num(k);
        let thrust = f.list("engine.thrust_share")?;
        let flow = f.list("engine.flow_share")?;
        if thrust.len() != flow.len() || thrust.len() < 2 {
            return Err(format!("{}: engine.thrust_share and engine.flow_share differ in length", f.vehicle));
        }
        if thrust.windows(2).any(|w| w[1] <= w[0]) || flow.windows(2).any(|w| w[1] <= w[0]) {
            return Err(format!("{}: the engine map must rise", f.vehicle));
        }
        let (thrust_max_n, flow_max_kg_h) = (n("engine.thrust_max_n")?, n("engine.flow_max_kg_h")?);
        let (idle_thrust_n, idle_flow_kg_h) = (n("engine.idle_thrust_n")?, n("engine.idle_flow_kg_h")?);
        // Idle is the map's first point, whatever the table says there.
        let mut map: Vec<(f64, f64)> = thrust.into_iter().zip(flow).collect();
        map[0] = (idle_thrust_n / thrust_max_n, idle_flow_kg_h / flow_max_kg_h);
        if map[1].0 <= map[0].0 || map[1].1 <= map[0].1 {
            return Err(format!("{}: idle lies past the map's second point", f.vehicle));
        }
        Ok(Jet {
            fuel_usable_kg: n("mass.fuel_usable_kg")?,
            fuel_unusable_kg: n("mass.fuel_unusable_kg")?,
            fuel_density_kg_l: n("mass.fuel_density_kg_l")?,
            thrust_max_n,
            flow_max_kg_h,
            idle_thrust_n,
            idle_flow_kg_h,
            spool_s: n("engine.spool_s")?,
            installation_loss: n("engine.installation_loss")?,
            map,
            thrust_lapse_mach: n("engine.thrust_lapse_mach")?,
            thrust_theta_exp: n("engine.thrust_theta_exp")?,
            flow_mach: n("engine.flow_mach")?,
            flow_scale: n("engine.flow_scale")?,
            temp_min_c: n("engine.temp_min_c")?,
            temp_max_c: n("engine.temp_max_c")?,
            relight_alt_max_m: n("engine.relight_alt_max_m")?,
            relight_speed_mps: (n("engine.relight_speed_min_mps")?, n("engine.relight_speed_max_mps")?),
            generator_w: n("engine.generator_w")?,
            wing_area_m2: n("aero.wing_area_m2")?,
            span_m: n("aero.span_m")?,
            cd0: n("aero.cd0")?,
            k: n("aero.k")?,
            cl_max: n("aero.cl_max")?,
            mach_drag_rise: n("aero.mach_drag_rise")?,
            drag_rise_k: n("aero.drag_rise_k")?,
            hover_margin: n("vtol.hover_margin")?,
            control_reserve: n("vtol.control_reserve")?,
            forward_s: n("vtol.forward_s")?,
            forward_m: n("vtol.forward_m")?,
            forward_kg: n("vtol.forward_kg")?,
            forward_climb_m: n("vtol.forward_climb_m")?,
            back_s: n("vtol.back_s")?,
            back_m: n("vtol.back_m")?,
            back_kg: n("vtol.back_kg")?,
            back_entry_mps: n("vtol.back_entry_mps")?,
            transition_wind_mps: n("vtol.transition_wind_mps")?,
            transition_min_agl_m: n("vtol.transition_min_agl_m")?,
            landing_crosswind_mps: n("vtol.landing_crosswind_mps")?,
        })
    }

    /// The most net thrust it has in this air at this Mach.
    pub fn thrust_available_n(&self, air: &Air, mach: f64) -> f64 {
        self.thrust_max_n
            * air.delta
            * air.theta.powf(-self.thrust_theta_exp)
            * (1.0 - self.thrust_lapse_mach * mach).max(0.0)
            * (1.0 - self.installation_loss)
    }

    /// Idle's net thrust in this air: what it can't throttle below.
    pub fn idle_thrust_n(&self, air: &Air, mach: f64) -> f64 {
        self.thrust_available_n(air, mach) * self.map[0].0
    }

    /// The flow share of maximum at a thrust share of maximum, along the map.
    fn flow_share(&self, thrust_share: f64) -> f64 {
        let m = &self.map;
        if thrust_share <= m[0].0 {
            return m[0].1;
        }
        let i = m.iter().position(|p| p.0 >= thrust_share).unwrap_or(m.len() - 1).max(1);
        let (a, b) = (m[i - 1], m[i]);
        a.1 + (b.1 - a.1) * (thrust_share - a.0) / (b.0 - a.0)
    }

    /// Fuel flow (kg/h) for `thrust` net in this air at this Mach.
    pub fn flow_kg_h(&self, thrust: f64, air: &Air, mach: f64) -> f64 {
        let share = thrust / self.thrust_available_n(air, mach);
        self.flow_share(share) * self.flow_max_kg_h * air.delta * air.theta.sqrt() * (1.0 + self.flow_mach * mach) * self.flow_scale
    }

    /// Drag at `airspeed` carrying `weight_n` of lift, with `store_area` of extra drag area.
    pub fn drag_n(&self, lift_n: f64, store_area: f64, air: &Air, airspeed: f64) -> Result<f64, Refused> {
        let q = 0.5 * air.density * airspeed * airspeed;
        let s = self.wing_area_m2;
        let cl = if q > 0.0 { lift_n / (q * s) } else { f64::INFINITY };
        if cl > self.cl_max {
            return refuse("stall", format!("Below its stall speed at {airspeed:.0} m/s"));
        }
        let mach = airspeed / air.sound_mps;
        let wave = self.drag_rise_k * (mach - self.mach_drag_rise).max(0.0).powi(4);
        let cd = self.cd0 + self.k * cl * cl + store_area / s + wave;
        Ok(q * s * cd)
    }

    pub fn point(&self, mass: f64, store_area: f64, air: &Air, airspeed: f64, vs: f64) -> Result<Point, Refused> {
        let w = mass * G;
        let gamma = if airspeed > 0.0 { (vs / airspeed).clamp(-1.0, 1.0).asin() } else { 0.0 };
        let drag = self.drag_n(w * gamma.cos(), store_area, air, airspeed)?;
        let thrust = drag + w * gamma.sin();
        let mach = airspeed / air.sound_mps;
        let available = self.thrust_available_n(air, mach);
        if thrust > available {
            return refuse(
                "thrust",
                format!("Needs {thrust:.0} N; the engine gives {available:.0} N here"),
            );
        }
        let idle = self.idle_thrust_n(air, mach);
        // Idle's surplus is soaked up by the airframe up to a twentieth of its weight; past that it can't
        // descend so steeply at this speed.
        if thrust < idle - 0.05 * w {
            return refuse("max_descent_rate", format!("Steeper than an idle descent at {airspeed:.0} m/s"));
        }
        Ok(Point { rate: self.flow_kg_h(thrust.max(idle), air, mach), thrust_n: thrust, drag_n: drag })
    }

    /// Whether the engine holds this mass up here with its margin and control reserve.
    pub fn can_hover(&self, mass: f64, air: &Air) -> Result<(), Refused> {
        let need = mass * G * self.hover_margin;
        let have = self.thrust_available_n(air, 0.0) * (1.0 - self.control_reserve);
        if have < need {
            return refuse(
                "hover",
                format!(
                    "Can't hover {mass:.0} kg at {:.0} m density altitude: {have:.0} N of {need:.0} N",
                    air.density_altitude()
                ),
            );
        }
        Ok(())
    }

    pub fn hover_point(&self, mass: f64, air: &Air) -> Result<Point, Refused> {
        self.can_hover(mass, air)?;
        let thrust = mass * G;
        Ok(Point { rate: self.flow_kg_h(thrust, air, 0.0), thrust_n: thrust, drag_n: 0.0 })
    }
}
