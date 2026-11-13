//! Bids (FLEET_PLAN step 1): what an order would cost an asset, asked of the asset's own node, which plans the route
//! it would fly there from what it holds (`plans::plan_bid`), as an order's would be. A node that can't plan it (no
//! model, no position) prices it rough: a straight line at cruise in still air, from what the asset advertises.
//!
//! The asker's node (the decider) fans `PriceOrder` out to every candidate's home at once, waits up to the plan's
//! `bid_budget_s`, prices rough what didn't come, and scores each bid by the assign weights (`settings::assign_weights`):
//! lower is better.

use c2_route::settings::{self as table, AssignWeights, Effective, Value};

use crate::capable::{self, Target};
use crate::node::Node;
use crate::pb::{
    task_spec::Spec, Bid, Candidate, CreateTask, Entity, LatLon, MoveTo, PlanRequest, PriceOrder, Route, TaskSpec,
    TaskType,
};

/// Closer than this to where an order sends it, an asset is there already: nothing to fly.
const THERE_M: f64 = 50.0;

/// Where an order sends an asset to do it: a Move to's point, an orbit's centre, the track it investigates or engages,
/// the middle of the zone it searches, home. None for a Hold or a job: it does it where it is.
pub fn station(spec: &TaskSpec, asset: &Entity, aimed: Option<&Entity>) -> Option<LatLon> {
    let at = |p: (f64, f64)| LatLon { lat_deg: p.0, lon_deg: p.1 };
    match spec.spec.as_ref()? {
        Spec::MoveTo(m) => m.point.clone(),
        Spec::Orbit(o) => o.center.clone(),
        Spec::Investigate(_) | Spec::Engage(_) | Spec::Search(_) => aimed.and_then(capable::position).map(at),
        Spec::ReturnToBase(_) => asset.task_catalog.as_ref()?.home.clone(),
        Spec::Hold(_) | Spec::Job(_) => None,
    }
}

/// Percent of a full load the asset uses a second: hovering or loitering, and moving. From what it reports (its power
/// and the runtimes it has left); None where it says too little.
fn rates(asset: &Entity) -> Option<(f64, f64)> {
    let p = asset.power_state.as_ref()?;
    let still = (p.runtime_s > 0.0).then(|| p.percent_remaining / p.runtime_s)?;
    let moving = if p.moving_runtime_s > 0.0 { p.percent_remaining / p.moving_runtime_s } else { still };
    Some((still, moving))
}

/// How long it could stay at `at` with `left` percent and still get home with `reserve` percent: home at cruise from
/// its catalog, staying at its still rate. 0 where it can't stay at all or says too little to tell.
pub fn stay_s(asset: &Entity, at: Option<&LatLon>, left: f64, reserve: f64) -> f64 {
    let Some((still, moving)) = rates(asset) else { return 0.0 };
    let catalog = asset.task_catalog.clone().unwrap_or_default();
    let home_pct = match (at, catalog.home.as_ref()) {
        (Some(a), Some(h)) if catalog.cruise_mps > 0.0 => {
            capable::distance_m(a.lat_deg, a.lon_deg, h.lat_deg, h.lon_deg) / catalog.cruise_mps * moving
        }
        _ => 0.0,
    };
    ((left - reserve - home_pct) / still.max(1e-9)).max(0.0)
}

fn reserve(e: &Effective) -> f64 {
    match e.get("reserve_at_b") {
        Some(Value::Num(n)) if table::fuel_on(e) => *n,
        _ => 0.0,
    }
}

fn power(asset: &Entity) -> f64 {
    asset.power_state.as_ref().map_or(100.0, |p| p.percent_remaining)
}

/// A bid from what the asset advertises: a straight line to `at` at its cruise, in still air, using power at its
/// moving rate. Marked rough with `why`.
pub fn rough(asset: &Entity, at: Option<&LatLon>, e: &Effective, now_ms: i64, why: &str) -> Bid {
    let cruise = asset.task_catalog.as_ref().map_or(0.0, |c| c.cruise_mps);
    let metres = match (at, capable::position(asset)) {
        (Some(b), Some((lat, lon))) => capable::distance_m(lat, lon, b.lat_deg, b.lon_deg),
        _ => 0.0,
    };
    let time_s = if cruise > 0.0 { metres / cruise } else { 0.0 };
    let used = rates(asset).map_or(0.0, |(_, moving)| time_s * moving);
    let left = (power(asset) - used).max(0.0);
    Bid {
        asset_id: asset.entity_id.clone(),
        rough: true,
        why_rough: why.to_string(),
        on_station_ms: now_ms + (time_s * 1000.0) as i64,
        time_s,
        fuel_used: used,
        left_after: left,
        stay_s: stay_s(asset, at, left, reserve(e)),
        ..Default::default()
    }
}

