//! Each asset's performance model (ROUTE_PLANNING_PLAN step 2.1), served as the inspector's Performance section.
//! The models are `c2-route`'s, from the vehicles folder (`--vehicles`) over the built-in placeholders; an asset
//! names its vehicle by `ontology.specific_type`.

use c2_route::perf::{Library, Model, summary};

use crate::pb::{Entity, Performance, RangeAtAltitude};

/// Stores it still carries: the payload of a vehicle that has one, counted from its munitions.
fn stores(e: &Entity) -> u32 {
    e.supplies
        .as_ref()
        .map_or(0, |s| s.munitions.iter().filter(|m| !m.one_way).map(|m| m.quantity).sum::<u32>())
        .min(1)
}

pub fn model_of<'a>(lib: &'a Library, e: &Entity) -> Option<&'a Model> {
    let vehicle = e.ontology.as_ref().map(|o| o.specific_type.as_str()).unwrap_or_default();
    lib.get(vehicle)
}

/// The section for an asset as it is now: its altitude, its fuel or charge, what it carries.
pub fn performance(lib: &Library, e: &Entity) -> Result<Performance, String> {
    let m = model_of(lib, e).ok_or("No performance model for its vehicle")?;
    let share = e.power_state.as_ref().map_or(1.0, |p| p.percent_remaining / 100.0);
    let alt = e.location.as_ref().and_then(|l| l.position.as_ref()).map_or(0.0, |p| p.alt_hae_m);
    let cruise = e.task_catalog.as_ref().map_or(0.0, |c| c.cruise_mps);
    let stores = if m.store.is_some() { stores(e) } else { 0 };
    let s = summary(m, share, stores, alt, cruise);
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Location, Munition, Ontology, PowerState, Position, Supplies, TaskCatalog};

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
        let p = performance(&lib, &delta(50.0, 1, 500.0)).unwrap();
        assert_eq!((p.vehicle.as_str(), p.source.as_str(), p.unit.as_str()), ("delta-vtol", "Placeholder", "kg"));
        assert!((p.left - 20.0).abs() < 1e-9 && (p.mass_kg - 85.5).abs() < 1e-9, "{p:?}");
        assert!(p.hover_per_min > 1.0 && p.hover_refused.is_empty());
        assert_eq!(p.placeholders, p.figures);
        // Its chart: sea level to its ceiling, the jet going furthest high.
        assert_eq!(p.range_by_altitude.len(), 25);
        assert!(p.best_alt_m >= 5000.0, "{}", p.best_alt_m);
        // Delivered, it is 20 kg lighter.
        let light = performance(&lib, &delta(50.0, 0, 500.0)).unwrap();
        assert!((p.mass_kg - light.mass_kg - 20.0).abs() < 1e-9);
        // Full and high, it can't hover, and says why.
        let high = performance(&lib, &delta(100.0, 1, 2500.0)).unwrap();
        assert!(high.hover_per_min == 0.0 && high.hover_refused.starts_with("Can't hover"), "{high:?}");
        // A vehicle with no model is refused.
        let mut robot = delta(50.0, 0, 0.0);
        robot.ontology.as_mut().unwrap().specific_type = "ground-robot".into();
        assert!(performance(&lib, &robot).is_err());
    }
}
