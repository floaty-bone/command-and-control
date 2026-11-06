//! The rotorcraft: momentum theory for the induced power (Glauert's inflow through a disk tilted into the drag),
//! blade profile power growing with advance ratio, fuselage parasite power, and climb.

use super::air::{Air, G};
use super::figures::Figures;
use super::{Point, Refused, refuse};

/// The induced velocity through a disk of `area` making `thrust`, at `airspeed` with the disk tilted forward by
/// `tilt` radians (Glauert), by fixed-point iteration.
pub fn induced_mps(thrust: f64, air: &Air, area: f64, airspeed: f64, tilt: f64) -> f64 {
    let vh2 = thrust / (2.0 * air.density * area);
    let (axial, edge) = (airspeed * tilt.sin(), airspeed * tilt.cos());
    let mut v = vh2.sqrt();
    for _ in 0..100 {
        let next = vh2 / (edge * edge + (axial + v) * (axial + v)).sqrt();
        if (next - v).abs() < 1e-6 {
            return next;
        }
        v = 0.5 * (v + next);
    }
    v
}

/// Whether `power` (W) leaves the margin a hover needs under `limit`.
pub fn power_margin(power: f64, limit: f64, margin: f64, air: &Air) -> Result<(), Refused> {
    if power * (1.0 + margin) > limit {
        return refuse(
            "hover",
            format!(
                "Can't hover at {:.0} m density altitude with its margin: {power:.0} W of {limit:.0} W",
                air.density_altitude()
            ),
        );
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Helicopter {
    pub radius_m: f64,
    pub solidity: f64,
    pub tip_speed_mps: f64,
    pub blade_cd0: f64,
    pub induced_factor: f64,
    pub profile_k: f64,
    pub ct_sigma_max: f64,
    pub download: f64,
    pub flat_plate_m2: f64,
    pub tail_share: f64,
    pub drivetrain_eff: f64,
    pub motor_eff: f64,
    pub power_continuous_w: f64,
    pub power_peak_w: f64,
    pub power_peak_s: f64,
    pub descent_recovery: f64,
    pub hover_power_margin: f64,
}

impl Helicopter {
    pub fn from(f: &Figures) -> Result<Helicopter, String> {
        let n = |k: &str| f.num(k);
        Ok(Helicopter {
            radius_m: n("rotor.radius_m")?,
            solidity: n("rotor.solidity")?,
            tip_speed_mps: n("rotor.tip_speed_mps")?,
            blade_cd0: n("rotor.blade_cd0")?,
            induced_factor: n("rotor.induced_factor")?,
            profile_k: n("rotor.profile_k")?,
            ct_sigma_max: n("rotor.ct_sigma_max")?,
            download: n("rotor.download")?,
            flat_plate_m2: n("rotor.flat_plate_m2")?,
            tail_share: n("rotor.tail_share")?,
            drivetrain_eff: n("rotor.drivetrain_eff")?,
            motor_eff: n("rotor.motor_eff")?,
            power_continuous_w: n("rotor.power_continuous_w")?,
            power_peak_w: n("rotor.power_peak_w")?,
            power_peak_s: n("rotor.power_peak_s")?,
            descent_recovery: n("rotor.descent_recovery")?,
            hover_power_margin: n("limits.hover_power_margin")?,
        })
    }

    pub fn area(&self) -> f64 {
        std::f64::consts::PI * self.radius_m * self.radius_m
    }

    /// Electrical power (W) to fly at `airspeed` and `vs`.
    pub fn point(&self, mass: f64, store_area: f64, air: &Air, airspeed: f64, vs: f64) -> Result<Point, Refused> {
        let w = mass * G;
        let a = self.area();
        // The fuselage under the rotor costs thrust in a hover; forward, the wake is blown clear of it.
        let thrust = w * (1.0 + self.download * (1.0 - (airspeed / 10.0).min(1.0)));
        let ct_sigma = thrust / (air.density * a * self.tip_speed_mps.powi(2) * self.solidity);
        if ct_sigma > self.ct_sigma_max {
            return refuse(
                "blade_stall",
                format!("Blades stall at {:.0} m density altitude ({ct_sigma:.3} CT/σ)", air.density_altitude()),
            );
        }
        let drag = 0.5 * air.density * (self.flat_plate_m2 + store_area) * airspeed * airspeed;
        let tilt = (drag / w).atan();
        let vi = induced_mps(thrust, air, a, airspeed, tilt);
        let mu = airspeed / self.tip_speed_mps;
        let induced = self.induced_factor * thrust * vi;
        let profile = self.solidity * self.blade_cd0 / 8.0 * air.density * a * self.tip_speed_mps.powi(3) * (1.0 + self.profile_k * mu * mu);
        let parasite = drag * airspeed;
        let climb = if vs >= 0.0 { w * vs } else { w * vs * self.descent_recovery };
        let main = (induced + profile + parasite + climb).max(0.2 * profile);
        let electrical = main * (1.0 + self.tail_share) / (self.drivetrain_eff * self.motor_eff);
        if electrical > self.power_peak_w {
            return refuse("power", format!("Needs {electrical:.0} W, past its {:.0} W peak", self.power_peak_w));
        }
        if electrical > self.power_continuous_w && vs <= 0.0 {
            return refuse(
                "power",
                format!("Needs {electrical:.0} W, past its {:.0} W continuous", self.power_continuous_w),
            );
        }
        Ok(Point { rate: electrical, thrust_n: thrust, drag_n: drag })
    }
}

#[derive(Debug, Clone)]
pub struct Multirotor {
    pub count: f64,
    pub radius_m: f64,
    pub figure_of_merit: f64,
    pub induced_factor_forward: f64,
    pub body_cda_m2: f64,
    pub body_cda_tilt: f64,
    pub motor_eff: f64,
    pub power_max_w: f64,
    pub descent_recovery: f64,
    pub hover_power_margin: f64,
}

impl Multirotor {
    pub fn from(f: &Figures) -> Result<Multirotor, String> {
        let n = |k: &str| f.num(k);
        Ok(Multirotor {
            count: n("rotor.count")?,
            radius_m: n("rotor.radius_m")?,
            figure_of_merit: n("rotor.figure_of_merit")?,
            induced_factor_forward: n("rotor.induced_factor_forward")?,
            body_cda_m2: n("rotor.body_cda_m2")?,
            body_cda_tilt: n("rotor.body_cda_tilt")?,
            motor_eff: n("rotor.motor_eff")?,
            power_max_w: n("rotor.power_max_w")?,
            descent_recovery: n("rotor.descent_recovery")?,
            hover_power_margin: n("limits.hover_power_margin")?,
        })
    }

    pub fn area(&self) -> f64 {
        self.count * std::f64::consts::PI * self.radius_m * self.radius_m
    }

    /// Electrical power (W) to fly at `airspeed` and `vs`, tilted into its drag no further than `tilt_max_deg`.
    pub fn point(
        &self,
        mass: f64,
        store_area: f64,
        air: &Air,
        airspeed: f64,
        vs: f64,
        tilt_max_deg: f64,
    ) -> Result<Point, Refused> {
        let w = mass * G;
        // The body shows more of itself as it tilts: iterate the tilt and its drag together.
        let mut tilt: f64 = 0.0;
        let mut drag = 0.0;
        for _ in 0..20 {
            let cda = self.body_cda_m2 * (1.0 + self.body_cda_tilt * tilt) + store_area;
            drag = 0.5 * air.density * cda * airspeed * airspeed;
            tilt = (drag / w).atan();
        }
        if tilt.to_degrees() > tilt_max_deg {
            return refuse(
                "airspeed_max",
                format!("Tilts {:.0}° at {airspeed:.0} m/s, past its {tilt_max_deg:.0}°", tilt.to_degrees()),
            );
        }
        let thrust = w.hypot(drag);
        let vi = induced_mps(thrust, air, self.area(), airspeed, tilt);
        let kappa = 1.0 + (self.induced_factor_forward - 1.0) * (airspeed / 5.0).min(1.0);
        let rotor = kappa * thrust * vi / self.figure_of_merit;
        let climb = if vs >= 0.0 { w * vs } else { w * vs * self.descent_recovery };
        let mech = (rotor + drag * airspeed + climb).max(0.5 * rotor);
        let electrical = mech / self.motor_eff;
        if electrical > self.power_max_w {
            return refuse("power", format!("Needs {electrical:.0} W, past its {:.0} W", self.power_max_w));
        }
        Ok(Point { rate: electrical, thrust_n: thrust, drag_n: drag })
    }
}
