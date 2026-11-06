//! The vehicle's own limits as settings (`settings.rs`): the bounds that read "≤ vehicle". An order or a saved
//! preset may tighten them and never loosen them; a built-in preset's value past them is held to them.

use super::Model;
use crate::settings::{self, Changes, Effective, Value};

/// The vehicle's value for every setting it limits.
pub fn vehicle_limits(m: &Model) -> Vec<(&'static str, Value)> {
    let l = &m.limits;
    let mut out = vec![
        ("ceiling", Value::Num(l.ceiling_m)),
        ("max_climb_rate", Value::Num(l.climb_mps)),
        ("max_descent_rate", Value::Num(l.descent_mps)),
        ("airspeed_max", Value::Num(l.airspeed_max_mps)),
        ("wind_limit", Value::Num(l.wind_mps)),
        ("gust_limit", Value::Num(l.gust_mps)),
        ("max_flight_time", Value::Num(l.flight_time_min)),
        ("max_bank", Value::Num(l.bank_deg)),
        ("max_load_factor", Value::Num(l.load_factor_max)),
        ("icing_tolerance", Value::Text(l.icing.clone())),
        ("turbulence_tolerance", Value::Text(l.turbulence.clone())),
    ];
    if l.airspeed_min_mps > 0.0 {
        out.push(("airspeed_min", Value::Num(l.airspeed_min_mps)));
    }
    out
}

fn shown(v: &Value) -> String {
    match v {
        Value::Num(n) => {
            let s = format!("{n:.1}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        Value::Text(t) => t.clone(),
        Value::None => String::new(),
    }
}

/// Whether an order's (or a saved preset's) changes stay within the vehicle's limits: the first that doesn't is
/// named with the vehicle's own value.
pub fn within_vehicle(m: &Model, c: &Changes) -> Result<(), String> {
    for (key, own) in vehicle_limits(m) {
        let Some(s) = settings::find(key) else { continue };
        let given = match (c.settings.get(key), c.choices.get(key)) {
            (Some(n), _) => Value::Num(*n),
            (None, Some(t)) if matches!(s.kind, settings::Kind::Choice(_)) => Value::Text(t.clone()),
            // Set to none, it is the vehicle's own: never looser.
            _ => continue,
        };
        if !settings::as_tight(s, &given, &own) {
            let unit = if s.unit.is_empty() || matches!(own, Value::Text(_)) { String::new() } else { format!(" {}", s.unit) };
            return Err(format!(
                "{key}: {}{unit} is past the {}'s {}{unit}",
                shown(&given),
                m.figures.name.to_lowercase(),
                shown(&own)
            ));
        }
    }
    Ok(())
}

/// Every limit held to the vehicle's own: none becomes the vehicle's value, and a looser one is brought in to it.
pub fn clamp(m: &Model, e: &mut Effective) {
    for (key, own) in vehicle_limits(m) {
        let Some(s) = settings::find(key) else { continue };
        let Some(v) = e.get_mut(s.key) else { continue };
        if !settings::as_tight(s, v, &own) {
            *v = own;
        }
    }
}
