//! Waiting (AGENT_PLAN step 4): the agent asleep until something happens in the picture, using no
//! model meanwhile. A wait is begun from the model's call, with names resolved and what it starts from
//! captured (the orders it watches, the problems already there), so it is kept on disk with its job
//! and picked up the same after a restart. Then it is checked against the picture until it happens or
//! its time is up.

use c2_node::pb::{Task, TaskLogKind, TaskStatus, Template};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::ToolSpec;
use crate::picture::{Found, Picture, disposition, is_live, name, now_ms, spec_text, template};

/// How long a wait lasts when the model doesn't say.
const DEFAULT_MINUTES: f64 = 60.0;
/// The longest a wait may be: a job is meant to carry an outcome through an operation, not a week.
const MAX_MINUTES: f64 = 24.0 * 60.0;

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "wait_for",
        description: "Sleep until something happens, then carry on: an order ends (an asset's, a team's or one by its number), a track enters a zone (a named track, or any or any hostile track), an asset has a new problem, an asset's power falls below a percentage, a time passes, or the link to operators is back after being cut off. Costs nothing while asleep. Use it to carry an outcome through: give the order, wait for it to end, then do the next thing. Every wait ends after `minutes` at most (default 60), saying so.",
        schema: json!({"type": "object", "properties": {
            "until": {"type": "string", "enum": ["order_ends", "track_in_zone", "problem", "power_below", "time", "link"]},
            "of": {"type": "string", "description": "The asset, team or order (order_ends); the track, or \"any\" or \"hostile\" (track_in_zone); the asset (problem, power_below)."},
            "zone": {"type": "string", "description": "For track_in_zone."},
            "percent": {"type": "number", "description": "For power_below."},
            "minutes": {"type": "number", "description": "The longest to wait; for time, how long."}
        }, "required": ["until"]}),
    }
}

/// A wait as begun: everything needed to check it, by id, so it reads the same after a restart.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Wait {
    pub until: String,
    pub deadline_ms: i64,
    /// What it waits for, as the operator reads it: "HAWK's order to end".
    pub text: String,
    /// order_ends: the orders watched, by id; a team's order by its own id, so a share that reaches
    /// the agent after the wait began is watched too.
    #[serde(default)]
    pub orders: Vec<String>,
    /// The asset or track waited on; empty for any track.
    #[serde(default)]
    pub of: String,
    /// track_in_zone with any track: only hostile ones.
    #[serde(default)]
    pub hostile: bool,
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub percent: f64,
    /// What was already so when it began, and so doesn't count: problems an asset had, tracks
    /// already in the zone.
    #[serde(default)]
    pub before: Vec<String>,
}