/// A bid from a planned route to the station.
fn from_route(asset: &Entity, at: &LatLon, route: &Route, e: &Effective) -> Bid {
    let cost = route.cost.clone().unwrap_or_default();
    let end = route.points.last().and_then(|p| p.at.as_ref());
    let left = cost.reserve_at_b;
    Bid {
        asset_id: asset.entity_id.clone(),
        on_station_ms: end.map_or(0, |p| p.time_ms),
        time_s: cost.time_s,
        fuel_used: (power(asset) - left).max(0.0),
        left_after: left,
        stay_s: stay_s(asset, Some(at), left, reserve(e)),
        exposed_s: cost.exposed_s,
        binding: route.binding.iter().map(|b| b.setting.clone()).collect(),
        model: route.model_source.clone(),
        ..Default::default()
    }
}

/// What an order would cost one of this node's assets, from what it holds. Its refusal (from `why_not`, or the
/// planner's "No route …") is a bid with `refused` set, not an error; an error is only for an asset not held here.
pub async fn price(node: &Node, q: PriceOrder) -> Result<Bid, String> {
    let spec = q.spec.clone().unwrap_or_default();
    let t = crate::team_orders::type_of(&spec);
    let plan = crate::route::normalise(q.plan.clone());
    let now = Node::now_ms();
    let (asset, at, e, refused) = {
        let st = node.state.lock().await;
        let asset = st.store.get(&q.asset_id).ok_or("No such asset")?;
        let aimed = crate::team_orders::target_id(&spec).and_then(|id| st.store.get(id));
        let target = match (&aimed, crate::team_orders::point_of(&spec)) {
            (Some(a), _) if t == TaskType::Search => Target::Zone(a),
            (Some(a), _) => Target::Track(a),
            (None, Some(p)) => Target::Point(p),
            _ => Target::None,
        };
        // A track or zone not held here: the asker judged the target and says where it is; this node judges the
        // asset (its power, its rearming, its reach there and back) as for a move there.
        let named = crate::team_orders::target_id(&spec).is_some_and(|id| !id.is_empty());
        let refused = match (&aimed, &q.at) {
            (None, Some(p)) if named => capable::why_not(&asset, TaskType::MoveTo, Target::Point(p))
                .filter(|why| !why.starts_with("Can't move")),
            _ => capable::why_not(&asset, t, target),
        };
        let at = station(&spec, &asset, aimed.as_ref()).or_else(|| q.at.clone().filter(|_| named));
        let e = crate::route::effective(&plan, &st.presets, 0);
        (asset, at, e, refused)
    };
    let busy_with = node.state.lock().await.tasks.live_for(&q.asset_id).map(|t| t.task_id.clone()).unwrap_or_default();
    if let Some(why) = refused {
        return Ok(Bid { asset_id: q.asset_id, refused: why, busy_with, ..Default::default() });
    }
    let here = capable::position(&asset);
    let there = match (&at, here) {
        (Some(b), Some((lat, lon))) => capable::distance_m(lat, lon, b.lat_deg, b.lon_deg) < THERE_M,
        (None, _) => true,
        _ => false,
    };
    let mut bid = if there {
        // Nothing to fly: it does it where it is, from now.
        let left = power(&asset);
        let where_ = at.clone().or_else(|| here.map(|(lat, lon)| LatLon { lat_deg: lat, lon_deg: lon }));
        Bid {
            asset_id: q.asset_id.clone(),
            on_station_ms: now,
            left_after: left,
            stay_s: stay_s(&asset, where_.as_ref(), left, reserve(&e)),
            ..Default::default()
        }
    } else {
        let to = at.clone().expect("a station");
        let c = CreateTask {
            assignee_id: q.asset_id.clone(),
            spec: Some(TaskSpec { spec: Some(Spec::MoveTo(MoveTo { point: Some(to.clone()) })) }),
            plan: Some(plan),
            ..Default::default()
        };
        let full = matches!(e.get("bid_mode"), Some(Value::Text(m)) if m == "full");
        match crate::plans::plan_bid(node, &c, full).await {
            Some(Ok(route)) if route.cost.is_some() => from_route(&asset, &to, &route, &e),
            // Out of its budget, the direct line was kept: priced rough.
            Some(Ok(route)) => rough(&asset, Some(&to), &e, now, &route.note),
            Some(Err(why)) => Bid { asset_id: q.asset_id.clone(), refused: why, ..Default::default() },
            None => rough(&asset, Some(&to), &e, now, "No route planned here: no performance model or position"),
        }
    };
    bid.busy_with = busy_with;
    Ok(bid)
}

