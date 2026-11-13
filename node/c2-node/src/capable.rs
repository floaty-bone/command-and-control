//! Who can take an order (AGENT_PLAN step 1): the judgement the browser's menus, rules, team orders
//! and the agent all share, so they give the same answer. Judged from what the assets advertise
//! (their catalog, cruise speed, power and domain), never from a table of vehicle types.

use crate::pb::{
    Candidate, ConnectionStatus, Disposition, Entity, Environment, LatLon, Munition, TaskType,
    Template, geo_shape,
};

/// Below this much power an asset takes nothing but Return to base.
pub const LOW_POWER: f64 = 25.0;

/// What an order is aimed at.
#[derive(Clone, Copy)]
pub enum Target<'a> {
    None,
    Point(&'a LatLon),
    Track(&'a Entity),
    Zone(&'a Entity),
}

/// What an operator calls an order type.
pub fn label(t: TaskType) -> &'static str {
    match t {
        TaskType::MoveTo => "Move to",
        TaskType::Hold => "Hold",
        TaskType::Orbit => "Orbit",
        TaskType::Investigate => "Investigate",
        TaskType::Engage => "Engage",
        TaskType::Search => "Search",
        TaskType::ReturnToBase => "Return to base",
        TaskType::Job => "Job",
        TaskType::Unspecified => "Order",
    }
}

pub fn is_asset(e: &Entity) -> bool {
    e.ontology.as_ref().map(|o| o.template()) == Some(Template::Asset)
}

pub fn in_catalog(e: &Entity, t: TaskType) -> bool {
    e.task_catalog
        .as_ref()
        .is_some_and(|c| c.task_types.contains(&(t as i32)))
}

pub fn is_offline(e: &Entity) -> bool {
    e.health.as_ref().map(|h| h.connection_status()) == Some(ConnectionStatus::Offline)
}

/// Where an entity is: a track's or asset's position, or the middle of a zone.
pub fn position(e: &Entity) -> Option<(f64, f64)> {
    if let Some(p) = e.location.as_ref().and_then(|l| l.position.as_ref()) {
        return Some((p.lat_deg, p.lon_deg));
    }
    match e.geo_shape.as_ref()?.shape.as_ref()? {
        geo_shape::Shape::Circle(c) => c.center.as_ref().map(|p| (p.lat_deg, p.lon_deg)),
        geo_shape::Shape::Polygon(p) if !p.points.is_empty() => {
            let n = p.points.len() as f64;
            Some((
                p.points.iter().map(|q| q.lat_deg).sum::<f64>() / n,
                p.points.iter().map(|q| q.lon_deg).sum::<f64>() / n,
            ))
        }
        _ => None,
    }
}

fn target_position(t: Target) -> Option<(f64, f64)> {
    match t {
        Target::None => None,
        Target::Point(p) => Some((p.lat_deg, p.lon_deg)),
        Target::Track(e) | Target::Zone(e) => position(e),
    }
}

/// Metres between two points along the geodesic on WGS-84, as the map and the planner have it.
pub fn distance_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    c2_route::geo::distance_m(c2_route::geo::LatLon::new(lat1, lon1), c2_route::geo::LatLon::new(lat2, lon2))
}

/// The initial course of the geodesic from one point to another, degrees true.
pub fn bearing_deg(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    c2_route::geo::bearing_deg(c2_route::geo::LatLon::new(lat1, lon1), c2_route::geo::LatLon::new(lat2, lon2))
}