/// Begins a wait from the model's call, or says why it can't be.
pub fn begin(p: &Picture, input: &Value) -> Result<Wait, String> {
    let text = |k: &str| input[k].as_str().unwrap_or_default().trim().to_string();
    let until = text("until");
    let minutes = input["minutes"]
        .as_f64()
        .filter(|m| *m > 0.0)
        .unwrap_or(DEFAULT_MINUTES)
        .min(MAX_MINUTES);
    let deadline_ms = now_ms() + (minutes * 60_000.0) as i64;
    let of = text("of");
    let mut w = Wait {
        until: until.clone(),
        deadline_ms,
        text: String::new(),
        orders: Vec::new(),
        of: String::new(),
        hostile: false,
        zone: String::new(),
        percent: 0.0,
        before: Vec::new(),
    };
    match until.as_str() {
        "order_ends" => {
            let (orders, whose) = match p.find(&of) {
                Some(Found::Order(t)) => (vec![t], t.name.clone()),
                Some(Found::Entity(e)) if template(e) == Template::Team => (
                    p.tasks
                        .values()
                        .filter(|t| t.team_id == e.entity_id && is_live(t))
                        .collect(),
                    name(e),
                ),
                Some(Found::Entity(e)) => (p.order_of(&e.entity_id).into_iter().collect(), name(e)),
                None => return Err(format!("Nothing called {of}")),
            };
            let mut live: Vec<&Task> = orders.into_iter().filter(|t| is_live(t)).collect();
            live.sort_by_key(|t| p.name_of(&t.assignee_id));
            if live.is_empty() {
                return Err(format!("{whose} has no order running"));
            }
            // A team's order as the team was given it, not one member's strip of it.
            let spec = spec_text(p, live[0]);
            let spec = spec.split(", strip ").next().unwrap_or_default();
            w.text = format!("{whose}'s order to end ({spec})");
            w.orders = live
                .iter()
                .map(|t| match t.parent_task_id.as_str() {
                    "" => t.task_id.clone(),
                    team_order => team_order.to_string(),
                })
                .collect();
            w.orders.sort();
            w.orders.dedup();
        }
        "track_in_zone" => {
            let zone = match p.find(&text("zone")) {
                Some(Found::Entity(z)) if template(z) == Template::Geo => z,
                _ => return Err(format!("No zone called {}", text("zone"))),
            };
            w.zone = zone.entity_id.clone();
            let lower = of.to_lowercase();
            if lower.is_empty() || lower == "any" || lower == "hostile" {
                w.hostile = lower == "hostile";
                w.before = inside(p, &w).into_iter().map(|e| e.0).collect();
                let what = if w.hostile {
                    "a hostile track"
                } else {
                    "a track"
                };
                w.text = format!("{what} to enter {}", name(zone));
            } else {
                match p.find(&of) {
                    Some(Found::Entity(t)) if template(t) == Template::Track => {
                        w.of = t.entity_id.clone();
                        w.text = format!("{} to enter {}", name(t), name(zone));
                    }
                    _ => return Err(format!("No track called {of}")),
                }
            }
        }
        "problem" | "power_below" => {
            let asset = match p.find(&of) {
                Some(Found::Entity(e)) if template(e) == Template::Asset => e,
                _ => return Err(format!("No asset called {of}")),
            };
            w.of = asset.entity_id.clone();
            if until == "problem" {
                w.before = problems(p, &w.of);
                w.text = format!("{} to have a new problem", name(asset));
            } else {
                w.percent = input["percent"]
                    .as_f64()
                    .filter(|p| *p > 0.0 && *p <= 100.0)
                    .ok_or("power_below needs a percent")?;
                w.text = format!("{} to fall below {:.0}% power", name(asset), w.percent);
            }
        }
        "time" => w.text = format!("{minutes:.0} min to pass"),
        "link" => w.text = "the link to operators".into(),
        other => return Err(format!("Can't wait for {other:?}")),
    }
    Ok(w)
}

/// What happened, if it has: the line the model is told when it wakes.
pub fn check(p: &Picture, w: &Wait, now: i64) -> Option<String> {
    let happened = match w.until.as_str() {
        "order_ends" => {
            let mut tasks: Vec<&Task> = p
                .tasks
                .values()
                .filter(|t| w.orders.contains(&t.task_id) || w.orders.contains(&t.parent_task_id))
                .collect();
            tasks.sort_by_key(|t| p.name_of(&t.assignee_id));
            if tasks.iter().any(|t| is_live(t)) {
                None
            } else {
                let each: Vec<String> = tasks
                    .iter()
                    .map(|t| format!("{}: {}", p.name_of(&t.assignee_id), ending(p, t)))
                    .collect();
                Some(format!("The order ended. {}.", each.join("; ")))
            }
        }
        "link" => p
            .cut_off_since
            .is_none()
            .then(|| "The link to operators is up.".to_string()),
        "track_in_zone" => inside(p, w)
            .into_iter()
            .find(|(id, _)| !w.before.contains(id))
            .map(|(_, line)| format!("{line} is in {}.", p.name_of(&w.zone))),
        "problem" => {
            let now_has = problems(p, &w.of);
            let new: Vec<&String> = now_has.iter().filter(|x| !w.before.contains(x)).collect();
            (!new.is_empty()).then(|| {
                let list: Vec<&str> = new.iter().map(|s| s.as_str()).collect();
                format!(
                    "{} has a new problem: {}.",
                    p.name_of(&w.of),
                    list.join("; ")
                )
            })
        }
        "power_below" => p
            .entities
            .get(&w.of)
            .and_then(|e| e.power_state.as_ref())
            .map(|s| s.percent_remaining)
            .filter(|pct| *pct < w.percent)
            .map(|pct| format!("{} is at {pct:.0}% power.", p.name_of(&w.of))),
        _ => None,
    };
    if happened.is_some() {
        return happened;
    }
    (now >= w.deadline_ms).then(|| match w.until.as_str() {
        "time" => "The time has passed.".to_string(),
        _ => format!(
            "The wait is over: still waiting for {}. Decide whether to wait again.",
            w.text
        ),
    })
}

