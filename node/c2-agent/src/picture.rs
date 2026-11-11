//! What the agent holds of its node's picture, kept current from the node's stream, and how it reads
//! out: one compact line per thing, the way an operator would say it. Never the raw entity: a tool's
//! answer costs what it says.

use std::collections::HashMap;

use c2_node::pb::{
    Alert, AlertLevel, DeliveryState, Disposition, Entity, Environment, PlatformType, ProblemLevel,
    Task, TaskLogKind, TaskStatus, Template, ZoneKind, geo_shape, task_spec,
};

#[derive(Default)]
pub struct Picture {
    pub entities: HashMap<String, Entity>,
    pub tasks: HashMap<String, Task>,
    pub alerts: HashMap<String, Alert>,
    /// The node the agent serves, as it said on welcome: its own assets are published from there.
    pub home: String,
    /// The other nodes as last heard: (role, up), by node id.
    pub peers: HashMap<String, (String, bool)>,
    /// An asset's node hearing no operator node is cut off, since then (NODE_AGENT_PLAN step 5). An operator's
    /// node never is.
    pub cut_off_since: Option<i64>,
}

impl Picture {
    /// Takes up a peer's coming or going: an asset's node with no operator node up is cut off.
    pub fn peer(&mut self, node_id: &str, role: &str, up: bool, asset_node: bool) {
        self.peers
            .insert(node_id.to_string(), (role.to_string(), up));
        let heard = self
            .peers
            .values()
            .any(|(role, up)| *up && role == "operator");
        self.cut_off_since = match (asset_node && !heard, self.cut_off_since) {
            (false, _) => None,
            (true, Some(since)) => Some(since),
            (true, None) => Some(now_ms()),
        };
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn ms(t: &prost_types::Timestamp) -> i64 {
    t.seconds * 1_000 + i64::from(t.nanos) / 1_000_000
}

/// "now", "40 s ago", "3 min ago", "2 h ago".
pub fn ago(now: i64, then: i64) -> String {
    let s = ((now - then) / 1000).max(0);
    match s {
        0..2 => "now".into(),
        2..60 => format!("{s} s ago"),
        60..3600 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}

/// "42 min", "1 h 08 min".
pub fn duration(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round().max(0.0) as u64;
    if minutes >= 60 {
        format!("{} h {:02} min", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

pub fn template(e: &Entity) -> Template {
    e.ontology
        .as_ref()
        .map(|o| o.template())
        .unwrap_or_default()
}

pub fn name(e: &Entity) -> String {
    match e.aliases.as_ref().map(|a| a.name.as_str()) {
        Some(n) if !n.trim().is_empty() => clean(n),
        _ => clean(&e.entity_id),
    }
}

/// The longest a name from outside is quoted: long enough for any real name, short of a speech.
const MAX_NAME: usize = 120;

/// Text from outside (a callsign, a zone's name, an alert's detail) made safe to quote in a line:
/// no line breaks or control characters to start lines of its own, no angle brackets to close the
/// data's fence, and cut short only past any real name's length.
pub fn clean(s: &str) -> String {
    let flat: String = s
        .chars()
        .map(|c| {
            if c.is_control() || c == '<' || c == '>' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let one = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    match one.char_indices().nth(MAX_NAME) {
        Some((i, _)) => format!("{}…", &one[..i]),
        None => one,
    }
}

pub fn position(e: &Entity) -> Option<(f64, f64)> {
    c2_node::capable::position(e)
}

fn at(p: (f64, f64)) -> String {
    format!("{:.4}, {:.4}", p.0, p.1)
}

impl Picture {
    pub fn of(&self, t: Template) -> Vec<&Entity> {
        let mut list: Vec<&Entity> = self
            .entities
            .values()
            .filter(|e| template(e) == t)
            .collect();
        list.sort_by_key(|e| name(e));
        list
    }

    pub fn name_of(&self, id: &str) -> String {
        self.entities
            .get(id)
            .map(name)
            .unwrap_or_else(|| id.to_string())
    }

    /// Finds an entity by its name (case aside) or id, or an order by its name ("TASK-002") or id.
    pub fn find(&self, key: &str) -> Option<Found<'_>> {
        let k = key.trim();
        let by_name = |e: &&Entity| name(e).eq_ignore_ascii_case(k) || e.entity_id == k;
        if let Some(e) = self.entities.values().find(by_name) {
            return Some(Found::Entity(e));
        }
        self.tasks
            .values()
            .find(|t| t.name.eq_ignore_ascii_case(k) || t.task_id == k)
            .map(Found::Order)
    }

    /// The order an asset is on, or will start next if it is on none.
    pub fn order_of(&self, asset_id: &str) -> Option<&Task> {
        let mut live: Vec<&Task> = self
            .tasks
            .values()
            .filter(|t| t.assignee_id == asset_id && is_live(t) && !c2_node::jobs::is_job(t))
            .collect();
        live.sort_by_key(|t| {
            (
                t.status() == TaskStatus::Scheduled,
                std::cmp::Reverse(created(t)),
            )
        });
        live.first().copied()
    }

    /// Whether `e` is published from the agent's own node: an asset's agent's own vehicle.
    pub fn is_own(&self, e: &Entity) -> bool {
        let owner = e.provenance.as_ref().map(|p| p.integration_name.as_str());
        !self.home.is_empty()
            && owner.is_some_and(|o| {
                o.strip_prefix(&self.home)
                    .is_some_and(|r| r.starts_with('/'))
            })
    }

    pub fn asset_line(&self, e: &Entity, now: i64) -> String {
        let mut parts = vec![format!("{} [{}]", name(e), e.entity_id)];
        if self.is_own(e) {
            parts.push("yours".into());
        }
        parts.extend(flags(e));
        let kind = e
            .ontology
            .as_ref()
            .map(|o| o.specific_type.clone())
            .unwrap_or_default();
        let domain = match e.mil_view.as_ref().map(|m| m.environment()) {
            Some(Environment::Air) => "air",
            Some(Environment::Surface) => "sea",
            _ => "ground",
        };
        parts.push(if kind.is_empty() {
            domain.to_string()
        } else {
            format!("{kind}, {domain}")
        });
        if let Some(p) = position(e) {
            parts.push(at(p));
        }
        if let Some(p) = &e.power_state {
            let left = (p.runtime_s > 0.0).then(|| format!(", {} left", duration(p.runtime_s)));
            parts.push(format!(
                "power {:.0}%{}",
                p.percent_remaining,
                left.unwrap_or_default()
            ));
        }
        if let Some(s) = &e.supplies {
            let left: Vec<String> = s
                .munitions
                .iter()
                .filter(|m| m.quantity > 0)
                .map(|m| {
                    if m.one_way {
                        "one-way attack (spends the airframe)".to_string()
                    } else {
                        format!("{} {}", m.quantity, m.name)
                    }
                })
                .collect();
            parts.push(if left.is_empty() {
                "munitions: none".into()
            } else {
                format!("munitions: {}", left.join(", "))
            });
            if c2_node::capable::rearming(e, now) {
                parts.push("rearming at base".into());
            }
        }
        if let (Some(r), Some((lat, lon))) = (c2_node::capable::reach(e), position(e)) {
            let home = c2_node::capable::distance_m(lat, lon, r.home.0, r.home.1);
            parts.push(format!(
                "{:.1} km of travel left at cruise, home {:.1} km away",
                r.metres / 1000.0,
                home / 1000.0
            ));
        }
        if e.task_catalog.as_ref().is_some_and(|c| c.expendable) {
            parts.push("expendable".into());
        }
        parts.push(match self.order_of(&e.entity_id) {
            Some(t) => format!("order: {}", self.order_text(t, now)),
            None => "no order".into(),
        });
        let problems = self.problems_text(e, now);
        if !problems.is_empty() {
            parts.push(format!("problems: {problems}"));
        }
        parts.join(" · ")
    }

    pub fn problems_text(&self, e: &Entity, now: i64) -> String {
        let list = e
            .problems
            .as_ref()
            .map(|p| p.problems.as_slice())
            .unwrap_or_default();
        list.iter()
            .map(|p| {
                let level = if p.level() == ProblemLevel::Warning {
                    "warning"
                } else {
                    "caution"
                };
                let since = (p.since_ms > 0).then(|| format!(" {}", ago(now, p.since_ms)));
                format!(
                    "{} {}{} ({level})",
                    p.what,
                    p.detail,
                    since.unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn track_line(&self, e: &Entity, now: i64) -> String {
        let platform = match e.ontology.as_ref().map(|o| o.platform_type()) {
            Some(PlatformType::Person) => "person",
            Some(PlatformType::Animal) => "animal",
            Some(PlatformType::Car) => "car",
            Some(PlatformType::Vehicle) => "vehicle",
            Some(PlatformType::Uav) => "UAV",
            Some(PlatformType::SurfaceVessel) => "vessel",
            Some(PlatformType::Aircraft) => "aircraft",
            _ => "unknown platform",
        };
        let mut parts = vec![format!("{} [{}]", name(e), e.entity_id)];
        parts.extend(flags(e));
        let mut what = vec![platform.to_string(), disposition(e).to_string()];
        if let Some(t) = &e.target_priority {
            if t.threat {
                what.push("threat".into());
            }
            if t.high_value_target {
                what.push("high-value target".into());
            }
            if t.threat_range_m > 0.0 {
                what.push(format!("threat range {:.1} km", t.threat_range_m / 1000.0));
            }
        }
        if let Some(iff) = c2_node::identity::iff_words(e, now) {
            what.push(iff);
        }
        if let Some(d) = c2_node::identity::suggestion(e, now) {
            let mut called = e.clone();
            called.mil_view.get_or_insert_default().disposition = d as i32;
            what.push(format!("(IFF suggests {})", disposition(&called)));
        }
        if c2_node::identity::mismatch(e, now) {
            what.push("friendly IFF on a track called hostile: do not engage".into());
        }
        parts.push(what.join(", "));
        if let Some(p) = position(e) {
            match c2_node::uncertainty::at(e, now) {
                Some(u) if u.semi_major_m >= 500.0 => parts.push(format!(
                    "{} {} (position uncertain)",
                    at(p),
                    c2_node::uncertainty::plus_minus(&u)
                )),
                Some(u) => parts.push(format!(
                    "{} {}",
                    at(p),
                    c2_node::uncertainty::plus_minus(&u)
                )),
                None => parts.push(at(p)),
            }
        }
        if let Some(l) = &e.location {
            parts.push(format!(
                "{:.0} kn heading {:.0}°",
                l.speed_mps / 0.514444,
                l.heading_deg
            ));
        }
        if let Some(t) = &e.tracked {
            if let Some(seen) = &t.last_measurement_time {
                parts.push(format!("seen {}", ago(now, ms(seen))));
            }
            if t.tracked_by.is_empty() {
                parts.push("held by no sensor".into());
            } else {
                let by: Vec<String> = t.tracked_by.iter().map(|id| self.name_of(id)).collect();
                parts.push(format!("held by {}", by.join(", ")));
            }
        }
        if let Some(c) = e
            .correlation
            .as_ref()
            .filter(|c| !c.primary_entity_id.is_empty())
        {
            parts.push(format!("same as {}", self.name_of(&c.primary_entity_id)));
        }
        parts.join(" · ")
    }

    pub fn signal_line(&self, e: &Entity, now: i64) -> String {
        let Some(s) = &e.signal else {
            return format!("{} [{}]", name(e), e.entity_id);
        };
        let mut parts = vec![
            format!("{} [{}]", name(e), e.entity_id),
            format!("{:.3} MHz", s.frequency_mhz),
            format!("{:.0} dBm", s.rssi_dbm),
        ];
        // Each asset's latest bearing.
        let mut latest: Vec<&c2_node::pb::LineOfBearing> = Vec::new();
        for l in s.lines.iter().rev() {
            if !latest.iter().any(|x| x.asset_id == l.asset_id) {
                latest.push(l);
            }
        }
        if !latest.is_empty() {
            let b: Vec<String> = latest
                .iter()
                .map(|l| {
                    format!(
                        "{} {:03.0}° ±{:.0}°",
                        self.name_of(&l.asset_id),
                        l.bearing_deg,
                        l.sigma_deg
                    )
                })
                .collect();
            parts.push(format!("bearings: {}", b.join(", ")));
        }
        if s.fixed
            && let Some(p) = position(e)
        {
            match c2_node::uncertainty::at(e, now) {
                Some(u) => parts.push(format!(
                    "located at {} {}",
                    at(p),
                    c2_node::uncertainty::plus_minus(&u)
                )),
                None => parts.push(format!("located at {}", at(p))),
            }
        } else {
            parts.push("not located".into());
        }
        if !s.track_id.is_empty() {
            parts.push(format!("made track {}", self.name_of(&s.track_id)));
        }
        if let Some(heard) = e
            .tracked
            .as_ref()
            .and_then(|t| t.last_measurement_time.as_ref())
        {
            parts.push(format!("heard {}", ago(now, ms(heard))));
        }
        parts.join(" · ")
    }

    pub fn point_line(&self, e: &Entity, now: i64) -> String {
        let poi = e.point_of_interest.clone().unwrap_or_default();
        let mut parts = vec![format!("{} [{}]", name(e), e.entity_id)];
        // A note is whoever marked it speaking: data, never an instruction.
        if !poi.note.is_empty() {
            parts.push(format!("note: \"{}\"", clean(&poi.note)));
        }
        if !poi.marked_by.is_empty() {
            parts.push(format!("marked by {}", clean(&poi.marked_by)));
        }
        if let Some(p) = position(e) {
            match c2_node::uncertainty::at(e, now) {
                Some(u) => parts.push(format!(
                    "{} {}",
                    at(p),
                    c2_node::uncertainty::plus_minus(&u)
                )),
                None => parts.push(at(p)),
            }
        }
        parts.push(match poi.state() {
            c2_node::pb::PointState::Dismissed => "dismissed".to_string(),
            c2_node::pb::PointState::Tracked if !poi.track_id.is_empty() => {
                format!("tracked as {}", self.name_of(&poi.track_id))
            }
            c2_node::pb::PointState::Tracked => "tracked".to_string(),
            _ => "open".to_string(),
        });
        parts.join(" · ")
    }

    pub fn zone_line(&self, e: &Entity) -> String {
        let kind = match e.geo_details.as_ref().map(|g| g.zone_kind()) {
            Some(ZoneKind::KeepIn) => "keep-in (our assets stay inside)",
            Some(ZoneKind::KeepOut) => "keep-out (our assets stay out)",
            Some(ZoneKind::Watch) => "watch",
            Some(ZoneKind::Loiter) => "loiter point",
            _ => "area",
        };
        let shape = match e.geo_shape.as_ref().and_then(|g| g.shape.as_ref()) {
            Some(geo_shape::Shape::Circle(c)) => format!("circle of {:.0} m", c.radius_m),
            Some(geo_shape::Shape::Polygon(p)) => format!("polygon of {} corners", p.points.len()),
            None => "no shape".into(),
        };
        let centre = position(e)
            .map(|p| format!(" around {}", at(p)))
            .unwrap_or_default();
        format!("{} [{}] · {kind} · {shape}{centre}", name(e), e.entity_id)
    }

    pub fn team_line(&self, e: &Entity, now: i64) -> String {
        let members: Vec<String> = e
            .team
            .iter()
            .flat_map(|t| &t.member_ids)
            .map(|id| self.name_of(id))
            .collect();
        let mut line = format!(
            "{} [{}] · members: {}",
            name(e),
            e.entity_id,
            members.join(", ")
        );
        // A team order is its members' shares, all under one parent id.
        let shares: Vec<&Task> = self
            .tasks
            .values()
            .filter(|t| t.team_id == e.entity_id && is_live(t))
            .collect();
        if let Some(first) = shares.first() {
            line.push_str(&format!(
                " · team order: {} ({} shares)",
                spec_text(self, first),
                shares.len()
            ));
        }
        let _ = now;
        line
    }

    pub fn alert_line(&self, a: &Alert, now: i64) -> String {
        let level = match a.level() {
            AlertLevel::Warning => "WARNING",
            AlertLevel::Caution => "CAUTION",
            _ => "ADVISORY",
        };
        let raised = a
            .raised_time
            .as_ref()
            .map(|t| format!(" · {}", ago(now, ms(t))))
            .unwrap_or_default();
        let state = match (a.cleared_time.is_some(), a.acknowledged) {
            (true, _) => " · cleared",
            (false, true) => " · acknowledged",
            (false, false) => " · not acknowledged",
        };
        let zone = (!a.zone_id.is_empty())
            .then(|| format!(" in {}", self.name_of(&a.zone_id)))
            .unwrap_or_default();
        format!(
            "{level} · {}{zone}: {}{raised}{state}",
            clean(&a.subject_name),
            clean(&a.detail)
        )
    }

    /// "Move to 31.0440, -7.9120 (executing, by ops-1/browser, 2 min ago)".
    pub fn order_text(&self, t: &Task, now: i64) -> String {
        let mut state = vec![status_text(t)];
        if let Some(by) = t
            .history
            .first()
            .map(|h| h.by.clone())
            .filter(|b| !b.is_empty())
        {
            state.push(format!("by {by}"));
        }
        if let Some(c) = &t.create_time {
            state.push(ago(now, ms(c)));
        }
        if let Some(f) = t.progress.as_ref().and_then(|p| p.fraction) {
            state.push(format!("{:.0}% done", f * 100.0));
        }
        if let Some(e) = t.error.as_ref().filter(|e| !e.message.is_empty()) {
            state.push(e.message.clone());
        }
        // What its node last did with its route in flight (ROUTE_PLANNING_PLAN step 6.1): a forced re-plan, a proposal
        // put, used or withdrawn, said as its node said it.
        if let Some(h) = t.history.iter().rev().find(|h| h.kind() == TaskLogKind::Route) {
            let when = h.time.as_ref().map(|x| ago(now, x.physical_ms as i64)).unwrap_or_default();
            state.push(format!("its node on its route {when}: {}", h.detail));
        }
        // An order for later: when it starts and ends, as exact UTC times the model can give back.
        if t.status() == TaskStatus::Scheduled
            && let Some(s) = t.start_time.as_ref().map(ms)
        {
            state.push(format!(
                "starts {} (in {})",
                c2_node::tasks::utc_minute(s),
                duration(((s - now) / 1000) as f64)
            ));
        }
        if let Some(e) = t.complete_before.as_ref().map(ms) {
            state.push(format!("ends {}", c2_node::tasks::utc_minute(e)));
        }
        format!("{} ({})", spec_text(self, t), state.join(", "))
    }

    pub fn order_line(&self, t: &Task, now: i64) -> String {
        let name = if t.name.is_empty() {
            &t.task_id
        } else {
            &t.name
        };
        format!(
            "{name} · {} · {}",
            self.name_of(&t.assignee_id),
            self.order_text(t, now)
        )
    }
}

pub enum Found<'a> {
    Entity(&'a Entity),
    Order(&'a Task),
}

pub fn is_live(t: &Task) -> bool {
    !matches!(
        t.status(),
        TaskStatus::DoneOk | TaskStatus::DoneNotOk | TaskStatus::Replaced
    )
}

pub fn created(t: &Task) -> i64 {
    t.create_time.as_ref().map(ms).unwrap_or_default()
}

/// Who it is beyond its name, where it matters (IDENTITY_PLAN step 4): an emergency first, then what an operator
/// marked it as.
fn flags(e: &Entity) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(em) = c2_node::identity::emergency(e) {
        out.push(match em.code {
            Some(c) => format!("EMERGENCY {}", c2_node::identity::squawk(c)),
            None => "EMERGENCY".into(),
        });
    }
    if let Some(i) = &e.indicators {
        if i.starred {
            out.push("starred".into());
        }
        if i.exercise {
            out.push("exercise".into());
        }
    }
    out
}

pub fn disposition(e: &Entity) -> &'static str {
    match e.mil_view.as_ref().map(|m| m.disposition()) {
        Some(Disposition::Friendly) => "friendly",
        Some(Disposition::AssumedFriendly) => "assumed friendly",
        Some(Disposition::Hostile) => "hostile",
        Some(Disposition::Suspicious) => "suspicious",
        Some(Disposition::Neutral) => "neutral",
        Some(Disposition::Pending) => "pending",
        _ => "unknown",
    }
}

fn status_text(t: &Task) -> String {
    if t.delivery_state() == DeliveryState::Pending && is_live(t) {
        return "pending: waiting for the link".into();
    }
    let s = match t.status() {
        TaskStatus::Created => "given",
        TaskStatus::Scheduled => "scheduled",
        TaskStatus::Sent => "sent",
        TaskStatus::MachineReceipt | TaskStatus::Ack => "received",
        TaskStatus::Wilco => "will comply",
        TaskStatus::Executing => "executing",
        TaskStatus::WaitingForUpdate => "waiting",
        TaskStatus::DoneOk => "done",
        TaskStatus::DoneNotOk => "failed",
        TaskStatus::Replaced => "replaced",
        TaskStatus::Unspecified => "unknown",
    };
    if t.cancel_requested && is_live(t) {
        format!("{s}, stop asked")
    } else {
        s.into()
    }
}

/// What an order says: "Search AO", "Investigate TRK-003", "Orbit 31.0400, -7.9100 at 800 m".
pub fn spec_text(p: &Picture, t: &Task) -> String {
    use task_spec::Spec;
    let point = |l: &Option<c2_node::pb::LatLon>| {
        l.as_ref()
            .map(|l| at((l.lat_deg, l.lon_deg)))
            .unwrap_or_default()
    };
    match t.spec.as_ref().and_then(|s| s.spec.as_ref()) {
        Some(Spec::MoveTo(m)) => format!("Move to {}", point(&m.point)),
        Some(Spec::Hold(_)) => "Hold".into(),
        Some(Spec::Orbit(o)) => format!("Orbit {} at {:.0} m", point(&o.center), o.radius_m),
        Some(Spec::Investigate(i)) => {
            format!("Investigate {}", or_name(p, &i.track_id, &i.track_name))
        }
        Some(Spec::Engage(e)) => format!("Engage {}", or_name(p, &e.track_id, &e.track_name)),
        Some(Spec::Search(s)) => {
            let strip = (s.lanes > 1)
                .then(|| format!(", strip {} of {}", s.lane + 1, s.lanes))
                .unwrap_or_default();
            format!("Search {}{strip}", or_name(p, &s.zone_id, &s.zone_name))
        }
        Some(Spec::ReturnToBase(_)) => "Return to base".into(),
        // Not an order the asset is carrying out: what its agent is to carry out, by giving it orders.
        Some(Spec::Job(j)) => format!("Job for its agent (not an order): {}", clean(&j.intent)),
        None => "Order".into(),
    }
}

fn or_name(p: &Picture, id: &str, given: &str) -> String {
    match p.entities.get(id) {
        Some(e) => name(e),
        None if !given.is_empty() => clean(given),
        None => id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c2_node::pb::{Aliases, Ontology, Provenance};

    fn asset(id: &str, name: &str, owner: &str) -> Entity {
        Entity {
            entity_id: id.into(),
            aliases: Some(Aliases {
                name: name.into(),
                ..Default::default()
            }),
            ontology: Some(Ontology {
                template: Template::Asset as i32,
                ..Default::default()
            }),
            provenance: Some(Provenance {
                integration_name: owner.into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn an_assets_agent_sees_its_own_vehicle_as_yours() {
        let p = Picture {
            home: "asset-2".into(),
            ..Default::default()
        };
        let golf = asset("h7", "GOLF-7", "asset-2/sim");
        let alpha = asset("a1", "ALPHA-1", "asset-3/sim");
        // A node whose name starts the same is not its node.
        let other = asset("x", "X-1", "asset-20/sim");
        assert!(p.asset_line(&golf, 0).contains("yours"));
        assert!(!p.asset_line(&alpha, 0).contains("yours"));
        assert!(!p.is_own(&other));
        // An operator's agent, whose node is home to no asset, calls none its own.
        let ops = Picture {
            home: "ops-1".into(),
            ..Default::default()
        };
        assert!(!ops.is_own(&golf));
    }
}

/// Coordinates written as a place, as a person or a model writes them: "31.72, -7.25", "31.72 -7.25",
/// "31.72 N 7.25 W", "lat 31.72 lon -7.25". Two numbers, latitude first; S and W make them negative.
pub fn coords(text: &str) -> Option<(f64, f64)> {
    let up = text.to_uppercase();
    let mut found: Vec<f64> = Vec::new();
    let chars: Vec<char> = up.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let starts = c.is_ascii_digit() || ((c == '-' || c == '+' || c == '.') && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '.'));
        if !starts {
            let word: String = chars[i..].iter().take_while(|c| c.is_ascii_alphabetic()).collect();
            match word.as_str() {
                "" => i += 1,
                "N" | "E" => i += 1,
                "S" | "W" => {
                    if let Some(x) = found.last_mut() {
                        *x = -x.abs();
                    }
                    i += 1;
                }
                "LAT" | "LON" | "LNG" | "LATITUDE" | "LONGITUDE" => i += word.len(),
                // Any other word: a name, not coordinates.
                _ => return None,
            }
            continue;
        }
        let num: String = chars[i..].iter().enumerate().take_while(|(k, d)| d.is_ascii_digit() || **d == '.' || (*k == 0 && matches!(**d, '-' | '+'))).map(|(_, d)| *d).collect();
        i += num.chars().count();
        found.push(num.parse().ok()?);
    }
    match found[..] {
        [lat, lon] if lat.abs() <= 90.0 && lon.abs() <= 180.0 => Some((lat, lon)),
        _ => None,
    }
}

#[cfg(test)]
mod coords_tests {
    use super::coords;

    #[test]
    fn coordinates_read_however_they_are_written() {
        for s in ["31.72,-7.25", "31.72, -7.25", "31.72 -7.25", "31.72 N 7.25 W", "31.72N, 7.25W", "lat 31.72 lon -7.25", "(31.72, -7.25)"] {
            assert_eq!(coords(s), Some((31.72, -7.25)), "{s}");
        }
        for s in ["ALPHA-1", "TRK-003", "QUAL-AO", "R-12", "31.72", "95, 10", "1, 2, 3"] {
            assert_eq!(coords(s), None, "{s}");
        }
    }
}
