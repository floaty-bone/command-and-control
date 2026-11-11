//! The agent's route tools (ROUTE_PLANNING_PLAN step 5.2): the planner's settings, a route or a sweep of them asked
//! of the node without giving an order, an order's route and what its check found, and where an asset can land.
//! Every answer gives the cost by term, the limits the route presses against and why each turn is there, so the agent
//! can say what a compromise costs in plain words. The node plans and judges: an agent's plan comes back with each
//! route marked where only a person may give it (`authority`). `set_route` and the plan on `give_order` are changes,
//! in `actions`, and the node holds them to the agent's authority.

use std::collections::HashMap;

use c2_node::pb::{
    Entity, LatLon, PlanRequest, PlanRoute, PlanSweep, Query, ReachQuery, Route, RouteCost,
    RouteOption, RouteSettingsQuery, SweepAxis, Task, TaskLogKind, Template, client_message::Body,
    query, server_message::Body as Down, task_spec::Spec,
};
use c2_route::settings::{self as table, Kind};
use serde_json::{Value, json};

use crate::link::Link;
use crate::model::ToolSpec;
use crate::picture::{self, Found, Picture, name, now_ms, template};

pub const NAMES: &[&str] = &["route_settings", "plan_route", "plan_sweep", "route_check", "diverts"];

pub fn specs() -> Vec<ToolSpec> {
    let settings = json!({"type": "object", "description": "Settings changed from the preset, by name (route_settings lists them): numbers, a choice's word, or for arrive_at and depart_at a UTC time such as \"14:30\" or \"2026-11-02T14:30Z\". Example: {\"cost_index\": 1, \"arrive_at\": \"14:30\"}."});
    let preset = json!({"type": "string", "description": "auto, range, fastest, contested, contested_low, or a saved preset's name. Leave out for the order's own, or auto."});
    let order = json!({"type": "string", "description": "An order's number, or an asset (its order): plans from that asset to that order's B, on that order's plan with these changes."});
    let to = json!({"type": "string", "description": "Where to: a named thing, or coordinates as \"31.72, -7.25\"; or give lat and lon."});
    vec![
        ToolSpec {
            name: "route_settings",
            description: "The route planner's settings: each with its unit, bounds, value in each preset, meaning, and what you may do with it (free; only tighter; a person's alone). Narrow it with a filter (a name or group: objective, limits, search, replan).",
            schema: json!({"type": "object", "properties": {"filter": {"type": "string"}}}),
        },
        ToolSpec {
            name: "plan_route",
            description: "Plan a route for an aircraft from where it is to a place, under a preset and settings, without giving an order: its time, fuel, reserve, exposure, cost by term, the limits it presses against, why each turn is there, and its options. A route only a person may give is marked so. Use it to find a compromise before changing an order.",
            schema: json!({"type": "object", "properties": {
                "asset": {"type": "string"}, "to": to, "lat": {"type": "number"}, "lon": {"type": "number"},
                "order": order, "preset": preset, "settings": settings
            }}),
        },
        ToolSpec {
            name: "plan_sweep",
            description: "Plan the same route at every value of one or two numeric settings (at most 25 routes) and get back the routes no other beats on time, fuel and exposure, fastest first, each with its settings, cost, binding limits and what it costs against the one before. To trade time against fuel, sweep cost_index from 0 (least fuel) to 5 (fastest). To be somewhere by a time with the most fuel left, set arrive_at with set_route afterwards. A route only a person may give is marked so.",
            schema: json!({"type": "object", "properties": {
                "asset": {"type": "string"}, "to": to, "lat": {"type": "number"}, "lon": {"type": "number"},
                "order": order, "preset": preset, "settings": settings,
                "axes": {"type": "array", "description": "One or two settings to sweep.", "items": {"type": "object", "properties": {
                    "setting": {"type": "string"}, "from": {"type": "number"}, "to": {"type": "number"},
                    "steps": {"type": "integer", "description": "How many values, from and to included; 5 if left out."}
                }, "required": ["setting", "from", "to"]}}
            }, "required": ["axes"]}),
        },
        ToolSpec {
            name: "route_check",
            description: "An order's route as its asset's node planned it and checks it: time, fuel, reserve, cost by term, binding limits, why each turn is there, its options, what the 4D check finds ahead (zones, weather, threats, reserve), a better route proposed, and every re-plan made in flight and why.",
            schema: json!({"type": "object", "properties": {"order": {"type": "string", "description": "The order's number, or the asset whose order it is."}}, "required": ["order"]}),
        },
        ToolSpec {
            name: "diverts",
            description: "Where an aircraft can land from where it is, best first, through the wind: each site's distance, time, what it has left there and why it can't land at the others; and whether it can get home.",
            schema: json!({"type": "object", "properties": {"asset": {"type": "string"}}, "required": ["asset"]}),
        },
    ]
}