/// How an order ended, and who ended it when it was stopped or replaced.
pub fn ending(p: &Picture, t: &Task) -> String {
    match t.status() {
        TaskStatus::DoneOk => "done".into(),
        TaskStatus::Replaced => match replaced_by(p, t) {
            Some(b) => format!("replaced by an order from {b}"),
            None => "replaced".into(),
        },
        TaskStatus::DoneNotOk if t.cancel_requested || stopped_by(t).is_some() => {
            match stopped_by(t) {
                Some(b) => format!("stopped by {b}"),
                None => "stopped".into(),
            }
        }
        TaskStatus::DoneNotOk => match t.error.as_ref().filter(|e| !e.message.is_empty()) {
            Some(e) => format!("failed: {}", e.message),
            None => "failed".into(),
        },
        _ => "still running".into(),
    }
}

/// Who gave the order that replaced this one: the asset's next order after it.
pub fn replaced_by(p: &Picture, t: &Task) -> Option<String> {
    let after = crate::picture::created(t);
    p.tasks
        .values()
        .filter(|n| n.assignee_id == t.assignee_id && n.task_id != t.task_id)
        .filter(|n| crate::picture::created(n) >= after)
        .min_by_key(|n| crate::picture::created(n))
        .and_then(|n| n.history.first())
        .map(|h| h.by.clone())
        .filter(|b| !b.is_empty())
}

/// Who asked an order to stop, if anyone did.
pub fn stopped_by(t: &Task) -> Option<String> {
    t.history
        .iter()
        .rev()
        .find(|h| h.kind() == TaskLogKind::CancelRequested && !h.by.is_empty())
        .map(|h| h.by.clone())
}

/// The tracks inside a wait's zone that it counts: its own track, or any (hostile) track.
fn inside(p: &Picture, w: &Wait) -> Vec<(String, String)> {
    let Some(shape) = p.entities.get(&w.zone).and_then(|z| z.geo_shape.as_ref()) else {
        return Vec::new();
    };
    p.of(Template::Track)
        .into_iter()
        .filter(|t| w.of.is_empty() || t.entity_id == w.of)
        .filter(|t| !w.hostile || disposition(t) == "hostile")
        .filter(|t| {
            t.location
                .as_ref()
                .and_then(|l| l.position.as_ref())
                .is_some_and(|pos| c2_node::rules::contains(shape, pos.lat_deg, pos.lon_deg))
        })
        .map(|t| {
            (
                t.entity_id.clone(),
                format!("{} ({})", name(t), disposition(t)),
            )
        })
        .collect()
}

