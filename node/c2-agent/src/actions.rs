//! The agent's changes (AGENT_PLAN steps 3 and 5): everything an operator can do from the panels,
//! except Engage, which stays the operator's alone. A tool here doesn't change anything by itself: it
//! prepares the exact requests and says in one line what they do, the operator approves or rejects
//! that line, and only then are the requests sent, for that operator, to the node, which checks them
//! as it would the operator's own.

use std::sync::atomic::{AtomicU64, Ordering};

use c2_node::pb::{
    AcknowledgeAlert, Aliases, CancelTask, Circle, Correlation, CreateTask, DeleteEntity,
    Disposition, Entity, GeoDetails, GeoShape, LatLon, MilView, Ontology, OverrideEntity, Polygon,
    PublishEntity, Rule, TargetPriority, TaskSpec, TaskType, Team, Template, ZoneKind,
    client_message::Body, geo_shape, server_message::Body as Down, task_spec,
};
use serde_json::{Value, json};

use crate::link::Link;
use crate::model::ToolSpec;
use crate::picture::{Found, Picture, is_live, name, now_ms, position, template};

/// A change, ready for the operator to approve: what it does, and the requests that do it.
pub struct Action {
    pub summary: String,
    pub requests: Vec<Body>,
}

const ACTIONS: &[&str] = &[
    "give_order",
    "set_route",
    "give_job",
    "stop_order",
    "reschedule_order",
    "create_zone",
    "change_zone",
    "delete_zone",
    "classify_track",
    "flag_track",
    "merge_tracks",
    "split_track",
    "create_team",
    "change_team",
    "disband_team",
    "create_rule",
    "switch_rule",
    "delete_rule",
    "acknowledge_alerts",
];

pub fn is_action(name: &str) -> bool {
    ACTIONS.contains(&name)
}