pub async fn run(link: &Link, name: &str, input: &Value) -> Result<String, String> {
    match name {
        "route_settings" => settings(link, input).await,
        "plan_route" => plan_route(link, input).await,
        "plan_sweep" => plan_sweep(link, input).await,
        "route_check" => {
            let p = link.picture.lock().expect("picture");
            route_check(&p, input["order"].as_str().unwrap_or_default(), now_ms())
        }
        "diverts" => diverts(link, input).await,
        _ => Err(format!("No tool called {name}")),
    }
}

/// The line the operator sees for a step: what was planned, with every setting it changed.
pub fn step_text(name: &str, input: &Value) -> String {
    let s = |k: &str| input[k].as_str().unwrap_or_default().trim().to_string();
    let whither = || {
        let what = match (s("order"), s("asset")) {
            (o, _) if !o.is_empty() => o,
            (_, a) => a,
        };
        let to = match (s("to"), input["lat"].as_f64(), input["lon"].as_f64()) {
            (t, _, _) if !t.is_empty() => format!(" to {t}"),
            (_, Some(lat), Some(lon)) => format!(" to {lat:.3}, {lon:.3}"),
            _ => String::new(),
        };
        let mut said: Vec<String> = Vec::new();
        if !s("preset").is_empty() {
            said.push(s("preset"));
        }
        if let Some(m) = input["settings"].as_object() {
            said.extend(m.iter().map(|(k, v)| format!("{k} {}", v.as_str().map_or(v.to_string(), str::to_string))));
        }
        let said = if said.is_empty() { String::new() } else { format!(" ({})", said.join(", ")) };
        format!("{what}{to}{said}")
    };
    match name {
        "route_settings" => "Read the route settings".into(),
        "plan_route" => format!("Planned {}", whither()),
        "plan_sweep" => {
            let axes: Vec<String> = input["axes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| {
                    format!(
                        "{} {}–{}",
                        a["setting"].as_str().unwrap_or("?"),
                        a["from"].as_f64().map_or("?".into(), num),
                        a["to"].as_f64().map_or("?".into(), num)
                    )
                })
                .collect();
            format!("Swept {} for {}", axes.join(" × "), whither())
        }
        "route_check" => format!("Looked at {}'s route", s("order")),
        "diverts" => format!("Read where {} can land", s("asset")),
        _ => name.into(),
    }
}

