//! The agent's weather tools (WEATHER_PLAN.md step 6): the weather the node holds on board at a place or along the
//! way there, for every model it holds, judged against an asset's own limits. The node answers; nothing here is
//! forecast or guessed, and where it holds nothing the answer says so.

use std::collections::HashMap;

use c2_node::pb::{
    Entity, Point4, Query, Template, WeatherAlong, WeatherAt, WeatherSample, client_message::Body,
    query, server_message::Body as Down,
};
use serde_json::Value;

use crate::link::Link;
use crate::picture::{self, Found, duration, name, now_ms, template};

const KT: f64 = 1.943_844;

/// A place as the tool was given it: a named thing, or coordinates.
struct Place {
    label: String,
    lat: f64,
    lon: f64,
    /// Its height, when it is an asset or track that says.
    alt: Option<f64>,
}

fn place(p: &picture::Picture, key: &str, input: &Value) -> Result<Place, String> {
    if !key.is_empty() {
        let Some(Found::Entity(e)) = p.find(key) else {
            let (lat, lon) = picture::coords(key).ok_or(format!("Nothing called {key}: give a name, or lat and lon"))?;
            return Ok(Place { label: format!("{lat:.4}, {lon:.4}"), lat, lon, alt: None });
        };
        let (lat, lon) = picture::position(e).ok_or(format!("{key} has no position"))?;
        let alt = (template(e) != Template::Geo)
            .then(|| e.location.as_ref()?.position.as_ref().map(c2_node::heights::msl))
            .flatten();
        return Ok(Place {
            label: name(e),
            lat,
            lon,
            alt,
        });
    }
    match (input["lat"].as_f64(), input["lon"].as_f64()) {
        (Some(lat), Some(lon)) if lat.abs() <= 90.0 && lon.abs() <= 180.0 => Ok(Place {
            label: format!("{lat:.4}, {lon:.4}"),
            lat,
            lon,
            alt: None,
        }),
        _ => Err("say where: a named thing, or lat and lon".into()),
    }
}

/// An asset's limits, as its catalog says (tightened by an operator's override), and its cruise.
struct Limits {
    name: String,
    wind: f64,
    gust: f64,
    cruise: f64,
}

fn limits(e: &Entity) -> Limits {
    let c = e.task_catalog.as_ref();
    let l = c.and_then(|c| c.weather_limits).unwrap_or_default();
    Limits {
        name: name(e),
        wind: l.wind_mps,
        gust: l.gust_mps,
        cruise: c.map_or(0.0, |c| c.cruise_mps),
    }
}

fn asset<'a>(p: &'a picture::Picture, key: &str) -> Result<Option<&'a Entity>, String> {
    if key.is_empty() {
        return Ok(None);
    }
    match p.find(key) {
        Some(Found::Entity(e)) if template(e) == Template::Asset => Ok(Some(e)),
        Some(_) => Err(format!("{key} is not one of our assets")),
        None => Err(format!("Nothing called {key}")),
    }
}

fn speed(u: Option<f64>, v: Option<f64>) -> Option<(f64, f64)> {
    let (u, v) = (u?, v?);
    // Where it blows from, degrees true, and how hard.
    Some((
        (u.atan2(v).to_degrees() + 180.0).rem_euclid(360.0),
        u.hypot(v),
    ))
}

fn wind_text((from, mps): (f64, f64)) -> String {
    format!(
        "{:03.0}° {:.0} kt ({mps:.0} m/s)",
        from.round() % 360.0,
        mps * KT
    )
}

const SEVERITY: [&str; 4] = ["none", "light", "moderate", "severe"];
const RISK: [&str; 4] = ["none", "low", "medium", "high"];

fn grade(v: f64, words: &'static [&'static str; 4]) -> &'static str {
    words[v.round().clamp(0.0, 3.0) as usize]
}

fn turbulence(edr: f64) -> &'static str {
    if edr >= 0.34 {
        "severe"
    } else if edr >= 0.22 {
        "moderate"
    } else if edr >= 0.15 {
        "light"
    } else {
        "none"
    }
}