pub fn specs() -> Vec<ToolSpec> {
    let s = |d: &str| json!({"type": "string", "description": d});
    let names = |d: &str| json!({"type": "array", "items": {"type": "string"}, "description": d});
    vec![
        ToolSpec {
            name: "give_order",
            description: "Give an asset or a team an order. A team's order is split between its members by the node. Investigate needs a track or a point, search a zone; move_to and orbit a place (a name, or lat and lon). Optionally for later and for a while. Before sending an asset somewhere, read weather_along to the place: past its wind or gust limit, don't give the order. A reply starting 'Not ready:' means the asset doesn't hold its terrain (or other critical data) along the route: tell the operator what is short; only they can give it anyway, never you. Engage is never yours to give: say the operator must.",
            schema: json!({"type": "object", "properties": {
                "to": s("The asset or team."),
                "order": {"type": "string", "enum": ["move_to", "hold", "orbit", "investigate", "search", "return_to_base"]},
                "target": s("A track, zone, asset or other named place, or coordinates as \"31.72, -7.25\"."),
                "lat": {"type": "number"}, "lon": {"type": "number"},
                "radius_m": {"type": "number", "description": "For an orbit; its own default if left out."},
                "start_in_minutes": {"type": "number"},
                "start_at": s("An exact start in UTC, as 2026-11-02T06:00Z, instead of start_in_minutes. At most 7 days ahead."),
                "for_minutes": {"type": "number", "description": "When it ends if it hasn't by itself, counted from its start."},
                "end_at": s("An exact end in UTC, as 2026-11-02T08:00Z, instead of for_minutes."),
                "preset": s("For an aircraft's move: the route preset (auto, range, fastest, contested, contested_low); auto if left out."),
                "settings": {"type": "object", "description": "Route settings changed from the preset, by name, as plan_route takes them: a height limit is floor (lowest, m above the ground) or ceiling (highest, m above sea level), a time arrive_at. The node refuses one past your authority."}
            }, "required": ["to", "order"]}),
        },
        ToolSpec {
            name: "set_route",
            description: "Give an order again with another route: one of its options by label (from route_check), or settings found with plan_route or plan_sweep (such as {\"arrive_at\": \"14:30\"} or {\"cost_index\": 1}). To be at B by a time with the most fuel left, set arrive_at to that time: its node flies the lowest cost index that is on time. The node plans it from where the asset is and holds you to your authority: a limit only tighter, exposure_mode, exposure_allowance_s and adopt.* never (only a person sets those: ask). Not for a route the node proposed (a person's Use).",
            schema: json!({"type": "object", "properties": {
                "order": s("The order's number, or the asset whose order it is."),
                "option": s("One of the route's options by its label, such as \"ci 2\"."),
                "preset": s("Another preset; the order's own if left out."),
                "settings": {"type": "object", "description": "Settings changed, by name, over the order's own."}
            }, "required": ["order"]}),
        },
        ToolSpec {
            name: "give_job",
            description: "Hand an asset's own agent a job: what is wanted, in a sentence, and the limits it works within. Its agent gives the asset's orders itself, on its own node, and carries on if the link drops. Only for an asset marked as having an agent that may take it. Prefer it to ordering the asset yourself when the work outlasts the link or needs watching.",
            schema: json!({"type": "object", "properties": {
                "to": s("The asset."),
                "intent": s("What the job is for, in one sentence."),
                "area": s("The zone its orders stay in."),
                "for_minutes": {"type": "number", "description": "How long the job runs."},
                "max_orders": {"type": "integer", "description": "The most orders it may give."},
                "on_its_own": {"type": "boolean", "description": "Its agent orders within the limits without asking; otherwise it asks the operator each time."},
                "hold_at_end": {"type": "boolean", "description": "When its time is up the asset holds where it is; otherwise it returns to base."}
            }, "required": ["to", "intent"]}),
        },
        ToolSpec {
            name: "reschedule_order",
            description: "Move an order for later (an asset's, a team's, or one by its number) to a new start, and end, before it starts. It keeps its number. A start of now starts it at once.",
            schema: json!({"type": "object", "properties": {
                "of": s("The asset, team or order number."),
                "start_in_minutes": {"type": "number", "description": "0 for now."},
                "start_at": s("An exact start in UTC, as 2026-11-02T06:00Z."),
                "for_minutes": {"type": "number", "description": "How long it runs from its start; leave out to run until done."},
                "end_at": s("An exact end in UTC.")
            }, "required": ["of"]}),
        },
        ToolSpec {
            name: "stop_order",
            description: "Stop the order an asset is on (or every share of a team's order, or one order by its number).",
            schema: json!({"type": "object", "properties": {"of": s("The asset, team or order number.")}, "required": ["of"]}),
        },
        ToolSpec {
            name: "create_zone",
            description: "Draw a zone. A circle needs a centre (a named place, or lat and lon) and radius_m; a polygon needs at least three corners.",
            schema: json!({"type": "object", "properties": {
                "name": s("Short and upper case, as the map shows names: NO-FLY, ROAD-2."),
                "kind": {"type": "string", "enum": ["keep_in", "keep_out", "watch", "loiter"]},
                "centre": s("For a circle: a named place to centre it on."),
                "lat": {"type": "number"}, "lon": {"type": "number"},
                "radius_m": {"type": "number"},
                "corners": {"type": "array", "items": {"type": "object", "properties": {"lat": {"type": "number"}, "lon": {"type": "number"}}, "required": ["lat", "lon"]}, "description": "For a polygon, in order round it."}
            }, "required": ["name", "kind"]}),
        },
        ToolSpec {
            name: "change_zone",
            description: "Rename a zone or change its kind.",
            schema: json!({"type": "object", "properties": {"zone": s("The zone."), "name": s("Its new name."), "kind": {"type": "string", "enum": ["keep_in", "keep_out", "watch", "loiter"]}}, "required": ["zone"]}),
        },
        ToolSpec {
            name: "delete_zone",
            description: "Delete a zone.",
            schema: json!({"type": "object", "properties": {"zone": s("The zone.")}, "required": ["zone"]}),
        },
        ToolSpec {
            name: "classify_track",
            description: "Say what a track is: whose side.",
            schema: json!({"type": "object", "properties": {"track": s("The track."), "disposition": {"type": "string", "enum": ["hostile", "suspicious", "unknown", "neutral", "assumed_friendly", "friendly"]}}, "required": ["track", "disposition"]}),
        },
        ToolSpec {
            name: "flag_track",
            description: "Flag a track as a threat or a high-value target, or take a flag off.",
            schema: json!({"type": "object", "properties": {"track": s("The track."), "threat": {"type": "boolean"}, "high_value": {"type": "boolean"}}, "required": ["track"]}),
        },
        ToolSpec {
            name: "merge_tracks",
            description: "Say two tracks are the same thing: `other` (and anything merged into it) becomes part of `track`.",
            schema: json!({"type": "object", "properties": {"track": s("The track to keep."), "other": s("The track that is the same thing.")}, "required": ["track", "other"]}),
        },
        ToolSpec {
            name: "split_track",
            description: "Take a track that was merged into another back out of it.",
            schema: json!({"type": "object", "properties": {"track": s("The track it was merged into."), "member": s("The track to take out.")}, "required": ["track", "member"]}),
        },
        ToolSpec {
            name: "create_team",
            description: "Make a team of assets that take one order between them. An asset is in one team at a time.",
            schema: json!({"type": "object", "properties": {"name": s("Short and upper case: HAWK."), "members": names("The assets.")}, "required": ["name", "members"]}),
        },
        ToolSpec {
            name: "change_team",
            description: "Rename a team, or add or take out members.",
            schema: json!({"type": "object", "properties": {"team": s("The team."), "name": s("Its new name."), "add": names("Assets to add."), "remove": names("Assets to take out.")}, "required": ["team"]}),
        },
        ToolSpec {
            name: "disband_team",
            description: "Disband a team. Its members keep any order they are on.",
            schema: json!({"type": "object", "properties": {"team": s("The team.")}, "required": ["team"]}),
        },
        ToolSpec {
            name: "create_rule",
            description: "Put a rule on a zone: a track entering it sends an asset to investigate it, by itself, from then on: the asset or team named as responder (a team's nearest free member), else the nearest that can go. Prefer this to watching a zone yourself.",
            schema: json!({"type": "object", "properties": {"zone": s("The zone."), "hostile_only": {"type": "boolean"}, "air_only": {"type": "boolean"}, "responder": s("The asset or team it sends; leave out for the nearest.")}, "required": ["zone"]}),
        },
        ToolSpec {
            name: "switch_rule",
            description: "Switch a zone's rule on or off.",
            schema: json!({"type": "object", "properties": {"zone": s("The zone."), "on": {"type": "boolean"}}, "required": ["zone", "on"]}),
        },
        ToolSpec {
            name: "delete_rule",
            description: "Delete a zone's rule.",
            schema: json!({"type": "object", "properties": {"zone": s("The zone.")}, "required": ["zone"]}),
        },
        ToolSpec {
            name: "acknowledge_alerts",
            description: "Acknowledge alerts: those about one thing, or all of them.",
            schema: json!({"type": "object", "properties": {"about": s("What the alerts are about: an asset, track or zone."), "all": {"type": "boolean"}}}),
        },
    ]
}

