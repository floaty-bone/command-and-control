//! Each asset's performance model (ROUTE_PLANNING_PLAN step 2.1), served as the inspector's Performance section.
//! The models are `c2-route`'s, from the vehicles folder (`--vehicles`) over the built-in placeholders; an asset
//! names its vehicle by `ontology.specific_type`. What its flights fitted (step 2.3, `fits.rs`) goes on top.

use c2_route::perf::burn::BurnTable as Table;
use c2_route::perf::{Library, Model, summary};

use crate::pb::{BurnTable, Entity, Performance, PerformanceFit, RangeAtAltitude};

/// Stores it still carries: the payload of a vehicle that has one, counted from its munitions.
pub fn stores(e: &Entity) -> u32 {
    e.supplies
        .as_ref()
        .map_or(0, |s| s.munitions.iter().filter(|m| !m.one_way).map(|m| m.quantity).sum::<u32>())
        .min(1)
}

pub fn model_of<'a>(lib: &'a Library, e: &Entity) -> Option<&'a Model> {
    let vehicle = e.ontology.as_ref().map(|o| o.specific_type.as_str()).unwrap_or_default();
    lib.get(vehicle)
}

/// The section for an asset as it is now: its altitude, its fuel or charge, what it carries, and its fit.
pub fn performance(lib: &Library, fit: Option<&PerformanceFit>, e: &Entity) -> Result<Performance, String> {
    let m = crate::fits::model_for(lib, fit, e).ok_or("No performance model for its vehicle")?;
    let share = e.power_state.as_ref().map_or(1.0, |p| p.percent_remaining / 100.0);
    let alt = e.location.as_ref().and_then(|l| l.position.as_ref()).map_or(0.0, crate::heights::msl);
    let cruise = e.task_catalog.as_ref().map_or(0.0, |c| c.cruise_mps);
    let stores = if m.store.is_some() { stores(e) } else { 0 };
    let s = summary(&m, share, stores, alt, cruise);
    let fit = fit.cloned().unwrap_or_default();
    Ok(Performance {
        vehicle: s.vehicle,
        name: s.name,
        source: s.source,
        figures: s.figures as u32,
        placeholders: s.placeholders as u32,
        missing: s.missing,
        mass_kg: s.mass_kg,
        max_takeoff_kg: s.max_takeoff_kg,
        left: s.left,
        unit: s.unit.id().into(),
        hover_per_min: s.hover_per_min,
        hover_refused: s.hover_refused.unwrap_or_default(),
        cruise_mps: s.cruise_mps,
        turn_radius_m: s.turn_radius_m,
        max_bank_deg: s.max_bank_deg,
        best_range_mps: s.best_range_mps,
        range_per_unit_m: s.range_per_unit_m,
        alt_m: s.alt_m,
        ceiling_m: s.ceiling_m,
        range_by_altitude: s
            .range_by_altitude
            .iter()
            .map(|&(alt_m, range_per_unit_m, airspeed_mps)| RangeAtAltitude { alt_m, range_per_unit_m, airspeed_mps })
            .collect(),
        best_alt_m: s.best_alt_m,
        flights: fit.flights,
        pending_fit: fit.pending,
        fit_note: fit.note,
        flight_used: fit.flight_used,
        flight_predicted: fit.flight_predicted,
        flight_seconds: fit.flight_seconds,
        fitted: fit.figures,
        limits: c2_route::perf::vehicle_limits(&m)
            .into_iter()
            .filter_map(|(k, v)| match v {
                c2_route::settings::Value::Num(n) => Some((k.to_string(), n)),
                _ => None,
            })
            .collect(),
        limit_texts: c2_route::perf::vehicle_limits(&m)
            .into_iter()
            .filter_map(|(k, v)| match v {
                c2_route::settings::Value::Text(t) => Some((k.to_string(), t)),
                _ => None,
            })
            .collect(),
    })
}

