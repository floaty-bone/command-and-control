//! What is wrong with an asset, fused to a few short lines (AGENT_PLAN step 1). The system runs itself,
//! so a healthy asset has no problems and the operator's panel stays quiet. Worked out by each node from
//! what it holds and served to its clients as the `problems` component; never published or replicated.

use crate::pb::{
    ConnectionStatus, Entity, HealthStatus, PowerType, Problem, ProblemLevel, Problems, Reading,
    TaskType,
};

/// Silence this long, short of the link timing out, is worth knowing about: a few missed reports.
pub const LATE_MS: i64 = 10_000;

/// The asset's problems at `now_ms`, warnings first. With the link down that is the only problem:
/// everything else is the last thing it said, and the thing to deal with is that nobody hears it.
pub fn of(e: &Entity, now_ms: i64) -> Problems {
    let heard_ms = e
        .provenance
        .as_ref()
        .and_then(|p| p.source_update_time.as_ref())
        .map(|t| t.physical_ms as i64)
        .unwrap_or_default();
    let health = e.health.clone().unwrap_or_default();
    if health.connection_status() == ConnectionStatus::Offline {
        return Problems {
            problems: vec![link(ProblemLevel::Warning, "No contact", heard_ms)],
        };
    }
    let mut problems = Vec::new();
    if now_ms - heard_ms >= LATE_MS {
        problems.push(link(ProblemLevel::Caution, "Link", heard_ms));
    }

    // Can't get home on what it has left: the one problem that says it will be lost.
    if let (Some(r), Some((lat, lon))) = (crate::capable::reach(e), crate::capable::position(e)) {
        let home = crate::capable::distance_m(lat, lon, r.home.0, r.home.1);
        if home > r.metres && !crate::capable::rearming(e, now_ms) {
            problems.push(problem(
                "endurance",
                ProblemLevel::Warning,
                "Endurance",
                format!(
                    "Home {:.1} km, reach {:.1} km",
                    home / 1000.0,
                    r.metres / 1000.0
                ),
            ));
        }
    }
    let mut power_flagged = false;
    for c in &health.components {
        let level = match c.health() {
            HealthStatus::Warn => ProblemLevel::Caution,
            HealthStatus::Fail | HealthStatus::Offline => ProblemLevel::Warning,
            _ => continue,
        };
        // The link is this node's to judge, above.
        if c.id == "datalink" {
            continue;
        }
        let mut detail = c.message.clone();
        // Low power is the one an operator acts on by how long is left.
        if c.id == "battery" {
            power_flagged = true;
            if let Some(p) = &e.power_state {
                detail = format!("{detail} · {} left", runtime(p.runtime_s));
            }
        }
        problems.push(problem(&c.id, level, &c.name, detail));
    }

    for r in e.telemetry.iter().flat_map(|t| &t.readings) {
        let Some(level) = band(r) else { continue };
        // A low pack's voltage or a low tank's quantity is the power problem already said above.
        if power_flagged && (r.group == "Battery" || r.group == "Fuel") {
            continue;
        }
        let digits = if r.value.abs() < 10.0 { 1 } else { 0 };
        let value = format!("{:.*}", digits, r.value).replace('-', "−");
        let detail = if r.unit.is_empty() {
            value
        } else {
            format!("{value} {}", r.unit)
        };
        problems.push(problem(
            &r.id,
            level,
            &format!("{} {}", r.group, r.name),
            detail,
        ));
    }
    problems.extend(munitions(e, now_ms));
    // Stable: within a level, the order they were found in.
    problems.sort_by_key(|p| p.level() != ProblemLevel::Warning);
    Problems { problems }
}