/// Why this asset can't take this order, or `None` if it can. Out of contact and busy aren't
/// reasons: an order to a silent asset waits for it, and a newer order replaces the one it is on.
pub fn why_not(asset: &Entity, t: TaskType, target: Target) -> Option<String> {
    if !in_catalog(asset, t) {
        return Some(format!("Can't {}", label(t).to_lowercase()));
    }
    if matches!(t, TaskType::Investigate | TaskType::Engage) {
        let Target::Track(track) = target else {
            return Some("No such track".into());
        };
        let air = asset.mil_view.as_ref().map(|m| m.environment()) == Some(Environment::Air);
        if crate::rules::airborne(track) && !air {
            return Some("Can't reach it".into());
        }
        let ours = matches!(
            track.mil_view.as_ref().map(|m| m.disposition()),
            Some(Disposition::Friendly | Disposition::AssumedFriendly)
        );
        if t == TaskType::Engage && ours {
            return Some("Believed friendly".into());
        }
        // A valid Mode 5 reply, still fresh, is a friend whatever it is called (IDENTITY_PLAN step 3).
        if t == TaskType::Engage && crate::identity::friendly_reply(track, now_ms()) {
            return Some("IFF: friend".into());
        }
        // A point is only somewhere to look: nothing is fired at it until it is a track.
        if t == TaskType::Engage
            && track.ontology.as_ref().map(|o| o.template()) == Some(Template::Point)
        {
            return Some("Not a track".into());
        }
    }
    if t == TaskType::Engage && asset.supplies.is_some() && munition_for(asset).is_none() {
        return Some("No munitions".into());
    }
    if rearming(asset, now_ms()) && !matches!(t, TaskType::Hold | TaskType::ReturnToBase) {
        return Some("Rearming".into());
    }
    // Fuel limits off (`settings::fuel_on_by_default`, for development): reach is no limit.
    if let (Some(there), Some(r), true) = (target_position(target), reach(asset), c2_route::settings::fuel_on_by_default()) {
        let (lat, lon) = position(asset).unwrap_or(there);
        let need = distance_m(lat, lon, there.0, there.1)
            + distance_m(there.0, there.1, r.home.0, r.home.1);
        if need > r.metres {
            return Some(format!(
                "Can't get there and back ({:.1} of {:.1} km)",
                need / 1000.0,
                r.metres / 1000.0
            ));
        }
    }
    let power = asset.power_state.as_ref().map(|p| p.percent_remaining);
    if let Some(pct) = power.filter(|&p| p < LOW_POWER)
        && t != TaskType::ReturnToBase
    {
        let what = crate::problems::power_label(asset);
        return Some(format!("{what} {}%: returning to base only", pct.round()));
    }
    None
}

/// What an Engage by this asset would fire (SENSOR_PICTURE_PLAN step 2): the first munition in its load with an
/// engagement left, its one-way attack (the airframe) only when nothing else is left. None when it carries
/// nothing it can fire, or says nothing of what it carries. The browser's `munitionFor` is the same rule.
pub fn munition_for(e: &Entity) -> Option<&Munition> {
    let left: Vec<&Munition> = e
        .supplies
        .as_ref()?
        .munitions
        .iter()
        .filter(|m| m.quantity >= m.per_engage.max(1))
        .collect();
    left.iter()
        .find(|m| !m.one_way)
        .or_else(|| left.iter().find(|m| m.one_way))
        .copied()
}

/// How far an asset can go on what it has left, at cruise, and where home is (SENSOR_PICTURE_PLAN step 3).
pub struct Reach {
    pub metres: f64,
    pub home: (f64, f64),
}

/// Its reach, when it says enough to judge: a cruise speed, a runtime and a home.
pub fn reach(e: &Entity) -> Option<Reach> {
    let catalog = e.task_catalog.as_ref()?;
    let home = catalog.home.as_ref()?;
    let p = e.power_state.as_ref()?;
    let runtime = if p.moving_runtime_s > 0.0 {
        p.moving_runtime_s
    } else {
        p.runtime_s
    };
    (catalog.cruise_mps > 0.0 && runtime > 0.0).then(|| Reach {
        metres: runtime * catalog.cruise_mps,
        home: (home.lat_deg, home.lon_deg),
    })
}

