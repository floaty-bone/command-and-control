//! The air a leg is flown through: the ICAO standard atmosphere, with the day's temperature where the forecast
//! gives it. Pressure follows the standard with height (pressure altitude taken as the altitude flown); the
//! temperature, and so the density, is the day's.

pub const G: f64 = 9.80665;
/// Specific gas constant of dry air, J/(kg K).
pub const R_AIR: f64 = 287.053;
pub const P0: f64 = 101_325.0;
pub const T0: f64 = 288.15;
pub const RHO0: f64 = 1.225;
const LAPSE: f64 = 0.0065;
const TROPOPAUSE_M: f64 = 11_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Air {
    pub alt_m: f64,
    pub temp_k: f64,
    pub pressure_pa: f64,
    pub density: f64,
    /// Pressure over sea level's standard.
    pub delta: f64,
    /// Temperature over sea level's standard.
    pub theta: f64,
    /// Density over sea level's standard.
    pub sigma: f64,
    pub sound_mps: f64,
}

/// The standard temperature at a height, kelvin.
pub fn isa_temp_k(alt_m: f64) -> f64 {
    T0 - LAPSE * alt_m.min(TROPOPAUSE_M)
}

fn isa_pressure(alt_m: f64) -> f64 {
    let h = alt_m.min(TROPOPAUSE_M);
    let p = P0 * (1.0 - LAPSE * h / T0).powf(G / (LAPSE * R_AIR));
    if alt_m <= TROPOPAUSE_M {
        p
    } else {
        p * (-(G * (alt_m - TROPOPAUSE_M)) / (R_AIR * isa_temp_k(TROPOPAUSE_M))).exp()
    }
}

/// The air at a height, at the day's temperature there (°C) when it is known, the standard's otherwise.
pub fn at(alt_m: f64, temp_c: Option<f64>) -> Air {
    let temp_k = temp_c.map_or_else(|| isa_temp_k(alt_m), |c| c + 273.15);
    let pressure_pa = isa_pressure(alt_m);
    let density = pressure_pa / (R_AIR * temp_k);
    Air {
        alt_m,
        temp_k,
        pressure_pa,
        density,
        delta: pressure_pa / P0,
        theta: temp_k / T0,
        sigma: density / RHO0,
        sound_mps: (1.4 * R_AIR * temp_k).sqrt(),
    }
}

/// The air at a height with the temperature off the standard by `dev_k`.
pub fn isa_dev(alt_m: f64, dev_k: f64) -> Air {
    at(alt_m, Some(isa_temp_k(alt_m) + dev_k - 273.15))
}

impl Air {
    /// The height in the standard atmosphere with this density: what a rotor or a wing feels.
    pub fn density_altitude(&self) -> f64 {
        // Troposphere only, which is where these vehicles fly.
        let exp = 1.0 / (G / (LAPSE * R_AIR) - 1.0);
        T0 / LAPSE * (1.0 - self.sigma.powf(exp))
    }

    pub fn temp_c(&self) -> f64 {
        self.temp_k - 273.15
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standard_atmosphere() {
        let sl = at(0.0, None);
        assert!((sl.density - 1.225).abs() < 1e-3);
        assert!((sl.sound_mps - 340.3).abs() < 0.5);
        let a = at(3000.0, None);
        assert!((a.density - 0.9091).abs() < 2e-3, "{}", a.density);
        assert!((a.delta - 0.6920).abs() < 2e-3);
        assert!((a.density_altitude() - 3000.0).abs() < 5.0);
        // A hot day at sea level is thinner air: about 500 m of density altitude at ISA+15.
        let hot = isa_dev(0.0, 15.0);
        assert!((hot.density_altitude() - 530.0).abs() < 150.0, "{}", hot.density_altitude());
    }
}
