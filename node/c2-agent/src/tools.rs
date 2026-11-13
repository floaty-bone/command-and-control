//! The agent's tools (AGENT_PLAN step 2: looking only). Each answers in compact lines, never whole
//! entities, so a question costs what it needs. They take names or ids, as an operator would say
//! them, and the node's own judgement (who can take an order) comes from the node, not from here.

use c2_node::pb::{
    LatLon, Query, QueryHistory, Template, WhoCan, client_message::Body, query,
    server_message::Body as Down,
};
use serde_json::{Value, json};

use crate::link::Link;
use crate::model::ToolSpec;
use crate::picture::{self, Found, Picture, ago, is_live, name, now_ms, template};

pub fn specs() -> Vec<ToolSpec> {
    let filter = json!({"type": "string", "description": "Only rows containing this text, case aside: a name, \"air\", \"hostile\", \"offline\"…"});
    vec![
        ToolSpec {
            name: "briefing",
            description: "What needs the operator now: counts, every asset's problems, the orders running and the alerts not acknowledged. Start here for any general question.",
            schema: json!({"type": "object", "properties": {}}),
        },
        ToolSpec {
            name: "list_assets",
            description: "Our assets, one line each: name [id], kind, position, power, current order, problems.",
            schema: json!({"type": "object", "properties": {"filter": filter}}),
        },
        ToolSpec {
            name: "list_tracks",
            description: "Tracks our sensors hold (things not under our control), one line each: name [id], platform, disposition, flags, position, speed, last seen, who holds it.",
            schema: json!({"type": "object", "properties": {"filter": filter}}),
        },
        ToolSpec {
            name: "list_signals",
            description: "Emitters our receivers hear, perhaps never seen, one line each: name [id], frequency, strength, each asset's latest bearing, where it is if the bearings fix it, last heard.",
            schema: json!({"type": "object", "properties": {"filter": filter}}),
        },
        ToolSpec {
            name: "list_points",
            description: "Points marked as worth a look but not yet tracks (a sensor's glimpse, a TAK marker, an operator's mark), one line each: name [id], note, who marked it, where, open, tracked or dismissed. An asset can be sent to investigate one.",
            schema: json!({"type": "object", "properties": {"filter": filter}}),
        },
        ToolSpec {
            name: "list_zones",
            description: "Zones on the map: name [id], kind (keep-in, keep-out, watch, loiter), shape and where.",
            schema: json!({"type": "object", "properties": {}}),
        },
        ToolSpec {
            name: "list_teams",
            description: "Teams of assets that take one order between them: members and the team's order.",
            schema: json!({"type": "object", "properties": {}}),
        },
        ToolSpec {
            name: "list_alerts",
            description: "Alerts: level, what, where, when, whether acknowledged. Cleared ones only when asked.",
            schema: json!({"type": "object", "properties": {"include_cleared": {"type": "boolean"}}}),
        },
        ToolSpec {
            name: "list_orders",
            description: "Orders given to assets: number, asset, what, status, who gave it, when. Finished ones only when asked.",
            schema: json!({"type": "object", "properties": {"filter": filter, "include_finished": {"type": "boolean"}}}),
        },
        ToolSpec {
            name: "get",
            description: "Everything about one asset, track, zone, team or order, by name or id: for an asset its recent orders, for a zone what is inside it, for a team its members, for an order its history. Telemetry (gauges, attitude) only when asked for.",
            schema: json!({"type": "object", "properties": {
                "name": {"type": "string"},
                "telemetry": {"type": "boolean", "description": "Include an asset's gauges and attitude."}
            }, "required": ["name"]}),
        },
        ToolSpec {
            name: "identity",
            description: "Who one asset or track is, by name or id: its transponder codes (what it answered an interrogator, who asked and how long ago), what IFF suggests it is, whether it is in an emergency, starred or an exercise, the other names it goes by and its NATO symbol. A valid Mode 5 reply means a friend: the node refuses Engage on it.",
            schema: json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}),
        },
        ToolSpec {
            name: "who_can",
            description: "The node's judgement of which assets could take an order, each priced by its own node's route planner: best first by the assign weights (soonest on station by default). Each line: on station in (minutes), fuel or charge used and left once there (%), how long it could stay there and still get home with its reserve, seconds exposed to threats on the way; '~' marks a rough figure (a straight line at cruise, when no route could be planned in time). Then why the others can't. Investigate and engage need a track, search a zone; move_to and orbit a place (a name, or lat and lon).",
            schema: json!({"type": "object", "properties": {
                "order": {"type": "string", "enum": ["move_to", "hold", "orbit", "investigate", "engage", "search", "return_to_base"]},
                "target": {"type": "string", "description": "A track, zone, asset or other named place, or coordinates as \"31.72, -7.25\"."},
                "lat": {"type": "number"},
                "lon": {"type": "number"}
            }, "required": ["order"]}),
        },
        ToolSpec {
            name: "weather_at",
            description: "The weather the node holds at a place (a named thing, or lat and lon), by every model it holds: wind at the height and at the surface with its gust, temperature, cloud base, visibility, rain, icing, turbulence, thunderstorm risk, freezing level. Name an asset to read it at that asset's height and judge it against its wind and gust limits. `hours` ahead for later.",
            schema: json!({"type": "object", "properties": {
                "place": {"type": "string", "description": "A named asset, track, zone or point, or coordinates as \"31.72, -7.25\"; or give lat and lon."},
                "lat": {"type": "number"},
                "lon": {"type": "number"},
                "asset": {"type": "string", "description": "The asset that would fly there: its height and its limits."},
                "alt_m": {"type": "number", "description": "Metres above sea level, if not the asset's own height."},
                "hours": {"type": "number", "description": "Hours from now; 0 for now."}
            }}),
        },
        ToolSpec {
            name: "weather_along",
            description: "The weather along the straight way from an asset to a place (a named thing, or lat and lon), at the asset's height and timed at its cruise: the worst wind and gust and where, the headwind, the time in this wind, icing and turbulence, judged against the asset's wind and gust limits. Check it before sending an asset somewhere.",
            schema: json!({"type": "object", "properties": {
                "asset": {"type": "string"},
                "to": {"type": "string", "description": "A named asset, track, zone or point, or coordinates as \"31.72, -7.25\"; or give lat and lon."},
                "lat": {"type": "number"},
                "lon": {"type": "number"},
                "alt_m": {"type": "number", "description": "Metres above sea level, if not the asset's own height."}
            }, "required": ["asset"]}),
        },
        ToolSpec {
            name: "distance",
            description: "How far apart two named things are, the bearing from the first, and for an asset how long it would take at cruise.",
            schema: json!({"type": "object", "properties": {"from": {"type": "string"}, "to": {"type": "string"}}, "required": ["from", "to"]}),
        },
        ToolSpec {
            name: "trail",
            description: "Where an asset or track has been over the last minutes, from the group's gateway history.",
            schema: json!({"type": "object", "properties": {"name": {"type": "string"}, "minutes": {"type": "number"}}, "required": ["name"]}),
        },
    ]
    .into_iter()
    .chain(crate::route::specs())
    .collect()
}