/// Being turned round at home (refuelled or recharged, and rearmed) at `now_ms`.
pub fn rearming(e: &Entity, now_ms: i64) -> bool {
    e.supplies
        .as_ref()
        .and_then(|s| s.rearm_until.as_ref())
        .is_some_and(|t| t.seconds * 1000 + i64::from(t.nanos) / 1_000_000 > now_ms)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Every asset with this order in its catalog, those that can take it first, each nearest first.
pub fn candidates<'a>(
    assets: impl IntoIterator<Item = &'a Entity>,
    t: TaskType,
    target: Target,
    busy: impl Fn(&str) -> bool,
) -> Vec<Candidate> {
    let at = target_position(target);
    let mut assets_expendable: Vec<String> = Vec::new();
    let mut list: Vec<Candidate> = assets
        .into_iter()
        .filter(|e| is_asset(e) && in_catalog(e, t))
        .map(|e| {
            if e.task_catalog.as_ref().is_some_and(|c| c.expendable) {
                assets_expendable.push(e.entity_id.clone());
            }
            let distance_m = match (at, position(e)) {
                (Some((la, lo)), Some((lb, lob))) => distance_m(lb, lob, la, lo),
                _ => 0.0,
            };
            let cruise = e.task_catalog.as_ref().map_or(0.0, |c| c.cruise_mps);
            Candidate {
                asset_id: e.entity_id.clone(),
                callsign: e
                    .aliases
                    .as_ref()
                    .map(|a| a.name.clone())
                    .unwrap_or_default(),
                distance_m,
                eta_s: if cruise > 0.0 {
                    (distance_m / cruise).round() as u32
                } else {
                    0
                },
                why: why_not(e, t, target).unwrap_or_default(),
                offline: is_offline(e),
                busy: busy(&e.entity_id),
                munition: if t == TaskType::Engage {
                    munition_for(e).map(|m| m.name.clone()).unwrap_or_default()
                } else {
                    String::new()
                },
                one_way: t == TaskType::Engage && munition_for(e).is_some_and(|m| m.one_way),
                ..Default::default()
            }
        })
        .collect();
    // For Engage, the expendable go first: where there is risk, the cheap asset is the one to send.
    let expendable = |id: &str| t == TaskType::Engage && assets_expendable.iter().any(|x| x == id);
    list.sort_by(|a, b| {
        (!a.why.is_empty())
            .cmp(&!b.why.is_empty())
            .then(expendable(&b.asset_id).cmp(&expendable(&a.asset_id)))
            .then(a.distance_m.total_cmp(&b.distance_m))
    });
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{
        Aliases, Location, MilView, Ontology, PlatformType, Position, PowerState, Supplies,
        TaskCatalog,
    };

    fn asset(id: &str, lat: f64, air: bool, types: &[TaskType], power: f64) -> Entity {
        Entity {
            entity_id: id.into(),
            ontology: Some(Ontology {
                template: Template::Asset as i32,
                ..Default::default()
            }),
            aliases: Some(Aliases {
                name: id.to_uppercase(),
                ..Default::default()
            }),
            mil_view: Some(MilView {
                environment: if air {
                    Environment::Air
                } else {
                    Environment::Land
                } as i32,
                ..Default::default()
            }),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: lat,
                    lon_deg: 0.0,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            task_catalog: Some(TaskCatalog {
                task_types: types.iter().map(|t| *t as i32).collect(),
                cruise_mps: 20.0,
                orbit_radius_m: 800.0,
                ..Default::default()
            }),
            power_state: Some(PowerState {
                percent_remaining: power,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn track(airborne: bool, disposition: Disposition) -> Entity {
        Entity {
            entity_id: "t1".into(),
            ontology: Some(Ontology {
                template: Template::Track as i32,
                platform_type: if airborne {
                    PlatformType::Uav
                } else {
                    PlatformType::Car
                } as i32,
                ..Default::default()
            }),
            mil_view: Some(MilView {
                disposition: disposition as i32,
                ..Default::default()
            }),
            location: Some(Location {
                position: Some(Position::default()),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    const LOOK: &[TaskType] = &[
        TaskType::Investigate,
        TaskType::Engage,
        TaskType::ReturnToBase,
    ];

    #[test]
    fn nearest_first_and_those_that_cant_last_with_why() {
        let far = asset("far", 0.02, true, LOOK, 90.0);
        let near = asset("near", 0.01, true, LOOK, 90.0);
        let ground = asset("ground", 0.001, false, LOOK, 90.0);
        let low = asset("low", 0.005, true, LOOK, 20.0);
        let none = asset("none", 0.0, true, &[TaskType::Hold], 90.0);
        let uav = track(true, Disposition::Hostile);
        let list = candidates(
            [&far, &near, &ground, &low, &none],
            TaskType::Investigate,
            Target::Track(&uav),
            |id| id == "far",
        );
        let ids: Vec<&str> = list.iter().map(|c| c.asset_id.as_str()).collect();
        assert_eq!(ids, ["near", "far", "ground", "low"]);
        assert!(list[1].busy);
        assert_eq!(list[2].why, "Can't reach it");
        assert_eq!(list[3].why, "Battery 20%: returning to base only");
        // 0.01° of latitude at the equator, 1,105.7 m on WGS-84, at 20 m/s.
        assert_eq!(list[0].eta_s, 55);
    }

    fn armed(mut e: Entity, load: &[(&str, u32, bool)], expendable: bool) -> Entity {
        e.supplies = Some(Supplies {
            munitions: load
                .iter()
                .map(|(name, quantity, one_way)| Munition {
                    id: name.to_lowercase(),
                    name: (*name).into(),
                    quantity: *quantity,
                    capacity: 1,
                    per_engage: 1,
                    one_way: *one_way,
                    ..Default::default()
                })
                .collect(),
            rearm_until: None,
        });
        e.task_catalog.as_mut().unwrap().expendable = expendable;
        e
    }

    #[test]
    fn engage_fires_what_it_has_the_airframe_last_and_offers_the_cheap_first() {
        let hostile = track(false, Disposition::Hostile);
        let quad = armed(
            asset("quad", 0.02, true, LOOK, 90.0),
            &[("Drop", 0, false), ("One-way", 1, true)],
            true,
        );
        let wing = armed(
            asset("wing", 0.01, true, LOOK, 90.0),
            &[("Guided 20 kg", 1, false)],
            false,
        );
        let empty = armed(
            asset("empty", 0.0, true, LOOK, 90.0),
            &[("Rounds", 0, false)],
            false,
        );
        // Says nothing of what it carries: not judged on it.
        let other = asset("other", 0.03, true, LOOK, 90.0);
        assert_eq!(
            munition_for(&quad).map(|m| m.name.as_str()),
            Some("One-way")
        );
        assert_eq!(
            why_not(&empty, TaskType::Engage, Target::Track(&hostile)).as_deref(),
            Some("No munitions")
        );
        assert_eq!(
            why_not(&empty, TaskType::Investigate, Target::Track(&hostile)),
            None
        );
        let list = candidates(
            [&wing, &quad, &empty, &other],
            TaskType::Engage,
            Target::Track(&hostile),
            |_| false,
        );
        let ids: Vec<&str> = list.iter().map(|c| c.asset_id.as_str()).collect();
        assert_eq!(ids, ["quad", "wing", "other", "empty"]);
        assert!(list[0].one_way);
        assert_eq!(list[0].munition, "One-way");
        assert_eq!(
            (list[1].munition.as_str(), list[1].one_way),
            ("Guided 20 kg", false)
        );
        // Investigating isn't a risk: nearest first, whoever is cheap.
        let look = candidates(
            [&wing, &quad],
            TaskType::Investigate,
            Target::Track(&hostile),
            |_| false,
        );
        assert_eq!(look[0].asset_id, "wing");
        assert!(look[0].munition.is_empty());
    }

    #[test]
    fn nothing_is_sent_where_it_cant_get_back_from() {
        // 20 m/s for 500 s: 10 km of reach, home at the equator's origin.
        let mut a = asset(
            "a",
            0.0,
            true,
            &[TaskType::MoveTo, TaskType::ReturnToBase],
            90.0,
        );
        a.task_catalog.as_mut().unwrap().home = Some(LatLon::default());
        a.power_state.as_mut().unwrap().moving_runtime_s = 500.0;
        let at = |lat: f64| LatLon {
            lat_deg: lat,
            lon_deg: 0.0,
        };
        // 0.04° is 4.45 km: there and back is 8.9 km, inside the reach.
        let near = at(0.04);
        assert_eq!(why_not(&a, TaskType::MoveTo, Target::Point(&near)), None);
        let far = at(0.05);
        // With fuel limits off (for now, for development) reach is no limit.
        let refused = c2_route::settings::fuel_on_by_default().then_some("Can't get there and back (11.1 of 10.0 km)");
        assert_eq!(why_not(&a, TaskType::MoveTo, Target::Point(&far)).as_deref(), refused);
        // Going home is never refused for it.
        assert_eq!(why_not(&a, TaskType::ReturnToBase, Target::None), None);
        let r = reach(&a).unwrap();
        assert_eq!((r.metres, r.home), (10_000.0, (0.0, 0.0)));
    }

    #[test]
    fn being_turned_round_it_takes_only_hold_or_home() {
        let mut a = asset("a", 0.0, true, LOOK, 90.0);
        let later = now_ms() + 60_000;
        a.supplies = Some(Supplies {
            rearm_until: Some(prost_types::Timestamp {
                seconds: later / 1000,
                nanos: 0,
            }),
            ..Default::default()
        });
        let hostile = track(false, Disposition::Hostile);
        assert_eq!(
            why_not(&a, TaskType::Investigate, Target::Track(&hostile)).as_deref(),
            Some("Rearming")
        );
        assert_eq!(why_not(&a, TaskType::ReturnToBase, Target::None), None);
    }

    #[test]
    fn nothing_believed_ours_is_engaged_but_it_can_be_investigated() {
        let a = asset("a", 0.0, true, LOOK, 90.0);
        let friend = track(false, Disposition::AssumedFriendly);
        assert_eq!(
            why_not(&a, TaskType::Engage, Target::Track(&friend)).as_deref(),
            Some("Believed friendly")
        );
        assert_eq!(
            why_not(&a, TaskType::Investigate, Target::Track(&friend)),
            None
        );
        assert_eq!(
            why_not(&a, TaskType::Search, Target::None).as_deref(),
            Some("Can't search")
        );
    }
}