/// Running out of what it fires, for an asset that engages: none left, or one engagement left of a load that
/// had more. Not while it is being rearmed, and not while a one-way attack remains (that is a choice, not a
/// problem).
fn munitions(e: &Entity, now_ms: i64) -> Option<Problem> {
    let supplies = e.supplies.as_ref()?;
    if !crate::capable::in_catalog(e, TaskType::Engage) || crate::capable::rearming(e, now_ms) {
        return None;
    }
    let engagements = |n: u32, m: &crate::pb::Munition| n / m.per_engage.max(1);
    let fire = || supplies.munitions.iter().filter(|m| !m.one_way);
    let left: u32 = fire().map(|m| engagements(m.quantity, m)).sum();
    let full: u32 = fire().map(|m| engagements(m.capacity, m)).sum();
    let one_way = supplies
        .munitions
        .iter()
        .any(|m| m.one_way && m.quantity >= m.per_engage.max(1));
    let detail = match left {
        _ if one_way => return None,
        0 => "None left".to_string(),
        1 if full > 1 => "1 engagement left".to_string(),
        _ => return None,
    };
    Some(problem(
        "munitions",
        ProblemLevel::Caution,
        "Munitions",
        detail,
    ))
}

/// The asset's power, as an operator calls it.
pub fn power_label(e: &Entity) -> &'static str {
    match e.power_state.as_ref().map(|p| p.r#type()) {
        Some(PowerType::Fuel) => "Fuel",
        _ => "Battery",
    }
}

fn link(level: ProblemLevel, what: &str, heard_ms: i64) -> Problem {
    Problem {
        id: "link".into(),
        level: level as i32,
        what: what.into(),
        detail: "Last heard".into(),
        since_ms: heard_ms,
    }
}

/// Lightning this close is a warning (WEATHER_PLAN.md step 4): 10 nautical miles, as flight rules keep from a storm.
pub const LIGHTNING_M: f64 = 18_520.0;
/// A strike counts this long after its cell's five minutes.
const LIGHTNING_MS: i64 = 15 * 60_000;
/// A pilot's report counts this close to where it was made.
const PIREP_M: f64 = 20_000.0;

/// The weather where the asset is (WEATHER_PLAN.md step 4): inside a hazard's volume while it is in force (a
/// SIGMET's area at its levels; a PIREP of moderate or worse within 20 km and its layer), and lightning within 10
/// nmi in the last 15 minutes. Thunderstorms, ash, cyclones and anything severe are warnings; the rest cautions.
/// The route ahead is item 15's.
pub fn weather<'a>(e: &Entity, items: impl Iterator<Item = &'a Entity>, now_ms: i64) -> Vec<Problem> {
    let Some(p) = e.location.as_ref().and_then(|l| l.position.as_ref()) else {
        return Vec::new();
    };
    // Hazards are given above sea level: the position is HAE.
    let (lat, lon, alt) = (p.lat_deg, p.lon_deg, crate::heights::msl(p));
    let mut out = Vec::new();
    let mut nearest_flash: Option<(f64, i64)> = None;
    for item in items {
        let Some(f) = &item.feature else { continue };
        let Some(q) = item.location.as_ref().and_then(|l| l.position.as_ref()) else { continue };
        if f.kind == "flash" {
            let at = f.observed_time.as_ref().map_or(0, crate::sources::ms);
            let d = crate::capable::distance_m(lat, lon, q.lat_deg, q.lon_deg);
            if d <= LIGHTNING_M && now_ms - at <= LIGHTNING_MS && nearest_flash.is_none_or(|(n, _)| d < n) {
                nearest_flash = Some((d, at));
            }
            continue;
        }
        let Some(h) = &f.hazard else { continue };
        let from = h.valid_from.as_ref().map_or(i64::MIN, crate::sources::ms);
        let to = h.valid_to.as_ref().map_or(i64::MAX, crate::sources::ms);
        if now_ms < from || now_ms >= to || alt < h.base_m || (h.top_m > 0.0 && alt > h.top_m) {
            continue;
        }
        let here = if h.area.len() >= 3 {
            inside(&h.area, lat, lon)
        } else {
            crate::capable::distance_m(lat, lon, q.lat_deg, q.lon_deg) <= PIREP_M
        };
        if !here {
            continue;
        }
        let loud = matches!(h.kind.as_str(), "TS" | "CONVECTIVE" | "VA" | "TC") || h.severity.contains("SEV");
        let level = if loud { ProblemLevel::Warning } else { ProblemLevel::Caution };
        let fl = |m: f64| format!("FL{:03.0}", m / 0.3048 / 100.0);
        let levels = match (h.base_m > 0.0, h.top_m > 0.0) {
            (false, true) => format!("SFC–{}", fl(h.top_m)),
            (true, true) => format!("{}–{}", fl(h.base_m), fl(h.top_m)),
            _ => String::new(),
        };
        let mins = (to - now_ms) / 60_000;
        let until = if to == i64::MAX { String::new() } else if mins < 60 { format!("{mins} min more") } else { format!("{} h more", mins / 60) };
        let detail = [levels, until].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let severity = if h.severity.is_empty() || h.severity.len() > 8 || h.severity.chars().all(|c| c.is_ascii_digit()) { String::new() } else { format!("{} ", h.severity) };
        out.push(problem(&format!("wx-{}", item.entity_id), level, &format!("In {} {severity}{}", h.product, h.kind), detail));
    }
    if let Some((d, at)) = nearest_flash {
        let nmi = d / 1852.0;
        out.push(problem("lightning", ProblemLevel::Warning, "Lightning", format!("{nmi:.0} nmi away, {} min ago", ((now_ms - at) / 60_000).max(0))));
    }
    // Warnings first, then the rest as found; one line each.
    out.sort_by_key(|p| -(p.level));
    out.dedup_by(|a, b| a.what == b.what);
    out
}