fn num(x: f64) -> String {
    let s = format!("{x:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// "17:24": minutes and seconds, or "1 h 05 min".
fn time(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{} h {:02} min", s / 3600, (s % 3600) / 60)
    } else {
        format!("{}:{:02} min", s / 60, s % 60)
    }
}

/// A time of day an operator gives ("14:30", "14:30Z") as the next such UTC time, or an exact one.
pub fn clock(text: &str, now: i64) -> Option<i64> {
    let t = text.trim();
    if let Some(ms) = crate::actions::parse_utc(t) {
        return Some(ms);
    }
    let t = t.trim_end_matches(['Z', 'z']).trim_end_matches(" UTC").trim();
    let (h, m) = t.split_once(':')?;
    let (h, m) = (h.trim().parse::<i64>().ok()?, m.trim().parse::<i64>().ok()?);
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    let day = now.div_euclid(86_400_000) * 86_400_000;
    let at = day + (h * 3600 + m * 60) * 1000;
    // Earlier today by more than an hour is tomorrow's.
    Some(if at < now - 3_600_000 { at + 86_400_000 } else { at })
}

/// A plan from what the model gave: the preset over `base` (an order's own plan), and each setting by its kind. A
/// setting's word ("vehicle", "off") or a choice goes in `choices`, a time is read as UTC.
pub fn plan_from(input: &Value, base: Option<&PlanRequest>, now: i64) -> Result<PlanRequest, String> {
    let mut plan = base.cloned().unwrap_or_default();
    plan.bounds.clear();
    if let Some(p) = input["preset"].as_str().map(str::trim).filter(|p| !p.is_empty()) {
        let id = p.to_lowercase().replace([' ', '-'], "_");
        // A built-in by its name or id; a saved preset by its id, as given.
        plan.preset = if id == table::AUTO || table::preset_index(&id).is_some() { id } else { p.to_string() };
    }
    if plan.preset.is_empty() {
        plan.preset = table::AUTO.into();
    }
    let Some(settings) = input["settings"].as_object() else {
        return Ok(plan);
    };
    for (k, v) in settings {
        let s = table::find(k).ok_or_else(|| format!("Unknown setting: {k} (route_settings lists them)"))?;
        let text = v.as_str().map(str::trim);
        match (s.kind, v.as_f64(), text) {
            (Kind::Time, Some(n), _) => {
                plan.settings.insert(k.clone(), n);
            }
            (Kind::Time, _, Some(t)) if t == s.none => {
                plan.choices.insert(k.clone(), t.into());
            }
            (Kind::Time, _, Some(t)) => {
                let ms = clock(t, now).ok_or_else(|| format!("{k}: give a UTC time such as 14:30 or 2026-11-02T14:30Z, not {t}"))?;
                plan.settings.insert(k.clone(), ms as f64);
            }
            (Kind::Number, Some(n), _) => {
                plan.settings.insert(k.clone(), n);
            }
            (Kind::Number, None, Some(t)) => match t.parse::<f64>() {
                Ok(n) => {
                    plan.settings.insert(k.clone(), n);
                }
                Err(_) => {
                    plan.choices.insert(k.clone(), t.into());
                }
            },
            (_, Some(n), _) => {
                plan.choices.insert(k.clone(), num(n));
            }
            (_, None, Some(t)) => {
                plan.choices.insert(k.clone(), t.into());
            }
            _ => return Err(format!("{k}: give a number or a word")),
        }
    }
    Ok(plan)
}

/// A plan's changes in a line: "range · cost_index 2 · arrive_at 14:30Z".
pub fn plan_text(plan: &PlanRequest) -> String {
    let mut parts = vec![plan.preset.clone()];
    let mut nums: Vec<_> = plan.settings.iter().collect();
    nums.sort_by(|a, b| a.0.cmp(b.0));
    for (k, v) in nums {
        let time = table::find(k).is_some_and(|s| s.kind == Kind::Time);
        parts.push(if time { format!("{k} {}", hhmm(*v as i64)) } else { format!("{k} {}", num(*v)) });
    }
    let mut words: Vec<_> = plan.choices.iter().collect();
    words.sort();
    parts.extend(words.into_iter().map(|(k, v)| format!("{k} {v}")));
    parts.join(" · ")
}

fn hhmm(ms: i64) -> String {
    let full = c2_node::tasks::utc_minute(ms);
    let today = c2_node::tasks::utc_minute(now_ms());
    if full[..10] == today[..10] { full[11..].to_string() } else { full }
}

/// The order a key names: by number, or an asset's (its order now, or its next).
pub fn order<'a>(p: &'a Picture, key: &str) -> Result<&'a Task, String> {
    match p.find(key) {
        Some(Found::Order(t)) => Ok(t),
        Some(Found::Entity(e)) if template(e) == Template::Asset => {
            p.order_of(&e.entity_id).ok_or(format!("{} has no order", name(e)))
        }
        _ => Err(format!("No order or asset called {key}")),
    }
}

/// Where an order goes: its route's end, or its move's point.
pub fn order_b(t: &Task) -> Option<LatLon> {
    t.route
        .as_ref()
        .and_then(|r| r.points.last())
        .and_then(|p| p.at.as_ref())
        .map(|a| LatLon { lat_deg: a.lat_deg, lon_deg: a.lon_deg })
        .or_else(|| match t.spec.as_ref()?.spec.as_ref()? {
            Spec::MoveTo(m) => m.point.clone(),
            _ => None,
        })
}