/// Runs one tool. `Err` is said back to the model as a failed call, never thrown.
pub async fn run(link: &Link, name: &str, input: &Value) -> Result<String, String> {
    let text = |k: &str| input[k].as_str().unwrap_or_default().trim().to_string();
    let flag = |k: &str| input[k].as_bool().unwrap_or(false);
    match name {
        n if crate::route::NAMES.contains(&n) => crate::route::run(link, n, input).await,
        "who_can" => who_can(link, input).await,
        "weather_at" => crate::weather::weather_at(link, input).await,
        "weather_along" => crate::weather::weather_along(link, input).await,
        "trail" => {
            trail(
                link,
                &text("name"),
                input["minutes"].as_f64().unwrap_or(10.0),
            )
            .await
        }
        _ => {
            let p = link.picture.lock().expect("picture");
            let now = now_ms();
            match name {
                "briefing" => Ok(briefing(&p, now)),
                "list_assets" => Ok(rows(
                    p.of(Template::Asset)
                        .into_iter()
                        .map(|e| p.asset_line(e, now)),
                    &text("filter"),
                    "assets",
                )),
                "list_tracks" => Ok(rows(
                    p.of(Template::Track)
                        .into_iter()
                        .map(|e| p.track_line(e, now)),
                    &text("filter"),
                    "tracks",
                )),
                "list_points" => Ok(rows(
                    p.of(Template::Point)
                        .into_iter()
                        .map(|e| p.point_line(e, now)),
                    &text("filter"),
                    "points",
                )),
                "list_signals" => Ok(rows(
                    p.of(Template::Signal)
                        .into_iter()
                        .map(|e| p.signal_line(e, now)),
                    &text("filter"),
                    "signals",
                )),
                "list_zones" => Ok(rows(
                    p.of(Template::Geo).into_iter().map(|e| p.zone_line(e)),
                    "",
                    "zones",
                )),
                "list_teams" => Ok(rows(
                    p.of(Template::Team)
                        .into_iter()
                        .map(|e| p.team_line(e, now)),
                    "",
                    "teams",
                )),
                "list_alerts" => {
                    let mut alerts: Vec<_> = p
                        .alerts
                        .values()
                        .filter(|a| flag("include_cleared") || a.cleared_time.is_none())
                        .collect();
                    alerts.sort_by_key(|a| {
                        std::cmp::Reverse(a.raised_time.as_ref().map(|t| t.seconds))
                    });
                    Ok(rows(
                        alerts.into_iter().map(|a| p.alert_line(a, now)),
                        "",
                        "alerts",
                    ))
                }
                "list_orders" => {
                    let mut orders: Vec<_> = p
                        .tasks
                        .values()
                        .filter(|t| flag("include_finished") || is_live(t))
                        .collect();
                    orders.sort_by_key(|t| std::cmp::Reverse(picture::created(t)));
                    Ok(rows(
                        orders.into_iter().map(|t| p.order_line(t, now)),
                        &text("filter"),
                        "orders",
                    ))
                }
                "get" => get(&p, &text("name"), flag("telemetry"), now),
                "identity" => identity(&p, &text("name"), now),
                "distance" => distance(&p, &text("from"), &text("to")),
                _ => Err(format!("No tool called {name}")),
            }
        }
    }
}