/// A vehicle's burn as the simulator reads it: its own model, never an airframe's fit.
pub fn burn_table(m: &Model) -> BurnTable {
    let t = Table::build(m);
    // A jet's fuel in kg; a pack's usable energy at 25 °C.
    let usable = m.left(&m.full(0));
    BurnTable {
        vehicle: t.vehicle,
        hash: format!("{:016x}", t.hash),
        unit: m.unit().id().into(),
        usable,
        shares: t.shares,
        stores: t.stores,
        temp_devs_k: t.temp_devs_k,
        alts_m: t.alts_m,
        airspeeds_mps: t.airspeeds_mps,
        vs_mps: t.vs_mps,
        held_min_mps: t.held_min_mps,
        rates: t.rates.iter().map(|&r| r as f32).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{FittedFigure, Location, Munition, Ontology, PowerState, Position, Supplies, TaskCatalog};

    fn delta(percent: f64, carried: u32, alt: f64) -> Entity {
        Entity {
            entity_id: "a1".into(),
            ontology: Some(Ontology { specific_type: "delta-vtol".into(), ..Default::default() }),
            power_state: Some(PowerState { percent_remaining: percent, ..Default::default() }),
            location: Some(Location {
                position: Some(Position { alt_hae_m: alt, ..Default::default() }),
                ..Default::default()
            }),
            task_catalog: Some(TaskCatalog { cruise_mps: 56.6, ..Default::default() }),
            supplies: Some(Supplies {
                munitions: vec![Munition { id: "payload".into(), quantity: carried, capacity: 1, ..Default::default() }],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn an_asset_gets_its_vehicles_section() {
        let lib = Library::builtin();
        let p = performance(&lib, None, &delta(50.0, 1, 500.0)).unwrap();
        assert_eq!((p.vehicle.as_str(), p.source.as_str(), p.unit.as_str()), ("delta-vtol", "Placeholder", "kg"));
        assert!((p.left - 20.0).abs() < 1e-9 && (p.mass_kg - 85.5).abs() < 1e-9, "{p:?}");
        assert!(p.hover_per_min > 1.0 && p.hover_refused.is_empty());
        assert_eq!(p.placeholders, p.figures);
        // What it fills in a route's settings: its ceiling, and its icing tolerance as a word.
        assert_eq!(p.limits.get("ceiling"), Some(&p.ceiling_m));
        assert!(p.limits.contains_key("wind_limit") && p.limit_texts.contains_key("icing_tolerance"), "{p:?}");
        // Its chart: sea level to its ceiling, the jet going furthest high.
        assert_eq!(p.range_by_altitude.len(), 25);
        assert!(p.best_alt_m >= 5000.0, "{}", p.best_alt_m);
        // Delivered, it is 20 kg lighter.
        let light = performance(&lib, None, &delta(50.0, 0, 500.0)).unwrap();
        assert!((p.mass_kg - light.mass_kg - 20.0).abs() < 1e-9);
        // Full and high, it can't hover, and says why.
        let high = performance(&lib, None, &delta(100.0, 1, 2500.0)).unwrap();
        assert!(high.hover_per_min == 0.0 && high.hover_refused.starts_with("Can't hover"), "{high:?}");
        // A vehicle with no model is refused.
        let mut robot = delta(50.0, 0, 0.0);
        robot.ontology.as_mut().unwrap().specific_type = "ground-robot".into();
        assert!(performance(&lib, None, &robot).is_err());
    }

    #[test]
    fn a_fitted_airframe_is_planned_with_its_fit() {
        let lib = Library::builtin();
        let e = delta(50.0, 1, 500.0);
        let fit = PerformanceFit {
            asset_id: "a1".into(),
            flights: 3,
            figures: vec![FittedFigure { key: "nav.performance_factor".into(), value: 1.1, was: 1.0 }],
            note: "Factor 1.100 from 3 flights".into(),
            ..Default::default()
        };
        let p = performance(&lib, Some(&fit), &e).unwrap();
        let own = performance(&lib, None, &e).unwrap();
        assert_eq!(p.source, "Fitted · 3 flights");
        assert_eq!((p.flights, p.fitted.len()), (3, 1));
        // A tenth more fuel a kilometre.
        assert!((own.range_per_unit_m / p.range_per_unit_m - 1.1).abs() < 0.01, "{} {}", own.range_per_unit_m, p.range_per_unit_m);
    }

    #[test]
    fn the_burn_table_is_the_vehicles_own() {
        let lib = Library::builtin();
        let t = burn_table(lib.get("quadcopter").unwrap());
        let n = t.shares.len() * t.stores.len() * t.temp_devs_k.len() * t.alts_m.len() * t.airspeeds_mps.len() * t.vs_mps.len();
        assert_eq!(t.rates.len(), n);
        assert_eq!((t.unit.as_str(), t.stores.len()), ("Wh", 2));
        assert!(t.usable > 600.0 && t.usable < 720.0, "{}", t.usable);
    }
}