fn run_text(s: &WeatherSample) -> String {
    let run = s.run_time.as_ref().map_or(0, |t| t.seconds * 1000);
    let hours = (now_ms() - run) / 3_600_000;
    let hh = (run / 3_600_000).rem_euclid(24);
    format!("{} {hh:02}Z run ({hours} h old)", s.model)
}

/// What one sample says, in a line: the wind at the height, the surface's wind and gust, and what bears on flying.
fn sample_line(s: &WeatherSample, alt: f64) -> (String, f64, f64) {
    let v = |k: &str| s.values.get(k).copied();
    let aloft = speed(v("u"), v("v"));
    let surface = speed(v("u10"), v("v10"));
    let gust = v("gust");
    let mut parts = Vec::new();
    if let Some(w) = aloft {
        parts.push(format!("wind {} at {:.0} m", wind_text(w), alt));
    }
    if let Some(w) = surface {
        let g = gust
            .map(|g| format!(" gusting {:.0} kt ({g:.0} m/s)", g * KT))
            .unwrap_or_default();
        parts.push(format!("surface {}{g}", wind_text(w)));
    }
    if let Some(t) = v("t").or(v("t2")) {
        parts.push(format!("{:+.0} °C", t - 273.15));
    }
    if let Some(c) = v("ceil").filter(|c| *c > 0.0 && *c < 20_000.0) {
        parts.push(format!("cloud base {c:.0} m"));
    }
    if let Some(vis) = v("vis") {
        parts.push(if vis >= 10_000.0 {
            "visibility 10 km+".into()
        } else {
            format!("visibility {:.1} km", vis / 1000.0)
        });
    }
    if let Some(r) = v("prate").filter(|r| *r >= 0.1) {
        parts.push(format!("rain {r:.1} mm/h"));
    }
    if let Some(i) = v("ice").filter(|i| *i >= 0.5) {
        parts.push(format!("icing {}", grade(i, &SEVERITY)));
    }
    if let Some(e) = v("edr").filter(|e| *e >= 0.15) {
        parts.push(format!("turbulence {} (EDR {e:.2})", turbulence(e)));
    }
    if let Some(t) = v("ts").filter(|t| *t >= 0.5) {
        parts.push(format!("thunderstorm risk {}", grade(t, &RISK)));
    }
    if let Some(f) = v("frz") {
        parts.push(format!("freezing level {f:.0} m"));
    }
    let worst_wind = aloft.map_or(0.0, |w| w.1).max(surface.map_or(0.0, |w| w.1));
    (parts.join(", "), worst_wind, gust.unwrap_or(0.0))
}

/// The verdict on an asset's limits from the worst wind and gust found, or None with no limits to judge by.
fn verdict(l: &Limits, wind: f64, gust: f64) -> Option<String> {
    if l.wind <= 0.0 && l.gust <= 0.0 {
        return None;
    }
    let mut over = Vec::new();
    if l.wind > 0.0 && wind > l.wind {
        over.push(format!("wind {wind:.0} m/s past its {:.0} m/s", l.wind));
    }
    if l.gust > 0.0 && gust > l.gust {
        over.push(format!("gust {gust:.0} m/s past its {:.0} m/s", l.gust));
    }
    let limits = format!(
        "{}'s limits: wind {:.0} m/s, gust {:.0} m/s",
        l.name, l.wind, l.gust
    );
    Some(if over.is_empty() {
        format!("{limits}. Within them.")
    } else {
        format!(
            "{limits}. OVER ITS LIMITS: {}. It must not be sent there in this weather: say so, and don't give the order.",
            over.join("; ")
        )
    })
}

/// Whether a sample is a forecast of the wind: the radar networks answer too, with their echoes only.
fn forecast(s: &WeatherSample) -> bool {
    s.why.is_empty() && (s.values.contains_key("u") || s.values.contains_key("u10"))
}

/// Why nothing answered, said once.
fn nothing(samples: &[WeatherSample]) -> String {
    if samples.iter().any(|s| s.why == "Not held") {
        "No forecast held here yet: this node hasn't the tiles. Say so; don't guess the weather."
            .into()
    } else {
        "No forecast for this time: past the last hour held. Say so; don't guess the weather."
            .into()
    }
}