fn unit(e: Option<&Entity>) -> &'static str {
    match e.and_then(|e| e.ontology.as_ref()).map(|o| o.specific_type.as_str()) {
        Some("delta-vtol") => "kg",
        _ => "Wh",
    }
}

/// What to plan: the asset, B, the plan and the order it is for.
struct Ask {
    asset_id: String,
    unit: &'static str,
    to: LatLon,
    plan: PlanRequest,
    task_id: String,
    said: String,
}

fn ask(p: &Picture, input: &Value) -> Result<Ask, String> {
    let s = |k: &str| input[k].as_str().unwrap_or_default().trim().to_string();
    let now = now_ms();
    let given = match s("order") {
        o if o.is_empty() => None,
        o => Some(order(p, &o)?),
    };
    let asset = match (s("asset"), given) {
        (a, _) if !a.is_empty() => match p.find(&a) {
            Some(Found::Entity(e)) if template(e) == Template::Asset => e,
            _ => return Err(format!("No asset called {a}")),
        },
        (_, Some(t)) => p.entities.get(&t.assignee_id).ok_or("The order's asset isn't in the picture")?,
        _ => return Err("Say which asset, or which order".into()),
    };
    let to = match (s("to"), input["lat"].as_f64(), input["lon"].as_f64(), given) {
        (t, _, _, _) if !t.is_empty() => match p.find(&t) {
            Some(Found::Entity(e)) => picture::position(e)
                .map(|(lat_deg, lon_deg)| LatLon { lat_deg, lon_deg })
                .ok_or(format!("{t} has no position"))?,
            _ => picture::coords(&t)
                .map(|(lat_deg, lon_deg)| LatLon { lat_deg, lon_deg })
                .ok_or(format!("Nothing called {t}: give a name, or lat and lon"))?,
        },
        (_, Some(lat), Some(lon), _) => LatLon { lat_deg: lat, lon_deg: lon },
        (_, _, _, Some(t)) => order_b(t).ok_or("The order goes nowhere to plan to")?,
        _ => return Err("Say where to: a named thing, lat and lon, or an order".into()),
    };
    let plan = plan_from(input, given.and_then(|t| t.plan.as_ref()), now)?;
    let said = format!("{} to {:.4}, {:.4} on {}", name(asset), to.lat_deg, to.lon_deg, plan_text(&plan));
    Ok(Ask {
        asset_id: asset.entity_id.clone(),
        unit: unit(Some(asset)),
        to,
        plan,
        task_id: given.map(|t| t.task_id.clone()).unwrap_or_default(),
        said,
    })
}

async fn query(link: &Link, body: query::Body) -> Result<c2_node::pb::QueryReply, String> {
    // A refusal that only a person can lift says so, so the model asks rather than tries round it.
    let said = |why: String| {
        if why.starts_with("No route avoids") {
            format!("{why}. Flying through it needs exposure_mode or exposure_allowance_s, a person's to set: don't try other settings; tell the operator what it would take and ask.")
        } else {
            why
        }
    };
    match link.request(Body::Query(Query { body: Some(body) })).await.map_err(said)? {
        Down::QueryReply(r) => Ok(r),
        _ => Err("the node answered something else".into()),
    }
}

async fn settings(link: &Link, input: &Value) -> Result<String, String> {
    let r = query(link, query::Body::RouteSettings(RouteSettingsQuery {})).await?;
    let t = r.route_settings.ok_or("no settings table")?;
    let f = input["filter"].as_str().unwrap_or_default().trim().to_lowercase();
    let mut out = vec![format!(
        "Presets: {}",
        t.presets.iter().map(|p| format!("{} ({})", p.id, p.meaning)).collect::<Vec<_>>().join("; ")
    )];
    out.push("Each: name [group] unit, bounds; range / fastest / contested / contested_low; yours: free, only tighter, or a person's; meaning".into());
    for s in &t.settings {
        if !f.is_empty() && !s.key.contains(&f) && s.group != f {
            continue;
        }
        let bounds = match s.kind.as_str() {
            "choice" => s.options.join(" | "),
            "time" => "a UTC time".into(),
            _ => format!("{}–{}", num(s.min), num(s.max)),
        };
        let presets: Vec<String> = t
            .presets
            .iter()
            .map(|p| match (s.number_defaults.get(&p.id), s.choice_defaults.get(&p.id)) {
                (Some(n), _) => num(*n),
                (_, Some(c)) => c.clone(),
                _ => if s.none.is_empty() { "-".into() } else { s.none.clone() },
            })
            .collect();
        let agent = match s.agent.as_str() {
            "free" => "free",
            "tighten" => "only tighter",
            _ => "a person's",
        };
        out.push(format!(
            "{} [{}] {}{}; {}; {}; {}",
            s.key,
            s.group,
            if s.unit.is_empty() { String::new() } else { format!("{}, ", s.unit) },
            bounds,
            presets.join(" / "),
            agent,
            s.meaning
        ));
    }
    Ok(out.join("\n"))
}