/// A bid's score by the weights, lower better: minutes to station, percent used, percent less than full left,
/// seconds exposed, and being taken off another order; less the expendable bonus for an Engage.
pub fn score(b: &Bid, w: &AssignWeights, expendable_engage: bool) -> f64 {
    let busy = if b.busy_with.is_empty() { 0.0 } else { w.busy };
    let bonus = if expendable_engage { w.expendable } else { 0.0 };
    w.time * b.time_s / 60.0 + w.fuel * b.fuel_used + w.left * (100.0 - b.left_after) + w.exposure * b.exposed_s + busy
        - bonus
}

/// Orders priced candidates: those that can take it first, then by score, a rough bid after a planned one at the
/// same score, then nearest. Those that can't keep `capable`'s order at the end.
pub fn rank(list: &mut [Candidate]) {
    let refused = |c: &Candidate| !c.why.is_empty() || c.bid.as_ref().is_none_or(|b| !b.refused.is_empty());
    let rough = |c: &Candidate| c.bid.as_ref().is_some_and(|b| b.rough);
    list.sort_by(|a, b| {
        refused(a)
            .cmp(&refused(b))
            .then_with(|| if refused(a) { std::cmp::Ordering::Equal } else { a.score.total_cmp(&b.score) })
            .then(rough(a).cmp(&rough(b)))
            .then(a.distance_m.total_cmp(&b.distance_m))
            .then(a.asset_id.cmp(&b.asset_id))
    });
}