/// Even-odd: whether a point is inside a ring.
fn inside(ring: &[crate::pb::LatLon], lat: f64, lon: f64) -> bool {
    let mut hit = false;
    let mut j = ring.len() - 1;
    for i in 0..ring.len() {
        let (a, b) = (&ring[i], &ring[j]);
        if (a.lat_deg > lat) != (b.lat_deg > lat)
            && lon < (b.lon_deg - a.lon_deg) * (lat - a.lat_deg) / (b.lat_deg - a.lat_deg) + a.lon_deg
        {
            hit = !hit;
        }
        j = i;
    }
    hit
}

/// The asset's agent can't think, so its job is held (NODE_AGENT_PLAN step 5). The asset itself is fine: a caution.
pub fn thinking_down() -> Problem {
    problem(
        "agent",
        ProblemLevel::Caution,
        "Agent",
        "Model not answering: holding".into(),
    )
}

/// Its Mode 3/A code is also another asset's (IDENTITY_PLAN step 1): allowed, since codes are set by hand, but
/// two of ours answering alike can't be told apart by anyone asking.
pub fn shared_code(code: u32, other: &str) -> Problem {
    problem(
        "code",
        ProblemLevel::Caution,
        "Code",
        format!("{code:04} also on {other}"),
    )
}

/// In an emergency, by its squawk or declared (IDENTITY_PLAN step 4): first on its problem line.
pub fn emergency(e: &crate::identity::Emergency) -> Problem {
    let detail = match e.code {
        Some(c) => format!("Squawking {}", crate::identity::squawk(c)),
        None if e.declared => "Declared".into(),
        None => "Reported".into(),
    };
    problem("emergency", ProblemLevel::Warning, "Emergency", detail)
}

/// Its reach not fully held by a versioned source (CRITICAL_DATA_PLAN.md step 5): "Terrain heights 82% of reach held".
pub fn reach_short(name: &str, held: u32, wanted: u32) -> Problem {
    let pct = 100 * u64::from(held) / u64::from(wanted.max(1));
    problem("reach-data", ProblemLevel::Caution, "Data", format!("{name} {pct}% of reach held"))
}

fn problem(id: &str, level: ProblemLevel, what: &str, detail: String) -> Problem {
    Problem {
        id: id.into(),
        level: level as i32,
        what: what.into(),
        detail,
        since_ms: 0,
    }
}

/// How far past its limits a reading is, if at all.
fn band(r: &Reading) -> Option<ProblemLevel> {
    let past = |above: Option<f64>, below: Option<f64>| {
        above.is_some_and(|a| r.value > a) || below.is_some_and(|b| r.value < b)
    };
    if past(r.warning_above, r.warning_below) {
        Some(ProblemLevel::Warning)
    } else if past(r.caution_above, r.caution_below) {
        Some(ProblemLevel::Caution)
    } else {
        None
    }
}