/// A route's cost in a line: time, arrival, fuel, reserve, exposure, total and its terms.
fn cost_line(c: &RouteCost, arrives: Option<i64>, unit: &str) -> String {
    let mut parts = vec![time(c.time_s)];
    if let Some(t) = arrives {
        parts.push(format!("arrives {}", hhmm(t)));
    }
    parts.push(format!("uses {:.2} {unit}", c.fuel_used));
    if c.reserve_at_b > 0.0 {
        parts.push(format!("reserve at B {:.0}%", c.reserve_at_b));
    }
    if c.exposed_s > 0.0 || c.visible_s > 0.0 {
        parts.push(format!("exposed {:.0} s, seen {:.0} s", c.exposed_s, c.visible_s));
    }
    let mut terms: Vec<_> = c.terms.iter().filter(|(_, v)| v.abs() > 1e-9).collect();
    terms.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    let terms: Vec<String> = terms.iter().map(|(k, v)| format!("{k} {v:.2}")).collect();
    parts.push(format!("cost {:.2} ({})", c.total, terms.join(", ")));
    parts.join(", ")
}

fn binding_line(b: &[c2_node::pb::Binding]) -> String {
    if b.is_empty() {
        return "no limit binding".into();
    }
    let all: Vec<String> = b
        .iter()
        .map(|b| format!("{} {} {} (margin {})", b.setting, num(b.value), b.r#where, num(b.margin)))
        .collect();
    format!("binding: {}", all.join("; "))
}

/// Why each turn or level change is there, in order, each said once.
fn turns(points: &[c2_node::pb::RoutePoint]) -> String {
    let mut whys: Vec<&str> = Vec::new();
    for p in points.iter().skip(1) {
        if !p.why.is_empty() && whys.last() != Some(&p.why.as_str()) {
            whys.push(&p.why);
        }
    }
    let n = whys.len();
    let mut shown: Vec<String> = whys.iter().take(12).map(|s| s.to_string()).collect();
    if n > 12 {
        shown.push(format!("and {} more", n - 12));
    }
    format!("turns: {}", if shown.is_empty() { "none".into() } else { shown.join(" → ") })
}

fn arrives(points: &[c2_node::pb::RoutePoint]) -> Option<i64> {
    points.last().and_then(|p| p.at.as_ref()).map(|a| a.time_ms)
}

/// What one route costs against another, in words: "+2:10 min, 0.31 kg less fuel; reserve_at_b stops binding".
fn against(a: &RouteOption, b: &RouteOption, unit: &str) -> String {
    let (Some(ca), Some(cb)) = (&a.cost, &b.cost) else { return String::new() };
    let mut out = Vec::new();
    let dt = cb.time_s - ca.time_s;
    out.push(format!("{} {}", time(dt.abs()), if dt >= 0.0 { "slower" } else { "faster" }));
    let df = cb.fuel_used - ca.fuel_used;
    out.push(format!("uses {:.2} {unit} {}", df.abs(), if df <= 0.0 { "less" } else { "more" }));
    let de = cb.exposed_s - ca.exposed_s;
    if de.abs() >= 0.5 {
        out.push(format!("{:.0} s {} exposed", de.abs(), if de > 0.0 { "more" } else { "less" }));
    }
    let names = |o: &RouteOption| o.binding.iter().map(|b| b.setting.clone()).collect::<Vec<_>>();
    let (na, nb) = (names(a), names(b));
    for s in na.iter().filter(|s| !nb.contains(s)) {
        out.push(format!("{s} stops binding"));
    }
    for s in nb.iter().filter(|s| !na.contains(s)) {
        out.push(format!("{s} starts binding"));
    }
    out.join(", ")
}

fn option_line(o: &RouteOption, unit: &str) -> String {
    let mut line = match &o.cost {
        Some(c) if !o.points.is_empty() || c.time_s > 0.0 => {
            format!("{}: {}; {}", o.label, cost_line(c, arrives(&o.points), unit), binding_line(&o.binding))
        }
        _ => format!("{}: no route ({})", o.label, o.note),
    };
    if !o.authority.is_empty() {
        line.push_str(&format!(" — ONLY A PERSON MAY GIVE IT: {}", o.authority));
    }
    line
}

/// A planned route in full: its cost, limits, turns, note, options and stored ways out.
fn route_text(r: &Route, unit: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(c) = &r.cost {
        out.push(format!("Best ({}): {}", r.preset, cost_line(c, arrives(&r.points), unit)));
    } else {
        out.push(format!("The direct line, not planned ({})", r.model_source));
    }
    out.push(binding_line(&r.binding));
    out.push(turns(&r.points));
    if !r.note.is_empty() {
        out.push(format!("note: {}", r.note));
    }
    if !r.authority.is_empty() {
        out.push(format!("ONLY A PERSON MAY GIVE IT: {}", r.authority));
    }
    if !r.options.is_empty() {
        let best = RouteOption { cost: r.cost.clone(), binding: r.binding.clone(), ..Default::default() };
        out.push("Options:".into());
        for o in &r.options {
            let vs = against(&best, o, unit);
            out.push(format!("- {}{}", option_line(o, unit), if vs.is_empty() { String::new() } else { format!("; against Best: {vs}") }));
        }
    }
    for s in &r.stored {
        out.push(match &s.cost {
            Some(c) if !s.points.is_empty() => format!("Stored {} to {}: {}", s.kind, s.to, time(c.time_s)),
            _ => format!("Stored {} to {}: none ({})", s.kind, s.to, s.note),
        });
    }
    out
}

async fn plan_route(link: &Link, input: &Value) -> Result<String, String> {
    let a = {
        let p = link.picture.lock().expect("picture");
        ask(&p, input)?
    };
    let r = query(
        link,
        query::Body::PlanRoute(PlanRoute { asset_id: a.asset_id, to: Some(a.to), plan: Some(a.plan), task_id: a.task_id }),
    )
    .await?;
    let route = r.route.ok_or("no route")?;
    let mut out = vec![format!("Planned {} (nothing given):", a.said)];
    out.extend(route_text(&route, a.unit));
    // How to give exactly this, so what was found is what is flown.
    let settings = input["settings"].as_object().filter(|m| !m.is_empty()).map(|m| Value::Object(m.clone()).to_string());
    if route.authority.is_empty() && route.cost.is_some() {
        out.push(match (input["order"].as_str().filter(|o| !o.trim().is_empty()), settings) {
            (Some(o), Some(st)) => format!("To fly it: set_route with order {o} and settings {st}"),
            (None, Some(st)) => format!("To fly it: set_route on its order (or give_order) with settings {st}"),
            _ => "To fly it: it is what its preset gives".into(),
        });
    }
    Ok(out.join("\n"))
}

async fn plan_sweep(link: &Link, input: &Value) -> Result<String, String> {
    let a = {
        let p = link.picture.lock().expect("picture");
        ask(&p, input)?
    };
    let axes: Vec<SweepAxis> = input["axes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| SweepAxis {
            setting: x["setting"].as_str().unwrap_or_default().trim().to_string(),
            from: x["from"].as_f64().unwrap_or_default(),
            to: x["to"].as_f64().unwrap_or_default(),
            steps: x["steps"].as_u64().unwrap_or(5).max(1) as u32,
        })
        .collect();
    if axes.is_empty() {
        return Err("Give one or two axes: a setting, from and to".into());
    }
    let r = query(
        link,
        query::Body::PlanSweep(PlanSweep {
            asset_id: a.asset_id,
            to: Some(a.to),
            plan: Some(a.plan),
            axes,
            task_id: a.task_id,
        }),
    )
    .await?;
    let s = r.sweep.ok_or("no sweep")?;
    let mut routes = s.routes.clone();
    routes.sort_by(|x, y| {
        let t = |o: &RouteOption| o.cost.as_ref().map_or(0.0, |c| c.time_s);
        t(x).total_cmp(&t(y))
    });
    let mut out = vec![format!(
        "Swept {} (nothing given): {} points, {} kept as no other beats them, {} beaten, {} with no route{}",
        a.said,
        s.points,
        routes.len(),
        s.dominated.len(),
        s.failed,
        if s.note.is_empty() { String::new() } else { format!(" ({})", s.note) }
    )];
    out.push("Kept, fastest first:".into());
    let fuel = |o: &RouteOption| o.cost.as_ref().map_or(f64::MAX, |c| c.fuel_used);
    let least = routes.iter().map(fuel).fold(f64::MAX, f64::min);
    for (i, o) in routes.iter().enumerate() {
        let mut line = format!("- {}", option_line(o, a.unit));
        if i == 0 && routes.len() > 1 {
            line.push_str(" (THE FASTEST)");
        }
        if fuel(o) == least && routes.len() > 1 {
            line.push_str(" (THE LEAST FUEL)");
        }
        if i > 0 {
            line.push_str(&format!("; against the one before: {}", against(&routes[i - 1], o, a.unit)));
        }
        out.push(line);
        out.push(format!("  {}", turns(&o.points)));
    }
    out.push("To be at B by a time with the most fuel left, give it arrive_at (set_route): its node then flies the lowest cost index that arrives on time.".into());
    Ok(out.join("\n"))
}

fn route_check(p: &Picture, key: &str, now: i64) -> Result<String, String> {
    let t = order(p, key.trim())?;
    let asset = p.entities.get(&t.assignee_id);
    let u = unit(asset);
    let mut out = vec![p.order_line(t, now)];
    if let Some(plan) = &t.plan {
        out.push(format!("plan: {}", plan_text(plan)));
    }
    if !t.note.is_empty() {
        out.push(format!("note: {}", t.note));
    }
    match &t.route {
        Some(r) => out.extend(route_text(r, u)),
        None => out.push("No route on it.".into()),
    }
    let findings: Vec<String> = asset
        .and_then(|e| e.route_check.as_ref())
        .into_iter()
        .flat_map(|c| &c.orders)
        .filter(|o| o.task_id == t.task_id)
        .flat_map(|o| &o.findings)
        .map(|f| format!("- {}{}: {}", if f.hard { "HARD LIMIT " } else { "" }, f.what, f.detail))
        .collect();
    out.push(if findings.is_empty() {
        "The 4D check finds nothing ahead.".into()
    } else {
        format!("The 4D check finds ahead:\n{}", findings.join("\n"))
    });
    if let Some(pr) = &t.proposal {
        out.push(format!(
            "A better route proposed by its node, waiting for a person (Use or Reject): {} · {}",
            pr.label, pr.saving
        ));
    }
    let changes: Vec<String> = t
        .history
        .iter()
        .filter(|h| h.kind() == TaskLogKind::Route)
        .map(|h| {
            let when = h.time.as_ref().map(|x| picture::ago(now, x.physical_ms as i64)).unwrap_or_default();
            format!("- {when} by {}{}: {}", h.by, if h.cut_off { " (cut off)" } else { "" }, h.detail)
        })
        .collect();
    if !changes.is_empty() {
        out.push(format!("Its route changed in flight (by its node; a forced re-plan keeps it clear of a hard limit):\n{}", changes.join("\n")));
    }
    Ok(out.join("\n"))
}

async fn diverts(link: &Link, input: &Value) -> Result<String, String> {
    let key = input["asset"].as_str().unwrap_or_default().trim().to_string();
    let (id, label) = {
        let p = link.picture.lock().expect("picture");
        match p.find(&key) {
            Some(Found::Entity(e)) if template(e) == Template::Asset => (e.entity_id.clone(), name(e)),
            _ => return Err(format!("No asset called {key}")),
        }
    };
    let r = query(link, query::Body::Reach(ReachQuery { asset_id: id, alt_m: 0.0, outline_only: false })).await?;
    let reach = r.reach.ok_or("no reach")?;
    let mut out = vec![format!(
        "{label}: {}; reserves {:.0}% at B, {:.0}% at a divert; {}{}",
        if reach.returns { "can get home from here" } else { "CAN'T GET HOME from here" },
        reach.reserve_at_b,
        reach.reserve_at_divert,
        if reach.wind_held { "through the forecast wind" } else { "no forecast held: still air" },
        if reach.note.is_empty() { String::new() } else { format!("; {}", reach.note) }
    )];
    let sites: HashMap<bool, Vec<String>> = reach.diverts.iter().fold(HashMap::new(), |mut m, d| {
        let line = format!(
            "- {} ({}) {:.1} km, bearing {:.0}°{}",
            d.name,
            d.kind,
            d.distance_m / 1000.0,
            d.bearing_deg,
            if d.why.is_empty() {
                format!(", {}, {:.0}% left, wind {:.0} gust {:.0} m/s", time(d.time_s), d.left_percent, d.wind_mps, d.gust_mps)
            } else {
                format!(": can't, {}", d.why)
            }
        );
        m.entry(d.why.is_empty()).or_default().push(line);
        m
    });
    let can = sites.get(&true).cloned().unwrap_or_default();
    out.push(if can.is_empty() { "No site it can land at.".into() } else { format!("Can land, best first:\n{}", can.join("\n")) });
    if let Some(cant) = sites.get(&false) {
        out.push(format!("Can't:\n{}", cant.iter().take(8).cloned().collect::<Vec<_>>().join("\n")));
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_day_is_the_next_such_utc_time_and_settings_go_by_kind() {
        let now = crate::actions::parse_utc("2026-11-10T13:00Z").unwrap();
        assert_eq!(clock("14:30", now), crate::actions::parse_utc("2026-11-10T14:30Z"));
        assert_eq!(clock("14:30Z", now), crate::actions::parse_utc("2026-11-10T14:30Z"));
        // Earlier today by more than an hour: tomorrow.
        assert_eq!(clock("09:00", now), crate::actions::parse_utc("2026-11-11T09:00Z"));
        assert_eq!(clock("2026-11-12T08:00Z", now), crate::actions::parse_utc("2026-11-12T08:00Z"));
        let p = plan_from(
            &json!({"preset": "Contested low", "settings": {"cost_index": 2, "arrive_at": "14:30", "exposure_mode": "minimise", "ceiling": "vehicle"}}),
            None,
            now,
        )
        .unwrap();
        assert_eq!(p.preset, "contested_low");
        assert_eq!(p.settings["cost_index"], 2.0);
        assert_eq!(p.settings["arrive_at"], clock("14:30", now).unwrap() as f64);
        assert_eq!(p.choices["exposure_mode"], "minimise");
        assert_eq!(p.choices["ceiling"], "vehicle");
        assert!(plan_from(&json!({"settings": {"flor": 1}}), None, now).unwrap_err().contains("Unknown setting: flor"));
        // Over an order's own plan, keeping its changes; never its bounds.
        let base = PlanRequest {
            preset: "range".into(),
            settings: [("floor".to_string(), 400.0)].into(),
            bounds: vec![c2_node::pb::AgentBounds { setting: "floor".into(), min: 100.0, max: 500.0 }],
            ..Default::default()
        };
        let p = plan_from(&json!({"settings": {"cost_index": 1}}), Some(&base), now).unwrap();
        assert_eq!((p.preset.as_str(), p.settings["floor"], p.settings["cost_index"], p.bounds.len()), ("range", 400.0, 1.0, 0));
    }

    #[test]
    fn a_compromise_is_said_against_the_route_before() {
        let opt = |t: f64, f: f64, binding: &[&str]| RouteOption {
            cost: Some(RouteCost { time_s: t, fuel_used: f, ..Default::default() }),
            binding: binding.iter().map(|s| c2_node::pb::Binding { setting: s.to_string(), ..Default::default() }).collect(),
            ..Default::default()
        };
        let said = against(&opt(600.0, 5.0, &["reserve_at_b"]), &opt(730.0, 4.69, &[]), "kg");
        assert_eq!(said, "2:10 min slower, uses 0.31 kg less, reserve_at_b stops binding");
    }
}