/// The short line the operator sees for a step: what the agent looked at.
pub fn step_text(name: &str, input: &Value) -> String {
    let s = |k: &str| input[k].as_str().unwrap_or_default().to_string();
    let filtered = |what: &str| match s("filter") {
        f if f.is_empty() => format!("Listed {what}"),
        f => format!("Listed {what} matching \"{f}\""),
    };
    match name {
        n if crate::route::NAMES.contains(&n) => crate::route::step_text(n, input),
        "briefing" => "Read the briefing".into(),
        "list_assets" => filtered("assets"),
        "list_tracks" => filtered("tracks"),
        "list_signals" => filtered("signals"),
        "list_points" => filtered("points"),
        "list_zones" => "Listed zones".into(),
        "list_teams" => "Listed teams".into(),
        "list_alerts" => "Listed alerts".into(),
        "list_orders" => filtered("orders"),
        "get" if input["telemetry"].as_bool() == Some(true) => {
            format!("Looked at {} and its telemetry", s("name"))
        }
        "get" => format!("Looked at {}", s("name")),
        "identity" => format!("Looked at who {} is", s("name")),
        "who_can" => {
            let order = s("order").replace('_', " ");
            match s("target") {
                t if t.is_empty() => format!("Asked the node who can {order}"),
                t => format!("Asked the node who can {order} {t}"),
            }
        }
        "distance" => format!("Measured {} to {}", s("from"), s("to")),
        "weather_at" => {
            let place = match (s("place"), input["lat"].as_f64(), input["lon"].as_f64()) {
                (p, _, _) if !p.is_empty() => p,
                (_, Some(lat), Some(lon)) => format!("{lat:.3}, {lon:.3}"),
                _ => s("asset"),
            };
            format!("Read the weather at {place}")
        }
        "weather_along" => {
            let to = match (s("to"), input["lat"].as_f64(), input["lon"].as_f64()) {
                (t, _, _) if !t.is_empty() => t,
                (_, Some(lat), Some(lon)) => format!("{lat:.3}, {lon:.3}"),
                _ => "?".into(),
            };
            format!("Read the weather from {} to {to}", s("asset"))
        }
        "trail" => format!("Read {}'s trail", s("name")),
        _ => name.to_string(),
    }
}