/// "1 h 08 min", "42 min": how an operator says how long is left.
pub fn runtime(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round().max(0.0) as u64;
    if minutes >= 60 {
        format!("{} h {:02} min", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{ComponentHealth, Health, Hlc, PowerState, Provenance, Telemetry};

    fn asset(heard_ms: u64) -> Entity {
        Entity {
            entity_id: "a1".into(),
            provenance: Some(Provenance {
                source_update_time: Some(Hlc {
                    physical_ms: heard_ms,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            health: Some(Health {
                connection_status: ConnectionStatus::Online as i32,
                components: vec![ComponentHealth {
                    id: "battery".into(),
                    name: "Battery".into(),
                    health: HealthStatus::Healthy as i32,
                    message: String::new(),
                }],
                ..Default::default()
            }),
            power_state: Some(PowerState {
                percent_remaining: 80.0,
                runtime_s: 3000.0,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_sigmet_round_it_at_its_level_and_lightning_near_it_are_problems() {
        use crate::pb::{Feature, LatLon, Location, Position, WxHazard};
        use crate::sources::timestamp;
        let now = 1_793_890_000_000;
        let at = |lat: f64, lon: f64, alt: f64| Some(Location { position: Some(Position { lat_deg: lat, lon_deg: lon, alt_hae_m: alt }), ..Default::default() });
        let mut a = asset(now as u64);
        a.location = at(31.0, -8.0, 3_000.0);
        let square = vec![LatLon { lat_deg: 30.0, lon_deg: -9.0 }, LatLon { lat_deg: 30.0, lon_deg: -7.0 }, LatLon { lat_deg: 32.0, lon_deg: -7.0 }, LatLon { lat_deg: 32.0, lon_deg: -9.0 }];
        let hazard = |kind: &str, base: f64, top: f64, to: i64| Entity {
            entity_id: format!("sigmet.{kind}"),
            location: at(31.0, -8.0, 0.0),
            feature: Some(Feature {
                hazard: Some(WxHazard { kind: kind.into(), base_m: base, top_m: top, valid_from: Some(timestamp(now - 1)), valid_to: Some(timestamp(to)), area: square.clone(), product: "SIGMET".into(), ..Default::default() }),
                ..Default::default()
            }),
            ..Default::default()
        };
        let flash = |lat: f64, ago_ms: i64| Entity {
            entity_id: format!("glm.{lat}"),
            location: at(lat, -8.0, 0.0),
            feature: Some(Feature { kind: "flash".into(), observed_time: Some(timestamp(now - ago_ms)), ..Default::default() }),
            ..Default::default()
        };
        let items = [
            hazard("TS", 0.0, 9_000.0, now + 3_600_000),
            // Above it: not where it is.
            hazard("TURB", 6_000.0, 9_000.0, now + 3_600_000),
            // Over.
            hazard("ICE", 0.0, 9_000.0, now - 1),
            flash(31.1, 4 * 60_000),
            // 30 km off.
            flash(31.27, 60_000),
            // Too old.
            flash(31.0, 40 * 60_000),
        ];
        let p = weather(&a, items.iter(), now);
        let whats: Vec<&str> = p.iter().map(|x| x.what.as_str()).collect();
        assert_eq!(whats, ["In SIGMET TS", "Lightning"], "{p:?}");
        assert_eq!(p[0].detail, "SFC–FL295 · 1 h more");
        assert_eq!(p[1].detail, "6 nmi away, 4 min ago");
        assert!(p.iter().all(|x| x.level == ProblemLevel::Warning as i32));
        // Outside the area: nothing.
        a.location = at(35.0, -8.0, 3_000.0);
        assert!(weather(&a, items[..3].iter(), now).is_empty());
    }

    fn reading(group: &str, value: f64, warning_below: Option<f64>) -> Reading {
        Reading {
            id: format!("{group}-v"),
            group: group.into(),
            name: "Voltage".into(),
            value,
            unit: "V".into(),
            warning_below,
            ..Default::default()
        }
    }

    #[test]
    fn a_healthy_asset_heard_just_now_has_none() {
        assert!(of(&asset(100_000), 101_000).problems.is_empty());
    }

    #[test]
    fn a_few_missed_reports_are_a_caution_and_silence_is_the_only_problem() {
        let late = of(&asset(100_000), 100_000 + LATE_MS);
        assert_eq!(late.problems.len(), 1);
        assert_eq!(late.problems[0].level(), ProblemLevel::Caution);
        assert_eq!(late.problems[0].since_ms, 100_000);

        let mut quiet = asset(100_000);
        let health = quiet.health.as_mut().unwrap();
        health.set_connection_status(ConnectionStatus::Offline);
        health.components[0].set_health(HealthStatus::Fail);
        let only = of(&quiet, 200_000);
        assert_eq!(only.problems.len(), 1);
        assert_eq!(only.problems[0].what, "No contact");
        assert_eq!(only.problems[0].level(), ProblemLevel::Warning);
    }

    #[test]
    fn low_power_says_how_long_is_left_and_isnt_said_twice() {
        let mut low = asset(100_000);
        let c = &mut low.health.as_mut().unwrap().components[0];
        c.set_health(HealthStatus::Warn);
        c.message = "Low: 21%".into();
        low.telemetry = Some(Telemetry {
            readings: vec![
                reading("Battery", 21.0, Some(22.0)),
                reading("Engine", 1.0, Some(2.0)),
            ],
            ..Default::default()
        });
        let p = of(&low, 100_500).problems;
        // The engine's warning first, then the battery, and not the pack's voltage again.
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].what, "Engine Voltage");
        assert_eq!(p[0].detail, "1.0 V");
        assert_eq!(p[1].detail, "Low: 21% · 50 min left");
    }

    #[test]
    fn running_out_of_munitions_but_not_a_full_load_of_one_nor_a_one_way_left() {
        use crate::pb::{Munition, Supplies, TaskCatalog};
        let with = |quantity: u32, capacity: u32, per_engage: u32, one_way: Option<u32>| {
            let mut a = asset(100_000);
            a.task_catalog = Some(TaskCatalog {
                task_types: vec![TaskType::Engage as i32],
                ..Default::default()
            });
            let mut munitions = vec![Munition {
                name: "Rounds".into(),
                quantity,
                capacity,
                per_engage,
                ..Default::default()
            }];
            if let Some(q) = one_way {
                munitions.push(Munition {
                    name: "One-way".into(),
                    quantity: q,
                    capacity: 1,
                    per_engage: 1,
                    one_way: true,
                    ..Default::default()
                });
            }
            a.supplies = Some(Supplies {
                munitions,
                rearm_until: None,
            });
            of(&a, 100_500).problems
        };
        assert_eq!(with(20, 200, 20, None)[0].detail, "1 engagement left");
        assert_eq!(with(0, 1, 1, None)[0].detail, "None left");
        assert!(with(1, 1, 1, None).is_empty(), "a full load of one strike");
        assert!(
            with(0, 1, 1, Some(1)).is_empty(),
            "the one-way is still there"
        );
        assert_eq!(with(0, 1, 1, Some(0))[0].what, "Munitions");
    }

    #[test]
    fn too_far_from_home_to_get_back_is_a_warning() {
        use crate::pb::{LatLon, Location, Position, TaskCatalog};
        let mut a = asset(100_000);
        a.task_catalog = Some(TaskCatalog {
            cruise_mps: 10.0,
            home: Some(LatLon::default()),
            ..Default::default()
        });
        a.power_state.as_mut().unwrap().moving_runtime_s = 500.0;
        let at = |lat: f64| Location {
            position: Some(Position {
                lat_deg: lat,
                ..Default::default()
            }),
            ..Default::default()
        };
        a.location = Some(at(0.04));
        assert!(
            of(&a, 100_500).problems.is_empty(),
            "4.5 km out on 5 km of reach"
        );
        a.location = Some(at(0.05));
        let p = of(&a, 100_500).problems;
        assert_eq!(
            (p[0].what.as_str(), p[0].detail.as_str()),
            // 0.05° of latitude at the equator: 5,529 m on WGS-84.
            ("Endurance", "Home 5.5 km, reach 5.0 km")
        );
        assert_eq!(p[0].level(), ProblemLevel::Warning);
    }

    #[test]
    fn runtime_reads_as_an_operator_says_it() {
        assert_eq!(runtime(42.0 * 60.0), "42 min");
        assert_eq!(runtime(68.0 * 60.0), "1 h 08 min");
    }
}