/// The candidates for `w`, each priced by its own node (or here, rough, if its bid doesn't come within the budget),
/// scored and ranked. `candidates` is `capable::candidates`'s list; `homes` each one's home node, None for here.
pub async fn priced(
    node: &Node,
    mut candidates: Vec<Candidate>,
    homes: Vec<Option<String>>,
    spec: TaskSpec,
    plan: PlanRequest,
    assets: Vec<Entity>,
) -> Vec<Candidate> {
    let e = {
        let st = node.state.lock().await;
        crate::route::effective(&crate::route::normalise(Some(plan.clone())), &st.presets, 0)
    };
    let budget = match e.get("bid_budget_s") {
        Some(Value::Num(s)) => *s,
        _ => 10.0,
    };
    let weights = table::assign_weights(&e);
    let engage = crate::team_orders::type_of(&spec) == TaskType::Engage;
    let asks = candidates.iter().zip(homes).map(|(c, home)| {
        let at = assets.iter().find(|a| a.entity_id == c.asset_id).and_then(|asset| {
            let aimed = crate::team_orders::target_id(&spec).and_then(|id| assets.iter().find(|a| a.entity_id == id));
            station(&spec, asset, aimed)
        });
        let q = PriceOrder { asset_id: c.asset_id.clone(), spec: Some(spec.clone()), plan: Some(plan.clone()), at };
        let can = c.why.is_empty();
        async move {
            if !can {
                return None;
            }
            let ask = async {
                match home {
                    None => price(node, q).await,
                    Some(home) => node.price_remote(&home, q).await,
                }
            };
            match tokio::time::timeout(std::time::Duration::from_secs_f64(budget), ask).await {
                Ok(Ok(bid)) => Some(Ok(bid)),
                Ok(Err(why)) => Some(Err(why)),
                Err(_) => Some(Err(format!("No bid within {budget:.0} s"))),
            }
        }
    });
    let answers = futures_util::future::join_all(asks).await;
    let now = Node::now_ms();
    for (c, answer) in candidates.iter_mut().zip(answers) {
        let Some(answer) = answer else { continue };
        let bid = match answer {
            Ok(b) => b,
            Err(why) => {
                // Priced here from what this node holds of it.
                let Some(asset) = assets.iter().find(|a| a.entity_id == c.asset_id) else { continue };
                let aimed = crate::team_orders::target_id(&spec).and_then(|id| assets.iter().find(|a| a.entity_id == id));
                let at = station(&spec, asset, aimed);
                rough(asset, at.as_ref(), &e, now, &why)
            }
        };
        let expendable = engage && assets.iter().any(|a| a.entity_id == c.asset_id && a.task_catalog.as_ref().is_some_and(|k| k.expendable));
        c.score = if bid.refused.is_empty() { score(&bid, &weights, expendable) } else { 0.0 };
        if !bid.refused.is_empty() && c.why.is_empty() {
            c.why = bid.refused.clone();
        }
        c.bid = Some(bid);
    }
    rank(&mut candidates);
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Aliases, Location, Ontology, Position, PowerState, TaskCatalog, Template};

    fn asset(id: &str, lat: f64, pct: f64, runtime: f64, cruise: f64) -> Entity {
        Entity {
            entity_id: id.into(),
            ontology: Some(Ontology { template: Template::Asset as i32, ..Default::default() }),
            aliases: Some(Aliases { name: id.to_uppercase(), ..Default::default() }),
            location: Some(Location {
                position: Some(Position { lat_deg: lat, lon_deg: 0.0, ..Default::default() }),
                ..Default::default()
            }),
            task_catalog: Some(TaskCatalog {
                cruise_mps: cruise,
                home: Some(LatLon { lat_deg: 0.0, lon_deg: 0.0 }),
                ..Default::default()
            }),
            power_state: Some(PowerState {
                percent_remaining: pct,
                runtime_s: runtime,
                moving_runtime_s: runtime,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn settings() -> Effective {
        table::resolve(0, &[])
    }

    #[test]
    fn a_rough_bid_flies_a_straight_line_at_cruise_and_stays_what_is_left_less_the_way_home() {
        // 80% for 8,000 s: 0.01 %/s. 0.1° north of home at 20 m/s.
        let a = asset("a", 0.1, 80.0, 8_000.0, 20.0);
        let to = LatLon { lat_deg: 0.0, lon_deg: 0.0 };
        let b = rough(&a, Some(&to), &settings(), 1_000, "why");
        // 0.1° of latitude at the equator is 11,057 m: 553 s, 5.5%.
        assert!((b.time_s - 552.9).abs() < 1.0, "{}", b.time_s);
        assert!((b.fuel_used - 5.53).abs() < 0.05);
        assert!((b.left_after - 74.47).abs() < 0.05);
        assert_eq!(b.on_station_ms, 1_000 + (b.time_s * 1000.0) as i64);
        // At home: what is left less the reserve, at 0.01 %/s.
        let reserve = reserve(&settings());
        assert!((b.stay_s - (74.47 - reserve) / 0.01).abs() < 10.0, "{}", b.stay_s);
        assert!(b.rough);
    }

    #[test]
    fn the_score_weighs_time_fuel_what_is_left_exposure_and_being_busy() {
        let w = table::assign_weights(&settings());
        let b = Bid { time_s: 600.0, fuel_used: 10.0, left_after: 60.0, ..Default::default() };
        // Soonest: 1 a minute, 0.1 a percent used, 0.1 a percent less left.
        assert!((score(&b, &w, false) - (10.0 + 1.0 + 4.0)).abs() < 1e-9);
        let busy = Bid { busy_with: "TASK-1".into(), ..b.clone() };
        assert!((score(&busy, &w, false) - score(&b, &w, false) - w.busy).abs() < 1e-9);
        assert!((score(&b, &w, true) - score(&b, &w, false) + w.expendable).abs() < 1e-9);
        let mut cheapest = settings();
        cheapest.insert("assign_by", Value::Text("cheapest".into()));
        let c = table::assign_weights(&cheapest);
        assert!((score(&b, &c, false) - (2.0 + 10.0 + 4.0)).abs() < 1e-9);
    }

    #[test]
    fn ranked_by_score_rough_after_planned_and_refused_last() {
        let cand = |id: &str, score: f64, rough: bool, refused: &str, d: f64| Candidate {
            asset_id: id.into(),
            distance_m: d,
            score,
            bid: Some(Bid { rough, refused: refused.into(), ..Default::default() }),
            ..Default::default()
        };
        let mut list = vec![
            cand("far", 30.0, false, "", 9_000.0),
            cand("no", 0.0, false, "No route avoids R-12", 100.0),
            cand("roughly", 20.0, true, "", 500.0),
            cand("planned", 20.0, false, "", 800.0),
            cand("best", 10.0, false, "", 5_000.0),
        ];
        rank(&mut list);
        let ids: Vec<&str> = list.iter().map(|c| c.asset_id.as_str()).collect();
        assert_eq!(ids, ["best", "planned", "roughly", "far", "no"]);
    }

    #[test]
    fn where_each_order_sends_it() {
        let a = asset("a", 0.1, 80.0, 8_000.0, 20.0);
        let p = LatLon { lat_deg: 0.2, lon_deg: 0.3 };
        let mv = TaskSpec { spec: Some(Spec::MoveTo(MoveTo { point: Some(p.clone()) })) };
        assert_eq!(station(&mv, &a, None), Some(p));
        let rtb = TaskSpec { spec: Some(Spec::ReturnToBase(Default::default())) };
        assert_eq!(station(&rtb, &a, None), Some(LatLon { lat_deg: 0.0, lon_deg: 0.0 }));
        let track = asset("t", 0.5, 0.0, 0.0, 0.0);
        let look = TaskSpec { spec: Some(Spec::Investigate(Default::default())) };
        assert_eq!(station(&look, &a, Some(&track)), Some(LatLon { lat_deg: 0.5, lon_deg: 0.0 }));
        let hold = TaskSpec { spec: Some(Spec::Hold(Default::default())) };
        assert_eq!(station(&hold, &a, None), None);
    }
}