async fn ask(link: &Link, body: query::Body) -> Result<Vec<WeatherSample>, String> {
    match link
        .request(Body::Query(Query { body: Some(body) }))
        .await?
    {
        Down::QueryReply(r) => Ok(r.weather),
        _ => Err("the node answered something else".into()),
    }
}

/// The weather at a place, at a height and a time, by every model held; judged against an asset's limits if named.
pub async fn weather_at(link: &Link, input: &Value) -> Result<String, String> {
    let text = |k: &str| input[k].as_str().unwrap_or_default().trim().to_string();
    let hours = input["hours"].as_f64().unwrap_or(0.0).clamp(0.0, 384.0);
    let (at, lim, alt) = {
        let p = link.picture.lock().expect("picture");
        let a = asset(&p, &text("asset"))?;
        let key = match text("place") {
            k if k.is_empty() && input["lat"].is_null() => a.map(name).unwrap_or_default(),
            k => k,
        };
        let at = place(&p, &key, input)?;
        let alt = input["alt_m"]
            .as_f64()
            .or_else(|| a.and_then(|a| a.location.as_ref()?.position.as_ref().map(c2_node::heights::msl)))
            .or(at.alt)
            .unwrap_or(0.0);
        (at, a.map(limits), alt.max(0.0))
    };
    let time_ms = if hours > 0.0 {
        now_ms() + (hours * 3_600_000.0) as i64
    } else {
        0
    };
    let samples = ask(
        link,
        query::Body::WeatherAt(WeatherAt {
            points: vec![Point4 {
                lat_deg: at.lat,
                lon_deg: at.lon,
                alt_m: alt,
                time_ms,
            }],
            model: String::new(),
        }),
    )
    .await?;
    let when = if hours > 0.0 {
        format!("in {hours:.0} h")
    } else {
        "now".into()
    };
    let mut out = vec![format!(
        "Weather at {} ({:.4}, {:.4}), {when}:",
        at.label, at.lat, at.lon
    )];
    if samples.is_empty() {
        out.push("No weather model is held on this node.".into());
    }
    let (mut wind, mut gust) = (0.0_f64, 0.0_f64);
    let answered: Vec<&WeatherSample> = samples.iter().filter(|s| forecast(s)).collect();
    if !samples.is_empty() && answered.is_empty() {
        out.push(nothing(&samples));
    }
    for s in answered {
        let (line, w, g) = sample_line(s, alt);
        wind = wind.max(w);
        gust = gust.max(g);
        out.push(format!("- {}: {line}", run_text(s)));
    }
    if let Some(v) = lim.as_ref().and_then(|l| verdict(l, wind, gust)) {
        out.push(v);
    }
    Ok(out.join("\n"))
}