/// Who one thing is (IDENTITY_PLAN step 6): its codes and what follows from them, its flags, its other names.
fn identity(p: &Picture, key: &str, now: i64) -> Result<String, String> {
    use c2_node::identity as id;
    use c2_node::pb::{AltIdType, InterrogationResponse};
    let Some(picture::Found::Entity(e)) = p.find(key) else {
        return Err(format!("Nothing called {key}"));
    };
    let mut out = vec![format!("{} [{}]", name(e), e.entity_id)];
    match (&e.transponder_codes, id::asked(e, now)) {
        (Some(t), Some((_, age))) => {
            let reply = match t.mode5.as_ref().map(|m| m.mode5_interrogation_response()) {
                Some(InterrogationResponse::Correct) => "valid (a friend)",
                Some(InterrogationResponse::Incorrect) => "failed authentication",
                _ => "no reply",
            };
            out.push(format!(
                "IFF: asked by {} {} ago{}; Mode 5 {reply}",
                p.name_of(&t.interrogated_by),
                ago(now, now - age),
                if age > id::FRESH_MS { " (stale)" } else { "" },
            ));
            if t.mode3 != 0 {
                out.push(format!("Mode 3/A {}", id::squawk(t.mode3)));
            }
            if let Some(s) = t.mode_s.as_ref() {
                out.push(format!(
                    "Mode S {:06X}{}",
                    s.address,
                    if s.id.is_empty() {
                        String::new()
                    } else {
                        format!(", flight {}", s.id)
                    }
                ));
            }
        }
        (Some(t), None) => {
            out.push("Its own transponder (it says what it is; nobody asked it)".into());
            if t.mode3 != 0 {
                out.push(format!("Mode 3/A {}", id::squawk(t.mode3)));
            }
        }
        _ => out.push("Never asked by an interrogator: nothing heard".into()),
    }
    if id::friendly_reply(e, now) {
        out.push("A friend's reply: the node refuses Engage on it".into());
    }
    if let Some(d) = id::suggestion(e, now) {
        let mut called = e.clone();
        called.mil_view.get_or_insert_default().disposition = d as i32;
        out.push(format!(
            "IFF suggests {} (it is called {})",
            picture::disposition(&called),
            picture::disposition(e)
        ));
    }
    if id::mismatch(e, now) {
        out.push("WARNING: a friend's reply on a track called hostile or suspicious".into());
    }
    if let Some(em) = id::emergency(e) {
        out.push(format!("EMERGENCY: {}", em.detail()));
    }
    if let Some(i) = &e.indicators {
        let flags: Vec<&str> = [
            (i.starred, "starred"),
            (i.exercise, "exercise"),
            (i.simulated, "simulated"),
        ]
        .into_iter()
        .filter_map(|(on, f)| on.then_some(f))
        .collect();
        if !flags.is_empty() {
            out.push(format!("Marked {}", flags.join(", ")));
        }
    }
    let alt: Vec<String> = e
        .aliases
        .iter()
        .flat_map(|a| &a.alternate_ids)
        .map(|a| {
            let what = match a.r#type() {
                AltIdType::Icao => "ICAO",
                AltIdType::FlightId => "flight",
                AltIdType::TakUid => "TAK uid",
                AltIdType::LatticeId => "Lattice id",
                AltIdType::SerialNumber => "serial",
                AltIdType::Link16TrackNumber => "Link 16",
                AltIdType::Unspecified => "id",
            };
            format!("{what} {}", a.id)
        })
        .collect();
    if !alt.is_empty() {
        out.push(format!("Also known as: {}", alt.join(", ")));
    }
    out.push(format!("NATO symbol {}", c2_node::symbology::of(e)));
    Ok(out.join("\n"))
}

fn rows(lines: impl Iterator<Item = String>, filter: &str, what: &str) -> String {
    let f = filter.to_lowercase();
    let lines: Vec<String> = lines
        .filter(|l| f.is_empty() || l.to_lowercase().contains(&f))
        .collect();
    if lines.is_empty() {
        return format!("No {what}.");
    }
    format!("{} {what}:\n{}", lines.len(), lines.join("\n"))
}