/// Makes the requests for a change and says what it does, without sending anything.
pub fn prepare(p: &Picture, tool: &str, input: &Value) -> Result<Action, String> {
    let text = |k: &str| {
        input[k]
            .as_str()
            .map(str::trim)
            .unwrap_or_default()
            .to_string()
    };
    let list = |k: &str| -> Vec<String> {
        input[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
            .collect()
    };
    let one = |summary: String, body: Body| {
        Ok(Action {
            summary,
            requests: vec![body],
        })
    };
    match tool {
        "give_order" => give_order(p, input),
        "give_job" => give_job(p, input),
        "set_route" => set_route(p, input),
        "stop_order" => stop_order(p, &text("of")),
        "reschedule_order" => reschedule_order(p, input),
        "create_zone" => {
            let zone_name = text("name").to_uppercase();
            if zone_name.is_empty() {
                return Err("A zone needs a name".into());
            }
            let kind = zone_kind(&text("kind"))?;
            let corners: Vec<LatLon> = input["corners"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    Some(LatLon {
                        lat_deg: c["lat"].as_f64()?,
                        lon_deg: c["lon"].as_f64()?,
                    })
                })
                .collect();
            let (shape, how) = if corners.len() >= 3 {
                let how = format!("{} corners", corners.len());
                (geo_shape::Shape::Polygon(Polygon { points: corners }), how)
            } else {
                let centre = place(p, &text("centre"), input)?;
                let radius_m = input["radius_m"]
                    .as_f64()
                    .ok_or("A circle needs radius_m, or give a polygon's corners")?;
                if !(10.0..=100_000.0).contains(&radius_m) {
                    return Err("A zone's radius is between 10 m and 100 km".into());
                }
                let how = format!(
                    "a {:.0} m circle round {:.4}, {:.4}",
                    radius_m, centre.lat_deg, centre.lon_deg
                );
                (
                    geo_shape::Shape::Circle(Circle {
                        center: Some(centre),
                        radius_m,
                    }),
                    how,
                )
            };
            let zone = zone_entity(&new_id("z"), &zone_name, kind, shape);
            one(
                format!("Draw {} zone {zone_name}: {how}", kind_text(kind)),
                publish(zone),
            )
        }
        "change_zone" => {
            let z = entity(p, &text("zone"), Template::Geo, "zone")?;
            let mut changed = z.clone();
            let mut what = Vec::new();
            let new_name = text("name").to_uppercase();
            if !new_name.is_empty() {
                changed.aliases = Some(Aliases {
                    name: new_name.clone(),
                    ..Default::default()
                });
                what.push(format!("rename it {new_name}"));
            }
            if !text("kind").is_empty() {
                let kind = zone_kind(&text("kind"))?;
                // Only the kind: its levels, times and hostility stay as they are.
                changed
                    .geo_details
                    .get_or_insert_with(GeoDetails::default)
                    .zone_kind = kind as i32;
                what.push(format!("make it {}", kind_text(kind)));
            }
            if what.is_empty() {
                return Err("Nothing to change: give a name or a kind".into());
            }
            let shape = z
                .geo_shape
                .clone()
                .and_then(|g| g.shape)
                .ok_or("That zone has no shape")?;
            let kind = changed.geo_details.clone().unwrap_or_default().zone_kind();
            let zone = zone_entity(&z.entity_id, &name(&changed), kind, shape);
            one(
                format!("Zone {}: {}", name(z), what.join(", ")),
                publish(zone),
            )
        }
        "delete_zone" => {
            let z = entity(p, &text("zone"), Template::Geo, "zone")?;
            one(
                format!("Delete zone {}", name(&z)),
                Body::DeleteEntity(DeleteEntity {
                    entity_id: z.entity_id.clone(),
                }),
            )
        }
        "classify_track" => {
            let t = entity(p, &text("track"), Template::Track, "track")?;
            let (d, label) = match text("disposition").as_str() {
                "hostile" => (Disposition::Hostile, "hostile"),
                "suspicious" => (Disposition::Suspicious, "suspicious"),
                "unknown" => (Disposition::Unknown, "unknown"),
                "neutral" => (Disposition::Neutral, "neutral"),
                "assumed_friendly" => (Disposition::AssumedFriendly, "assumed friendly"),
                "friendly" => (Disposition::Friendly, "friendly"),
                other => return Err(format!("No disposition called {other}")),
            };
            let value = Entity {
                mil_view: Some(MilView {
                    disposition: d as i32,
                    ..Default::default()
                }),
                ..Default::default()
            };
            one(
                format!("Classify {} as {label}", name(&t)),
                correct(&t.entity_id, "mil_view.disposition", value),
            )
        }
        "flag_track" => {
            let t = entity(p, &text("track"), Template::Track, "track")?;
            let mut requests = Vec::new();
            let mut what = Vec::new();
            if let Some(on) = input["threat"].as_bool() {
                let v = Entity {
                    target_priority: Some(TargetPriority {
                        threat: on,
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                requests.push(correct(&t.entity_id, "target_priority.threat", v));
                what.push(if on { "a threat" } else { "not a threat" });
            }
            if let Some(on) = input["high_value"].as_bool() {
                let v = Entity {
                    target_priority: Some(TargetPriority {
                        high_value_target: on,
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                requests.push(correct(
                    &t.entity_id,
                    "target_priority.high_value_target",
                    v,
                ));
                what.push(if on {
                    "a high-value target"
                } else {
                    "not a high-value target"
                });
            }
            if requests.is_empty() {
                return Err("Say which flag: threat or high_value".into());
            }
            Ok(Action {
                summary: format!("Flag {} as {}", name(&t), what.join(" and ")),
                requests,
            })
        }
        "merge_tracks" => {
            let keep = entity(p, &text("track"), Template::Track, "track")?;
            let other = entity(p, &text("other"), Template::Track, "track")?;
            if keep.entity_id == other.entity_id {
                return Err("A track can't be merged into itself".into());
            }
            // The other and whatever was merged into it all come under the one kept.
            let mut ids = vec![other.entity_id.clone()];
            ids.extend(
                p.of(Template::Track)
                    .into_iter()
                    .filter(|e| {
                        e.correlation
                            .as_ref()
                            .is_some_and(|c| c.primary_entity_id == other.entity_id)
                    })
                    .map(|e| e.entity_id.clone()),
            );
            let requests = ids
                .iter()
                .map(|id| {
                    correct(
                        id,
                        "correlation",
                        Entity {
                            correlation: Some(Correlation {
                                primary_entity_id: keep.entity_id.clone(),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            Ok(Action {
                summary: format!("Merge {} into {}", name(&other), name(&keep)),
                requests,
            })
        }
        "split_track" => {
            let keep = entity(p, &text("track"), Template::Track, "track")?;
            let member = entity(p, &text("member"), Template::Track, "track")?;
            if member
                .correlation
                .as_ref()
                .is_none_or(|c| c.primary_entity_id != keep.entity_id)
            {
                return Err(format!(
                    "{} isn't merged into {}",
                    name(&member),
                    name(&keep)
                ));
            }
            let v = Entity {
                correlation: Some(Correlation {
                    primary_entity_id: String::new(),
                    decorrelated_from: keep.entity_id.clone(),
                }),
                ..Default::default()
            };
            one(
                format!("Split {} out of {}", name(&member), name(&keep)),
                correct(&member.entity_id, "correlation", v),
            )
        }
        "create_team" => {
            let team_name = text("name").to_uppercase();
            if team_name.is_empty() {
                return Err("A team needs a name".into());
            }
            let members = members(p, &list("members"), None)?;
            if members.is_empty() {
                return Err("A team needs members".into());
            }
            let names: Vec<String> = members.iter().map(|id| p.name_of(id)).collect();
            one(
                format!("Make team {team_name} of {}", names.join(", ")),
                publish(team_entity(&new_id("t"), &team_name, members)),
            )
        }
        "change_team" => {
            let t = entity(p, &text("team"), Template::Team, "team")?;
            let mut ids: Vec<String> = t.team.clone().unwrap_or_default().member_ids;
            let mut what = Vec::new();
            for id in members(p, &list("add"), Some(&t.entity_id))? {
                if !ids.contains(&id) {
                    what.push(format!("add {}", p.name_of(&id)));
                    ids.push(id);
                }
            }
            for key in list("remove") {
                let id = asset_id(p, &key)?;
                if ids.contains(&id) {
                    what.push(format!("take out {}", p.name_of(&id)));
                    ids.retain(|m| m != &id);
                }
            }
            let mut team_name = name(&t);
            if !text("name").is_empty() {
                team_name = text("name").to_uppercase();
                what.push(format!("rename it {team_name}"));
            }
            if what.is_empty() {
                return Err("Nothing to change".into());
            }
            one(
                format!("Team {}: {}", name(&t), what.join(", ")),
                publish(team_entity(&t.entity_id, &team_name, ids)),
            )
        }
        "disband_team" => {
            let t = entity(p, &text("team"), Template::Team, "team")?;
            one(
                format!("Disband team {}", name(&t)),
                Body::DeleteEntity(DeleteEntity {
                    entity_id: t.entity_id.clone(),
                }),
            )
        }
        "create_rule" => {
            let z = entity(p, &text("zone"), Template::Geo, "zone")?;
            let (hostile_only, air_only) = (
                input["hostile_only"].as_bool().unwrap_or(false),
                input["air_only"].as_bool().unwrap_or(false),
            );
            let mut which = vec![];
            if hostile_only {
                which.push("hostile");
            }
            if air_only {
                which.push("airborne");
            }
            let which = if which.is_empty() {
                "any track".to_string()
            } else {
                format!("a {} track", which.join(", "))
            };
            let responder = match text("responder") {
                r if r.is_empty() => None,
                r => match p.find(&r) {
                    Some(Found::Entity(e))
                        if matches!(template(e), Template::Asset | Template::Team) =>
                    {
                        Some(e)
                    }
                    _ => return Err(format!("No asset or team called {r}")),
                },
            };
            let who = responder.map_or("the nearest asset".to_string(), name);
            let rule = Rule {
                zone_id: z.entity_id.clone(),
                hostile_only,
                air_only,
                enabled: true,
                responder_id: responder.map(|e| e.entity_id.clone()).unwrap_or_default(),
                ..Default::default()
            };
            one(
                format!(
                    "Rule on {}: {which} entering sends {who} to investigate",
                    name(&z)
                ),
                publish(rule_entity(&new_id("r"), rule)),
            )
        }
        "switch_rule" | "delete_rule" => {
            let z = entity(p, &text("zone"), Template::Geo, "zone")?;
            let rules: Vec<&Entity> = p
                .of(Template::Rule)
                .into_iter()
                .filter(|r| r.rule.as_ref().is_some_and(|x| x.zone_id == z.entity_id))
                .collect();
            if rules.is_empty() {
                return Err(format!("{} has no rule", name(&z)));
            }
            if tool == "delete_rule" {
                let requests = rules
                    .iter()
                    .map(|r| {
                        Body::DeleteEntity(DeleteEntity {
                            entity_id: r.entity_id.clone(),
                        })
                    })
                    .collect();
                return Ok(Action {
                    summary: format!("Delete the rule on {}", name(&z)),
                    requests,
                });
            }
            let on = input["on"].as_bool().ok_or("Say on: true or false")?;
            let requests = rules
                .iter()
                .map(|r| {
                    let x = r.rule.clone().unwrap_or_default();
                    publish(rule_entity(&r.entity_id, Rule { enabled: on, ..x }))
                })
                .collect();
            Ok(Action {
                summary: format!(
                    "Switch the rule on {} {}",
                    name(&z),
                    if on { "on" } else { "off" }
                ),
                requests,
            })
        }
        "acknowledge_alerts" => {
            let about = text("about");
            let all = input["all"].as_bool().unwrap_or(false);
            if about.is_empty() && !all {
                return Err("Say what the alerts are about, or all".into());
            }
            let waiting: Vec<_> = p
                .alerts
                .values()
                .filter(|a| !a.acknowledged && a.cleared_time.is_none())
                .filter(|a| {
                    all || a.subject_name.eq_ignore_ascii_case(&about)
                        || p.name_of(&a.zone_id).eq_ignore_ascii_case(&about)
                })
                .collect();
            if waiting.is_empty() {
                return Err("No alerts waiting for that".into());
            }
            let summary = if all {
                format!("Acknowledge all {} alerts", waiting.len())
            } else {
                format!("Acknowledge {} alerts about {about}", waiting.len())
            };
            let requests = waiting
                .iter()
                .map(|a| {
                    Body::AcknowledgeAlert(AcknowledgeAlert {
                        alert_id: a.alert_id.clone(),
                    })
                })
                .collect();
            Ok(Action { summary, requests })
        }
        _ => Err(format!("No tool called {tool}")),
    }
}

/// Sends an approved change, for the operator `asker`, and says how it went, with the ids the node
/// gave what it made (an order's, a team order's).
pub async fn carry_out(
    link: &Link,
    asker: &str,
    action: Action,
) -> Result<(String, Vec<String>), String> {
    let mut left = Vec::new();
    let mut made = Vec::new();
    for body in action.requests {
        match link.request_for(body, asker).await? {
            Down::Accepted(a) => {
                made.push(a.id);
                left.extend(a.left_out.into_iter().map(|l| (l.asset_id, l.why)));
            }
            _ => return Err("the node answered something else".into()),
        }
    }
    let mut out = format!("Done: {}.", action.summary);
    if !left.is_empty() {
        let p = link.picture.lock().expect("picture");
        let who: Vec<String> = left
            .iter()
            .map(|(id, why)| format!("{} ({why})", p.name_of(id)))
            .collect();
        out.push_str(&format!(" Left out: {}.", who.join(", ")));
    }
    Ok((out, made))
}

/// A job for an asset's own agent (NODE_AGENT_PLAN step 4): what is wanted and its limits, which the asset's agent
/// carries out on its own node, on through a lost link.
fn give_job(p: &Picture, input: &Value) -> Result<Action, String> {
    let to = input["to"].as_str().unwrap_or_default().trim();
    let who = match p.find(to) {
        Some(Found::Entity(e)) if template(e) == Template::Asset => e,
        _ => return Err(format!("No asset called {to}")),
    };
    let intent = input["intent"].as_str().unwrap_or_default().trim();
    if intent.is_empty() {
        return Err("Say what the job is for".into());
    }
    let area = match input["area"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(a) => Some(entity(p, a, Template::Geo, "zone")?),
        None => None,
    };
    let minutes = input["for_minutes"].as_f64().filter(|m| *m > 0.0);
    let until_ms = minutes.map_or(0, |m| now_ms() + (m * 60_000.0) as i64);
    let max_orders = input["max_orders"].as_u64().unwrap_or(0) as u32;
    let on_its_own = input["on_its_own"].as_bool().unwrap_or(false);
    let hold_at_end = input["hold_at_end"].as_bool().unwrap_or(false);
    let job = c2_node::pb::Job {
        intent: intent.to_string(),
        asset_ids: vec![who.entity_id.clone()],
        area_id: area.map(|z| z.entity_id.clone()).unwrap_or_default(),
        max_orders,
        until_ms,
        on_its_own,
        hold_at_end,
        succession: Vec::new(),
    };
    let order = CreateTask {
        assignee_id: who.entity_id.clone(),
        spec: Some(TaskSpec {
            spec: Some(task_spec::Spec::Job(job)),
        }),
        complete_before: (until_ms > 0).then(|| c2_node::tasks::timestamp(until_ms)),
        ..Default::default()
    };
    let mut bounds = Vec::new();
    if let Some(z) = area {
        bounds.push(format!("in {}", name(z)));
    }
    if max_orders > 0 {
        bounds.push(format!("at most {max_orders} orders"));
    }
    if let Some(m) = minutes {
        bounds.push(format!("for {m:.0} min"));
        bounds.push(
            if hold_at_end {
                "then hold"
            } else {
                "then home"
            }
            .into(),
        );
    }
    bounds.push(
        if on_its_own {
            "on its own"
        } else {
            "asking each"
        }
        .into(),
    );
    Ok(Action {
        summary: format!("{}: Job: {intent} ({})", name(who), bounds.join(" · ")),
        requests: vec![Body::CreateTask(order)],
    })
}

fn give_order(p: &Picture, input: &Value) -> Result<Action, String> {
    let to = input["to"].as_str().unwrap_or_default().trim();
    let who = match p.find(to) {
        Some(Found::Entity(e)) if matches!(template(e), Template::Asset | Template::Team) => e,
        _ => return Err(format!("No asset or team called {to}")),
    };
    let target = input["target"].as_str().unwrap_or_default().trim();
    use task_spec::Spec;
    let (spec, what) = match input["order"].as_str().unwrap_or_default() {
        "move_to" => {
            let pt = place(p, target, input)?;
            (
                Spec::MoveTo(c2_node::pb::MoveTo {
                    point: Some(pt.clone()),
                }),
                format!("Move to {}", place_text(target, &pt)),
            )
        }
        "hold" => (Spec::Hold(c2_node::pb::Hold {}), "Hold".to_string()),
        "orbit" => {
            let pt = place(p, target, input)?;
            let catalog = who.task_catalog.clone().unwrap_or_default();
            let radius_m = input["radius_m"]
                .as_f64()
                .unwrap_or(if catalog.orbit_radius_m > 0.0 {
                    catalog.orbit_radius_m
                } else {
                    800.0
                });
            let spec = Spec::Orbit(c2_node::pb::Orbit {
                center: Some(pt.clone()),
                radius_m,
                ..Default::default()
            });
            (
                spec,
                format!("Orbit {} at {radius_m:.0} m", place_text(target, &pt)),
            )
        }
        "investigate" => {
            // A track, or a point someone marked: both are somewhere to go and look.
            let t = entity(p, target, Template::Track, "track")
                .or_else(|_| entity(p, target, Template::Point, "track or point"))?;
            (
                Spec::Investigate(c2_node::pb::Investigate {
                    track_id: t.entity_id.clone(),
                    track_name: name(t),
                }),
                format!("Investigate {}", name(t)),
            )
        }
        "search" => {
            let z = entity(p, target, Template::Geo, "zone")?;
            (
                Spec::Search(c2_node::pb::Search {
                    zone_id: z.entity_id.clone(),
                    zone_name: name(z),
                    ..Default::default()
                }),
                format!("Search {}", name(z)),
            )
        }
        "return_to_base" => (
            Spec::ReturnToBase(c2_node::pb::ReturnToBase {}),
            "Return to base".to_string(),
        ),
        "engage" => {
            return Err("Engage is the operator's alone: tell them, and let them give it".into());
        }
        other => return Err(format!("No order called {other}")),
    };
    let (start, end) = times(input, now_ms())?;
    let mut when = when_text(start, end, now_ms());
    // The route's preset and settings, when given (ROUTE_PLANNING_PLAN step 5.2).
    let plan = (input["preset"].as_str().is_some_and(|x| !x.trim().is_empty()) || input["settings"].is_object())
        .then(|| crate::route::plan_from(input, None, now_ms()))
        .transpose()?;
    if let Some(plan) = &plan {
        when.push_str(&format!(" · route {}", crate::route::plan_text(plan)));
    }
    let order = CreateTask {
        assignee_id: who.entity_id.clone(),
        spec: Some(TaskSpec { spec: Some(spec) }),
        start_time: start.map(c2_node::tasks::timestamp),
        complete_before: end.map(c2_node::tasks::timestamp),
        plan,
        ..Default::default()
    };
    let whose = if template(who) == Template::Team {
        format!("Team {}", name(who))
    } else {
        name(who)
    };
    Ok(Action {
        summary: format!("{whose}: {what}{when}"),
        requests: vec![Body::CreateTask(order)],
    })
}

/// An order given again with another route (ROUTE_PLANNING_PLAN step 5.2): the same order, from where its asset is now,
/// on its own plan with an option's settings or the ones given. The node judges it against the agent's authority.
fn set_route(p: &Picture, input: &Value) -> Result<Action, String> {
    let key = input["order"].as_str().unwrap_or_default().trim();
    let t = crate::route::order(p, key)?;
    let mut plan = crate::route::plan_from(input, t.plan.as_ref(), now_ms())?;
    if let Some(label) = input["option"].as_str().map(str::trim).filter(|l| !l.is_empty()) {
        let route = t.route.as_ref().ok_or("The order has no route with options")?;
        let o = route
            .options
            .iter()
            .find(|o| o.label.eq_ignore_ascii_case(label))
            .ok_or_else(|| {
                let labels: Vec<&str> = route.options.iter().map(|o| o.label.as_str()).collect();
                format!("No option {label}: it has {}", labels.join(", "))
            })?;
        if o.points.is_empty() {
            return Err(format!("{} has no route: {}", o.label, o.note));
        }
        plan.settings.extend(o.settings.iter().map(|(k, v)| (k.clone(), *v)));
    }
    if Some(&plan) == t.plan.as_ref() {
        return Err("That is the route it has: say an option or the settings to change".into());
    }
    // An order already under way goes on from where the asset is: a move to the same B.
    let moving = matches!(t.spec.as_ref().and_then(|s| s.spec.as_ref()), Some(task_spec::Spec::MoveTo(_)) | None);
    let spec = match crate::route::order_b(t) {
        Some(b) if moving => Some(TaskSpec { spec: Some(task_spec::Spec::MoveTo(c2_node::pb::MoveTo { point: Some(b) })) }),
        _ => t.spec.clone(),
    };
    let order = CreateTask {
        assignee_id: t.assignee_id.clone(),
        spec,
        start_time: t.start_time.clone().filter(|s| c2_node::tasks::ms(s) > now_ms()),
        complete_before: t.complete_before.clone(),
        plan: Some(plan.clone()),
        parent_task_id: t.parent_task_id.clone(),
        ..Default::default()
    };
    let number = if t.name.is_empty() { t.task_id.clone() } else { t.name.clone() };
    Ok(Action {
        summary: format!("{}: {number} again, route {}", p.name_of(&t.assignee_id), crate::route::plan_text(&plan)),
        requests: vec![Body::CreateTask(order)],
    })
}

/// An order's start and end as the model gave them, in ms: minutes from now or exact UTC times, the
/// end counted from the start. `None` is now, or until done.
fn times(input: &Value, now: i64) -> Result<(Option<i64>, Option<i64>), String> {
    let exact = |k: &str| -> Result<Option<i64>, String> {
        match input[k].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            None => Ok(None),
            Some(s) => parse_utc(s)
                .map(Some)
                .ok_or(format!("{k} isn't a time: write it as 2026-11-02T06:00Z")),
        }
    };
    let start = match exact("start_at")? {
        Some(t) if t <= now => return Err("start_at is in the past".into()),
        Some(t) => Some(t),
        None => input["start_in_minutes"]
            .as_f64()
            .filter(|m| *m > 0.0)
            .map(|m| now + (m * 60_000.0) as i64),
    };
    let from = start.unwrap_or(now);
    let end = match exact("end_at")? {
        Some(t) if t <= from => return Err("end_at is before the start".into()),
        Some(t) => Some(t),
        None => input["for_minutes"]
            .as_f64()
            .filter(|m| *m > 0.0)
            .map(|m| from + (m * 60_000.0) as i64),
    };
    Ok((start, end))
}

/// ", starting 2026-11-02T06:00Z (in 15 h 12 min), until 2026-11-02T08:00Z", for a summary.
fn when_text(start: Option<i64>, end: Option<i64>, now: i64) -> String {
    let utc = c2_node::tasks::utc_minute;
    let mut when = String::new();
    if let Some(s) = start {
        let left = crate::picture::duration(((s - now) / 1000) as f64);
        when.push_str(&format!(", starting {} (in {left})", utc(s)));
    }
    if let Some(e) = end {
        when.push_str(&format!(", until {}", utc(e)));
    }
    when
}

/// "2026-11-02T06:00Z", with seconds or not, or an offset ("+01:00") in place of Z: ms since the epoch.
pub fn parse_utc(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, rest) = s.split_once(['T', ' '])?;
    let mut d = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, mo, day) = (d.next()??, d.next()??, d.next()??);
    let (clock, offset_min) = if let Some(c) = rest.strip_suffix(['Z', 'z']) {
        (c, 0)
    } else {
        let at = rest.rfind(['+', '-'])?;
        let (c, off) = rest.split_at(at);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let (oh, om) = off[1..].split_once(':').unwrap_or((&off[1..], "0"));
        (
            c,
            sign * (oh.parse::<i64>().ok()? * 60 + om.parse::<i64>().ok()?),
        )
    };
    let mut t = clock.split(':').map(|x| x.parse::<i64>().ok());
    let (h, mi) = (t.next()??, t.next()??);
    let sec = t.next().flatten().unwrap_or(0);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&day) || h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    // A civil date to days since 1970-01-01 (Howard Hinnant's algorithm).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 86_400 + h * 3_600 + mi * 60 + sec) - offset_min * 60) * 1_000)
}

/// Moves an order for later: an asset's next one, a team's, or one by its number.
fn reschedule_order(p: &Picture, input: &Value) -> Result<Action, String> {
    let key = input["of"].as_str().unwrap_or_default().trim();
    let not_started = |t: &&c2_node::pb::Task| t.status() == c2_node::pb::TaskStatus::Scheduled;
    let (id, what) = match p.find(key) {
        Some(Found::Order(t)) if not_started(&t) => (t.task_id.clone(), t.name.clone()),
        Some(Found::Order(t)) => {
            return Err(format!(
                "{} has started: stop it or give a new order",
                t.name
            ));
        }
        Some(Found::Entity(e)) if template(e) == Template::Team => {
            let share = p
                .tasks
                .values()
                .filter(|t| t.team_id == e.entity_id)
                .find(not_started)
                .ok_or(format!("{} has no order for later", name(e)))?;
            (
                share.parent_task_id.clone(),
                format!("Team {}'s order", name(e)),
            )
        }
        Some(Found::Entity(e)) => {
            let next = p
                .tasks
                .values()
                .filter(|t| t.assignee_id == e.entity_id)
                .filter(not_started)
                .min_by_key(|t| t.start_time.as_ref().map(c2_node::tasks::ms))
                .ok_or(format!("{} has no order for later", name(e)))?;
            (next.task_id.clone(), format!("{}'s {}", name(e), next.name))
        }
        None => return Err(format!("Nothing called {key}")),
    };
    let now = now_ms();
    let (start, end) = times(input, now)?;
    let when = match start {
        None => format!(", starting now{}", when_text(None, end, now)),
        Some(_) => when_text(start, end, now),
    };
    Ok(Action {
        summary: format!("Move {what}{when}"),
        requests: vec![Body::RescheduleTask(c2_node::pb::RescheduleTask {
            task_id: id,
            start_time: start.map(c2_node::tasks::timestamp),
            complete_before: end.map(c2_node::tasks::timestamp),
        })],
    })
}

fn stop_order(p: &Picture, key: &str) -> Result<Action, String> {
    let live: Vec<_> = match p.find(key) {
        Some(Found::Order(t)) => vec![t],
        Some(Found::Entity(e)) if template(e) == Template::Team => p
            .tasks
            .values()
            .filter(|t| t.team_id == e.entity_id && is_live(t))
            .collect(),
        Some(Found::Entity(e)) => p.order_of(&e.entity_id).into_iter().collect(),
        None => return Err(format!("Nothing called {key}")),
    };
    if live.is_empty() {
        return Err(format!("{key} has no order running"));
    }
    let requests = live
        .iter()
        .map(|t| {
            Body::CancelTask(CancelTask {
                task_id: t.task_id.clone(),
            })
        })
        .collect();
    let what = live
        .first()
        .map(|t| crate::picture::spec_text(p, t))
        .unwrap_or_default();
    Ok(Action {
        summary: format!("Stop {key}'s order ({what})"),
        requests,
    })
}

fn entity<'a>(p: &'a Picture, key: &str, t: Template, what: &str) -> Result<&'a Entity, String> {
    match p.find(key) {
        Some(Found::Entity(e)) if template(e) == t => Ok(e),
        _ => Err(format!("No {what} called {key}")),
    }
}

fn asset_id(p: &Picture, key: &str) -> Result<String, String> {
    entity(p, key, Template::Asset, "asset").map(|e| e.entity_id.clone())
}

/// The assets named, each in no other team than `team`.
fn members(p: &Picture, keys: &[String], team: Option<&str>) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    for key in keys {
        let id = asset_id(p, key)?;
        if let Some(other) = p.of(Template::Team).into_iter().find(|t| {
            Some(t.entity_id.as_str()) != team
                && t.team.as_ref().is_some_and(|m| m.member_ids.contains(&id))
        }) {
            return Err(format!(
                "{key} is already in team {}: take it out first",
                name(other)
            ));
        }
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// A place: a named thing's position, or lat and lon.
fn place(p: &Picture, key: &str, input: &Value) -> Result<LatLon, String> {
    if !key.is_empty() {
        return match p.find(key) {
            Some(Found::Entity(e)) => position(e)
                .map(|(lat_deg, lon_deg)| LatLon { lat_deg, lon_deg })
                .ok_or(format!("{key} has no position")),
            // Coordinates written as the place: "31.72, -7.25".
            _ => crate::picture::coords(key)
                .map(|(lat_deg, lon_deg)| LatLon { lat_deg, lon_deg })
                .ok_or(format!("Nothing called {key}: give a name, or lat and lon")),
        };
    }
    match (input["lat"].as_f64(), input["lon"].as_f64()) {
        (Some(lat), Some(lon))
            if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) =>
        {
            Ok(LatLon {
                lat_deg: lat,
                lon_deg: lon,
            })
        }
        _ => Err("Give a place: a target name, or lat and lon".into()),
    }
}

fn place_text(key: &str, pt: &LatLon) -> String {
    if key.is_empty() {
        format!("{:.4}, {:.4}", pt.lat_deg, pt.lon_deg)
    } else {
        key.to_string()
    }
}

fn zone_kind(k: &str) -> Result<ZoneKind, String> {
    match k {
        "keep_in" => Ok(ZoneKind::KeepIn),
        "keep_out" => Ok(ZoneKind::KeepOut),
        "watch" => Ok(ZoneKind::Watch),
        "loiter" => Ok(ZoneKind::Loiter),
        other => Err(format!(
            "No zone kind called {other}: keep_in, keep_out, watch or loiter"
        )),
    }
}

fn kind_text(k: ZoneKind) -> &'static str {
    match k {
        ZoneKind::KeepIn => "a keep-in",
        ZoneKind::KeepOut => "a keep-out",
        ZoneKind::Watch => "a watch",
        ZoneKind::Loiter => "a loiter",
        ZoneKind::Unspecified => "an",
    }
}

fn new_id(prefix: &str) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!(
        "{prefix}-agent-{}-{}",
        now_ms(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

fn publish(e: Entity) -> Body {
    Body::PublishEntity(PublishEntity { entity: Some(e) })
}

fn correct(id: &str, field_path: &str, value: Entity) -> Body {
    Body::OverrideEntity(OverrideEntity {
        entity_id: id.to_string(),
        field_path: field_path.to_string(),
        value: Some(value),
        ..Default::default()
    })
}

fn base(id: &str, t: Template, name: &str) -> Entity {
    Entity {
        entity_id: id.to_string(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology {
            template: t as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: name.to_string(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn zone_entity(id: &str, name: &str, kind: ZoneKind, shape: geo_shape::Shape) -> Entity {
    Entity {
        geo_shape: Some(GeoShape { shape: Some(shape) }),
        geo_details: Some(GeoDetails {
            zone_kind: kind as i32,
            ..Default::default()
        }),
        ..base(id, Template::Geo, name)
    }
}

fn team_entity(id: &str, name: &str, member_ids: Vec<String>) -> Entity {
    Entity {
        team: Some(Team { member_ids }),
        ..base(id, Template::Team, name)
    }
}

/// A rule as published: always Investigate, the one order a rule gives.
fn rule_entity(id: &str, rule: Rule) -> Entity {
    Entity {
        rule: Some(Rule {
            response: TaskType::Investigate as i32,
            ..rule
        }),
        ..base(id, Template::Rule, "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c2_node::pb::{Location, Position, TaskCatalog};

    fn picture() -> Picture {
        let mut p = Picture::default();
        let mut asset = base("a2", Template::Asset, "BRAVO-2");
        asset.no_expiry = false;
        asset.location = Some(Location {
            position: Some(Position {
                lat_deg: 31.05,
                lon_deg: -7.9,
                ..Default::default()
            }),
            ..Default::default()
        });
        asset.task_catalog = Some(TaskCatalog {
            orbit_radius_m: 600.0,
            ..Default::default()
        });
        p.entities.insert("a2".into(), asset);
        let mut track = base("t3", Template::Track, "TRK-003");
        track.location = Some(Location {
            position: Some(Position {
                lat_deg: 31.04,
                lon_deg: -7.91,
                ..Default::default()
            }),
            ..Default::default()
        });
        p.entities.insert("t3".into(), track);
        p
    }

    #[test]
    fn a_circle_zone_round_a_named_place_is_one_publish_said_in_one_line() {
        let a = prepare(
            &picture(),
            "create_zone",
            &json!({"name": "no-fly", "kind": "keep_out", "centre": "TRK-003", "radius_m": 500}),
        )
        .unwrap();
        assert_eq!(
            a.summary,
            "Draw a keep-out zone NO-FLY: a 500 m circle round 31.0400, -7.9100"
        );
        let Body::PublishEntity(PublishEntity { entity: Some(e) }) = &a.requests[0] else {
            panic!("not a publish")
        };
        assert_eq!(
            e.geo_details.as_ref().unwrap().zone_kind(),
            ZoneKind::KeepOut
        );
        assert!(
            matches!(e.geo_shape.as_ref().unwrap().shape, Some(geo_shape::Shape::Circle(ref c)) if c.radius_m == 500.0)
        );
    }

    #[test]
    fn an_orbit_takes_the_assets_own_radius_and_engage_is_refused() {
        let a = prepare(
            &picture(),
            "give_order",
            &json!({"to": "bravo-2", "order": "orbit", "target": "TRK-003", "for_minutes": 10}),
        )
        .unwrap();
        assert!(
            a.summary
                .starts_with("BRAVO-2: Orbit TRK-003 at 600 m, until "),
            "{}",
            a.summary
        );
        let Body::CreateTask(c) = &a.requests[0] else {
            panic!("not an order")
        };
        assert!(c.complete_before.is_some() && c.start_time.is_none());
        assert!(
            prepare(
                &picture(),
                "give_order",
                &json!({"to": "BRAVO-2", "order": "engage", "target": "TRK-003"})
            )
            .is_err()
        );
        assert!(
            prepare(
                &picture(),
                "give_order",
                &json!({"to": "NOBODY", "order": "hold"})
            )
            .is_err()
        );
    }

    #[test]
    fn an_exact_time_in_utc_reads_with_or_without_seconds_or_an_offset() {
        let t = 1_793_599_200_000; // 2026-11-02T06:00Z
        assert_eq!(parse_utc("2026-11-02T06:00Z"), Some(t));
        assert_eq!(parse_utc("2026-11-02T06:00:30Z"), Some(t + 30_000));
        assert_eq!(parse_utc("2026-11-02 07:00+01:00"), Some(t));
        assert_eq!(parse_utc("2024-02-29T23:59Z"), Some(1_709_251_140_000));
        assert_eq!(parse_utc("2026-13-02T06:00Z"), None);
        assert_eq!(parse_utc("tomorrow"), None);
    }

    #[test]
    fn an_order_for_later_at_an_exact_time_and_a_move_of_a_teams_order() {
        let mut p = picture();
        let now = now_ms();
        let start = c2_node::tasks::utc_minute(now + 3_600_000 + 60_000);
        let a = prepare(
            &p,
            "give_order",
            &json!({"to": "BRAVO-2", "order": "hold", "start_at": start, "for_minutes": 30}),
        )
        .unwrap();
        let Body::CreateTask(c) = &a.requests[0] else {
            panic!("not an order")
        };
        let s = c2_node::tasks::ms(c.start_time.as_ref().unwrap());
        assert_eq!(c2_node::tasks::utc_minute(s), start);
        assert_eq!(
            c2_node::tasks::ms(c.complete_before.as_ref().unwrap()),
            s + 1_800_000
        );
        assert!(
            a.summary.contains(&format!("starting {start} (in 1 h 0")),
            "{}",
            a.summary
        );
        let past = prepare(
            &p,
            "give_order",
            &json!({"to": "BRAVO-2", "order": "hold", "start_at": "2020-01-01T00:00Z"}),
        );
        assert_eq!(past.err().as_deref(), Some("start_at is in the past"));

        // A team with an order for later: moving the team moves the team's order.
        p.entities.insert(
            "hawk".into(),
            Entity {
                team: Some(Team {
                    member_ids: vec!["a2".into()],
                }),
                ..base("hawk", Template::Team, "HAWK")
            },
        );
        p.tasks.insert(
            "s1".into(),
            c2_node::pb::Task {
                task_id: "s1".into(),
                name: "TASK-007".into(),
                assignee_id: "a2".into(),
                team_id: "hawk".into(),
                parent_task_id: "team-ops-1-1".into(),
                status: c2_node::pb::TaskStatus::Scheduled as i32,
                ..Default::default()
            },
        );
        let moved = prepare(
            &p,
            "reschedule_order",
            &json!({"of": "HAWK", "start_in_minutes": 0}),
        )
        .unwrap();
        assert_eq!(moved.summary, "Move Team HAWK's order, starting now");
        let Body::RescheduleTask(r) = &moved.requests[0] else {
            panic!("not a move")
        };
        assert_eq!(r.task_id, "team-ops-1-1");
        assert!(r.start_time.is_none());
        let asset = prepare(
            &p,
            "reschedule_order",
            &json!({"of": "BRAVO-2", "start_at": start}),
        )
        .unwrap();
        assert!(
            asset
                .summary
                .starts_with("Move BRAVO-2's TASK-007, starting "),
            "{}",
            asset.summary
        );
    }
}