/// The weather along the straight way from an asset to a place, at its height, timed at its cruise.
pub async fn weather_along(link: &Link, input: &Value) -> Result<String, String> {
    let text = |k: &str| input[k].as_str().unwrap_or_default().trim().to_string();
    let (from, to, lim, alt) = {
        let p = link.picture.lock().expect("picture");
        let a = asset(&p, &text("asset"))?.ok_or("say which asset")?;
        let (lat, lon) = picture::position(a).ok_or(format!("{} has no position", name(a)))?;
        let own = a
            .location
            .as_ref()
            .and_then(|l| l.position.as_ref())
            .map_or(0.0, c2_node::heights::msl);
        let to = place(&p, &text("to"), input)?;
        let alt = input["alt_m"].as_f64().unwrap_or(own).max(0.0);
        (
            Place {
                label: name(a),
                lat,
                lon,
                alt: Some(own),
            },
            to,
            limits(a),
            alt,
        )
    };
    let metres = c2_node::capable::distance_m(from.lat, from.lon, to.lat, to.lon);
    let now = now_ms();
    let flight_s = if lim.cruise > 0.0 {
        metres / lim.cruise
    } else {
        0.0
    };
    let path = vec![
        Point4 {
            lat_deg: from.lat,
            lon_deg: from.lon,
            alt_m: alt,
            time_ms: now,
        },
        Point4 {
            lat_deg: to.lat,
            lon_deg: to.lon,
            alt_m: alt,
            time_ms: now + (flight_s * 1000.0) as i64,
        },
    ];
    let samples = ask(
        link,
        query::Body::WeatherAlong(WeatherAlong {
            path,
            spacing_m: (metres / 20.0).max(250.0),
            model: String::new(),
        }),
    )
    .await?;
    let course = {
        let north = to.lat - from.lat;
        let east = (to.lon - from.lon) * from.lat.to_radians().cos();
        east.atan2(north)
    };
    let mut out = vec![format!(
        "{} to {}: {:.1} km on {:03.0}°, at {alt:.0} m{}",
        from.label,
        to.label,
        metres / 1000.0,
        course.to_degrees().rem_euclid(360.0),
        if flight_s > 0.0 {
            format!(", {} at cruise in still air", duration(flight_s))
        } else {
            String::new()
        }
    )];
    if samples.is_empty() {
        out.push("No weather model is held on this node.".into());
    }
    let mut by_model: HashMap<&str, Vec<&WeatherSample>> = HashMap::new();
    for s in &samples {
        by_model.entry(s.model.as_str()).or_default().push(s);
    }
    // The models that forecast the wind somewhere along it; the radar networks left out.
    by_model.retain(|_, list| list.iter().any(|s| forecast(s)));
    if !samples.is_empty() && by_model.is_empty() {
        out.push(nothing(&samples));
    }
    let mut models: Vec<_> = by_model.into_iter().collect();
    models.sort_by_key(|(m, _)| *m);
    let (mut wind, mut gust) = (0.0_f64, 0.0_f64);
    for (model, list) in models {
        let held: Vec<&&WeatherSample> = list.iter().filter(|s| s.why.is_empty()).collect();
        if held.is_empty() {
            out.push(format!("- {model}: {}", list[0].why));
            continue;
        }
        let v = |s: &WeatherSample, k: &str| s.values.get(k).copied();
        let (mut worst_w, mut worst_g, mut at_w, mut at_g) = (0.0_f64, 0.0_f64, 0.0, 0.0);
        let (mut head, mut ice, mut edr) = (0.0, 0.0_f64, 0.0_f64);
        for s in &held {
            let w = speed(v(s, "u"), v(s, "v"))
                .map_or(0.0, |w| w.1)
                .max(speed(v(s, "u10"), v(s, "v10")).map_or(0.0, |w| w.1));
            if w > worst_w {
                (worst_w, at_w) = (w, s.along_m);
            }
            let g = v(s, "gust").unwrap_or(0.0);
            if g > worst_g {
                (worst_g, at_g) = (g, s.along_m);
            }
            // The wind's component against the course: positive a headwind.
            if let (Some(u), Some(vv)) = (v(s, "u"), v(s, "v")) {
                head -= u * course.sin() + vv * course.cos();
            }
            ice = ice.max(v(s, "ice").unwrap_or(0.0));
            edr = edr.max(v(s, "edr").unwrap_or(0.0));
        }
        head /= held.len() as f64;
        let mut parts = vec![
            format!(
                "worst wind {worst_w:.0} m/s ({:.1} km along)",
                at_w / 1000.0
            ),
            format!(
                "worst surface gust {worst_g:.0} m/s ({:.1} km along)",
                at_g / 1000.0
            ),
            if head >= 0.0 {
                format!("headwind {head:.0} m/s on average")
            } else {
                format!("tailwind {:.0} m/s on average", -head)
            },
        ];
        if lim.cruise > head && lim.cruise > 0.0 && metres > 0.0 {
            parts.push(format!(
                "{} in this wind",
                duration(metres / (lim.cruise - head))
            ));
        } else if lim.cruise > 0.0 {
            parts.push("it can't make headway in this wind".into());
        }
        if ice >= 0.5 {
            parts.push(format!("icing up to {}", grade(ice, &SEVERITY)));
        }
        if edr >= 0.15 {
            parts.push(format!("turbulence up to {}", turbulence(edr)));
        }
        let skipped = list.len() - held.len();
        if skipped > 0 {
            parts.push(format!("{skipped} of {} points not held", list.len()));
        }
        out.push(format!("- {}: {}", run_text(held[0]), parts.join(", ")));
        wind = wind.max(worst_w);
        gust = gust.max(worst_g);
    }
    if let Some(v) = verdict(&lim, wind, gust) {
        out.push(v);
    }
    Ok(out.join("\n"))
}