fn briefing(p: &Picture, now: i64) -> String {
    let assets = p.of(Template::Asset);
    let tracks = p.of(Template::Track);
    let offline = assets
        .iter()
        .filter(|e| c2_node::capable::is_offline(e))
        .count();
    let hostile = tracks
        .iter()
        .filter(|e| picture::disposition(e) == "hostile")
        .count();
    let signals = p.of(Template::Signal);
    let located = signals
        .iter()
        .filter(|e| e.signal.as_ref().is_some_and(|s| s.fixed))
        .count();
    // The time, for orders given for later: the model has no clock of its own.
    let mut out = vec![format!(
        "{} assets ({offline} offline), {} tracks ({hostile} hostile), {} signals ({located} located), {} zones, {} teams. Now {}.",
        assets.len(),
        tracks.len(),
        signals.len(),
        p.of(Template::Geo).len(),
        p.of(Template::Team).len(),
        c2_node::tasks::utc_minute(now)
    )];
    // An emergency before anything else: someone may need help now (IDENTITY_PLAN step 4).
    let emergencies: Vec<String> = assets
        .iter()
        .chain(tracks.iter())
        .filter_map(|e| {
            let em = c2_node::identity::emergency(e)?;
            Some(format!("- {} [{}]: {}", name(e), e.entity_id, em.detail()))
        })
        .collect();
    if !emergencies.is_empty() {
        out.insert(
            0,
            format!("EMERGENCIES, first:\n{}", emergencies.join("\n")),
        );
    }
    let problems: Vec<String> = assets
        .iter()
        .filter_map(|e| {
            Some(format!(
                "- {}: {}",
                name(e),
                Some(p.problems_text(e, now)).filter(|t| !t.is_empty())?
            ))
        })
        .collect();
    out.push(if problems.is_empty() {
        "No asset has a problem.".into()
    } else {
        format!("Problems:\n{}", problems.join("\n"))
    });
    let mut orders: Vec<_> = p.tasks.values().filter(|t| is_live(t)).collect();
    orders.sort_by_key(|t| std::cmp::Reverse(picture::created(t)));
    out.push(match orders.is_empty() {
        true => "No orders running.".into(),
        false => format!(
            "Orders running:\n{}",
            orders
                .iter()
                .map(|t| format!("- {}", p.order_line(t, now)))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    });
    let alerts: Vec<String> = p
        .alerts
        .values()
        .filter(|a| a.cleared_time.is_none() && !a.acknowledged)
        .map(|a| format!("- {}", p.alert_line(a, now)))
        .collect();
    out.push(if alerts.is_empty() {
        "No alerts waiting.".into()
    } else {
        format!("Alerts not acknowledged:\n{}", alerts.join("\n"))
    });
    out.join("\n")
}

fn get(p: &Picture, key: &str, telemetry: bool, now: i64) -> Result<String, String> {
    let found = p.find(key).ok_or_else(|| format!("Nothing called {key}"))?;
    let e = match found {
        Found::Order(t) => {
            let mut out = vec![p.order_line(t, now), "History:".into()];
            for h in &t.history {
                let when = h
                    .time
                    .as_ref()
                    .map(|t| ago(now, t.physical_ms as i64))
                    .unwrap_or_default();
                let what = format!("{:?}", h.kind()).to_lowercase().replace('_', " ");
                let detail = (!h.detail.is_empty())
                    .then(|| format!(": {}", h.detail))
                    .unwrap_or_default();
                out.push(format!("- {when} {what} by {}{detail}", h.by));
            }
            return Ok(out.join("\n"));
        }
        Found::Entity(e) => e,
    };
    let mut out = Vec::new();
    match template(e) {
        Template::Asset => {
            out.push(p.asset_line(e, now));
            let teams: Vec<String> = p
                .of(Template::Team)
                .into_iter()
                .filter(|t| {
                    t.team
                        .as_ref()
                        .is_some_and(|m| m.member_ids.contains(&e.entity_id))
                })
                .map(name)
                .collect();
            if !teams.is_empty() {
                out.push(format!("In team {}", teams.join(", ")));
            }
            let mut recent: Vec<_> = p
                .tasks
                .values()
                .filter(|t| t.assignee_id == e.entity_id)
                .collect();
            recent.sort_by_key(|t| std::cmp::Reverse(picture::created(t)));
            if !recent.is_empty() {
                out.push("Recent orders:".into());
                out.extend(
                    recent
                        .iter()
                        .take(4)
                        .map(|t| format!("- {}", p.order_line(t, now))),
                );
            }
            if let Some(c) = &e.task_catalog {
                let types: Vec<String> = c
                    .task_types()
                    .map(|t| c2_node::capable::label(t).to_string())
                    .collect();
                out.push(format!("Can be given: {}", types.join(", ")));
            }
            if telemetry {
                match &e.telemetry {
                    Some(t) => {
                        if let Some(a) = &t.attitude {
                            out.push(format!(
                                "Attitude: pitch {:.1}°, roll {:.1}°, climbing {:.1} m/s",
                                a.pitch_deg, a.roll_deg, a.vertical_speed_mps
                            ));
                        }
                        for r in &t.readings {
                            out.push(format!(
                                "- {} {}: {:.1} {}",
                                r.group, r.name, r.value, r.unit
                            ));
                        }
                    }
                    None => out.push("It reports no telemetry.".into()),
                }
            }
        }
        Template::Track => {
            out.push(p.track_line(e, now));
            if let Some(m) = e.media.as_ref().filter(|m| !m.items.is_empty()) {
                out.push(format!("{} pictures of it", m.items.len()));
            }
        }
        Template::Geo => {
            out.push(p.zone_line(e));
            if let Some(shape) = &e.geo_shape {
                let inside: Vec<String> = p
                    .entities
                    .values()
                    .filter(|x| matches!(template(x), Template::Asset | Template::Track))
                    .filter(|x| {
                        x.location
                            .as_ref()
                            .and_then(|l| l.position.as_ref())
                            .is_some_and(|q| c2_node::rules::contains(shape, q.lat_deg, q.lon_deg))
                    })
                    .map(name)
                    .collect();
                out.push(match inside.is_empty() {
                    true => "Nothing inside it.".into(),
                    false => format!("Inside it: {}", inside.join(", ")),
                });
            }
            let rules: Vec<String> = p
                .of(Template::Rule)
                .into_iter()
                .filter_map(|r| r.rule.as_ref().filter(|x| x.zone_id == e.entity_id))
                .map(|r| {
                    format!(
                        "a rule ({}): a track entering sends the nearest asset to investigate{}",
                        if r.enabled { "on" } else { "off" },
                        if r.air_only { ", aircraft only" } else { "" }
                    )
                })
                .collect();
            out.extend(rules);
        }
        Template::Team => {
            out.push(p.team_line(e, now));
            for id in e.team.iter().flat_map(|t| &t.member_ids) {
                if let Some(m) = p.entities.get(id) {
                    out.push(format!("- {}", p.asset_line(m, now)));
                }
            }
        }
        _ => out.push(format!("{} [{}]", name(e), e.entity_id)),
    }
    Ok(out.join("\n"))
}

fn distance(p: &Picture, from: &str, to: &str) -> Result<String, String> {
    let at = |k: &str| match p.find(k) {
        Some(Found::Entity(e)) => picture::position(e)
            .map(|q| (Some(e), q))
            .ok_or(format!("{k} has no position")),
        _ => picture::coords(k).map(|q| (None, q)).ok_or(format!("Nothing called {k}: give a name, or lat and lon")),
    };
    let ((a, pa), (_, pb)) = (at(from)?, at(to)?);
    let m = c2_node::capable::distance_m(pa.0, pa.1, pb.0, pb.1);
    let bearing = c2_node::capable::bearing_deg(pa.0, pa.1, pb.0, pb.1);
    let mut out = format!(
        "{from} to {to}: {:.1} km, bearing {bearing:.0}°",
        m / 1000.0
    );
    if let Some(v) = a
        .and_then(|a| a.task_catalog.as_ref())
        .map(|c| c.cruise_mps)
        .filter(|v| *v > 0.0)
    {
        out.push_str(&format!(", {} at cruise", picture::duration(m / v)));
    }
    Ok(out)
}

async fn who_can(link: &Link, input: &Value) -> Result<String, String> {
    use c2_node::pb::TaskType;
    let order = input["order"].as_str().unwrap_or_default();
    let task_type = match order {
        "move_to" => TaskType::MoveTo,
        "hold" => TaskType::Hold,
        "orbit" => TaskType::Orbit,
        "investigate" => TaskType::Investigate,
        "engage" => TaskType::Engage,
        "search" => TaskType::Search,
        "return_to_base" => TaskType::ReturnToBase,
        _ => return Err(format!("No order called {order}")),
    };
    let mut w = WhoCan {
        task_type: task_type as i32,
        priced: true,
        ..Default::default()
    };
    let target = input["target"].as_str().unwrap_or_default().trim();
    if !target.is_empty() {
        let p = link.picture.lock().expect("picture");
        match p.find(target) {
            Some(Found::Entity(e)) => match template(e) {
            Template::Track => w.track_id = e.entity_id.clone(),
            Template::Geo => w.zone_id = e.entity_id.clone(),
            _ => {
                let (lat, lon) = picture::position(e).ok_or(format!("{target} has no position"))?;
                w.point = Some(LatLon {
                    lat_deg: lat,
                    lon_deg: lon,
                });
            }
            },
            // Coordinates written as the place: "31.72, -7.25".
            _ => {
                let (lat, lon) = picture::coords(target).ok_or(format!("Nothing called {target}: give a name, or lat and lon"))?;
                w.point = Some(LatLon { lat_deg: lat, lon_deg: lon });
            }
        }
    } else if let (Some(lat), Some(lon)) = (input["lat"].as_f64(), input["lon"].as_f64()) {
        w.point = Some(LatLon {
            lat_deg: lat,
            lon_deg: lon,
        });
    }
    let reply = link
        .request(Body::Query(Query {
            body: Some(query::Body::WhoCan(w)),
        }))
        .await?;
    let Down::QueryReply(r) = reply else {
        return Err("the node answered something else".into());
    };
    let lines = r.candidates.iter().map(|c| {
        let mut parts = vec![c.callsign.clone()];
        if c.distance_m > 0.0 {
            parts.push(format!("{:.1} km", c.distance_m / 1000.0));
        }
        match c.bid.as_ref().filter(|b| b.refused.is_empty() && c.why.is_empty()) {
            Some(b) => {
                let rough = if b.rough { "~" } else { "" };
                parts.push(format!("on station in {rough}{}", picture::duration(b.time_s)));
                parts.push(format!("uses {rough}{:.0}%, {rough}{:.0}% left", b.fuel_used, b.left_after));
                parts.push(format!("can stay {rough}{}", picture::duration(b.stay_s)));
                if b.exposed_s >= 0.5 {
                    parts.push(format!("{:.0} s exposed", b.exposed_s));
                }
            }
            None if c.eta_s > 0 => parts.push(format!("{} at cruise", picture::duration(f64::from(c.eta_s)))),
            None => {}
        }
        if !c.why.is_empty() {
            parts.push(format!("can't: {}", c.why));
        } else if c.one_way {
            parts.push("would fire itself: a one-way attack, which only a person may allow".into());
        } else if !c.munition.is_empty() {
            parts.push(format!("would fire: {}", c.munition));
        }
        if c.offline {
            parts.push("offline: the order would wait for it".into());
        }
        if c.busy {
            parts.push("on another order, which this would replace".into());
        }
        parts.join(" · ")
    });
    Ok(rows(lines, "", "assets with it in their catalog"))
}

async fn trail(link: &Link, key: &str, minutes: f64) -> Result<String, String> {
    let id = match link.picture.lock().expect("picture").find(key) {
        Some(Found::Entity(e)) => e.entity_id.clone(),
        _ => return Err(format!("Nothing called {key}")),
    };
    let since = now_ms() - (minutes.clamp(1.0, 600.0) * 60_000.0) as i64;
    let q = QueryHistory {
        entity_id: id,
        since_ms: since,
        until_ms: 0,
    };
    let Down::HistoryReply(h) = link.request(Body::QueryHistory(q)).await? else {
        return Err("the node answered something else".into());
    };
    let pts: Vec<(i64, f64, f64)> = h
        .points
        .iter()
        .filter_map(|t| {
            t.position
                .as_ref()
                .map(|p| (t.time_ms, p.lat_deg, p.lon_deg))
        })
        .collect();
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
        return Ok(format!(
            "No positions for {key} in the last {minutes:.0} min."
        ));
    };
    let travelled: f64 = pts
        .windows(2)
        .map(|w| c2_node::capable::distance_m(w[0].1, w[0].2, w[1].1, w[1].2))
        .sum();
    let now = now_ms();
    Ok(format!(
        "{key}: {} positions from {} to {}, {:.1} km travelled, from {:.4}, {:.4} to {:.4}, {:.4} (gateway {})",
        pts.len(),
        ago(now, first.0),
        ago(now, last.0),
        travelled / 1000.0,
        first.1,
        first.2,
        last.1,
        last.2,
        h.gateway
    ))
}