/// An asset's problems as short keys, "Battery Low", so a reading changing isn't taken as new.
fn problems(p: &Picture, asset: &str) -> Vec<String> {
    p.entities
        .get(asset)
        .and_then(|e| e.problems.as_ref())
        .map(|list| {
            list.problems
                .iter()
                .map(|x| x.what.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use c2_node::pb::{
        Aliases, Circle, Entity, GeoShape, LatLon, Location, Ontology, Position, Search, Task,
        TaskLogEntry, TaskSpec, geo_shape, task_spec,
    };

    fn thing(id: &str, t: Template, name: &str, at: Option<(f64, f64)>) -> Entity {
        Entity {
            entity_id: id.into(),
            aliases: Some(Aliases {
                name: name.into(),
                ..Default::default()
            }),
            ontology: Some(Ontology {
                template: t as i32,
                ..Default::default()
            }),
            location: at.map(|(lat, lon)| Location {
                position: Some(Position {
                    lat_deg: lat,
                    lon_deg: lon,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn share(id: &str, asset: &str, status: TaskStatus) -> Task {
        Task {
            task_id: id.into(),
            assignee_id: asset.into(),
            team_id: "hawk".into(),
            parent_task_id: "team-1".into(),
            status: status as i32,
            spec: Some(TaskSpec {
                spec: Some(task_spec::Spec::Search(Search {
                    zone_id: "ao".into(),
                    zone_name: "AO".into(),
                    ..Default::default()
                })),
            }),
            ..Default::default()
        }
    }

    fn picture() -> Picture {
        let mut p = Picture::default();
        for e in [
            thing("a2", Template::Asset, "BRAVO-2", Some((31.0, -7.9))),
            thing("h7", Template::Asset, "GOLF-7", Some((31.0, -7.9))),
            thing("hawk", Template::Team, "HAWK", None),
            thing("t1", Template::Track, "TRK-001", Some((31.0, -7.9))),
            thing("t2", Template::Track, "TRK-002", Some((32.0, -7.9))),
            Entity {
                geo_shape: Some(GeoShape {
                    shape: Some(geo_shape::Shape::Circle(Circle {
                        center: Some(LatLon {
                            lat_deg: 31.0,
                            lon_deg: -7.9,
                        }),
                        radius_m: 1000.0,
                    })),
                }),
                ..thing("ao", Template::Geo, "AO", None)
            },
        ] {
            p.entities.insert(e.entity_id.clone(), e);
        }
        for t in [
            share("s1", "a2", TaskStatus::Executing),
            share("s2", "h7", TaskStatus::Executing),
        ] {
            p.tasks.insert(t.task_id.clone(), t);
        }
        p
    }

    #[test]
    fn a_teams_order_ends_when_every_share_has_and_says_who_stopped_one() {
        let mut p = picture();
        let w = begin(&p, &json!({"until": "order_ends", "of": "hawk"})).unwrap();
        assert_eq!(w.orders, ["team-1"], "a team's order is watched as one");
        assert_eq!(w.text, "HAWK's order to end (Search AO)");
        let now = now_ms();
        assert_eq!(check(&p, &w, now), None);

        let s2 = p.tasks.get_mut("s2").unwrap();
        s2.status = TaskStatus::DoneNotOk as i32;
        s2.history.push(TaskLogEntry {
            kind: TaskLogKind::CancelRequested as i32,
            by: "ops-1/browser".into(),
            ..Default::default()
        });
        assert_eq!(check(&p, &w, now), None, "one share still runs");
        p.tasks.get_mut("s1").unwrap().status = TaskStatus::DoneOk as i32;
        assert_eq!(
            check(&p, &w, now).unwrap(),
            "The order ended. BRAVO-2: done; GOLF-7: stopped by ops-1/browser."
        );

        // Nothing running: there is nothing to wait for.
        let why = begin(&p, &json!({"until": "order_ends", "of": "BRAVO-2"})).unwrap_err();
        assert_eq!(why, "BRAVO-2 has no order running");
    }

    #[test]
    fn a_track_already_in_the_zone_doesnt_count_but_one_coming_in_does() {
        let mut p = picture();
        let w = begin(
            &p,
            &json!({"until": "track_in_zone", "of": "any", "zone": "AO"}),
        )
        .unwrap();
        assert_eq!(w.before, vec!["t1".to_string()]);
        assert_eq!(check(&p, &w, now_ms()), None);
        p.entities.get_mut("t2").unwrap().location = picture().entities["t1"].location;
        assert_eq!(
            check(&p, &w, now_ms()).unwrap(),
            "TRK-002 (unknown) is in AO."
        );
    }

    #[test]
    fn a_wait_ends_when_its_time_is_up_saying_what_it_still_waits_for() {
        let p = picture();
        let w = begin(
            &p,
            &json!({"until": "order_ends", "of": "HAWK", "minutes": 5}),
        )
        .unwrap();
        let later = w.deadline_ms + 1;
        assert!(
            check(&p, &w, later)
                .unwrap()
                .starts_with("The wait is over: still waiting for HAWK's order")
        );
        let t = begin(&p, &json!({"until": "time", "minutes": 1})).unwrap();
        assert_eq!(check(&p, &t, now_ms()), None);
        assert_eq!(
            check(&p, &t, t.deadline_ms).unwrap(),
            "The time has passed."
        );
    }
}
