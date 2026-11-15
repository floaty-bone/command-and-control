//! The flight briefing's hazards and forecasts (WEATHER_PLAN.md step 4), from NOAA's Aviation Weather Center: every
//! international SIGMET, the US SIGMETs and AIRMETs, the G-AIRMETs, every pilot and aircraft report, and every
//! airfield's forecast (TAF). Each format reads its answer straight into items; a hazard carries its volume
//! (`WxHazard`: area, base and top, validity, movement), so the nodes that hold it have it for their routes. Flight
//! levels are read at standard pressure, as aviation does: FL190 is 19,000 ft, 5,791 m.

use serde_json::Value;

use super::adapters::{safe_id, Item};
use super::file::SourceFile;
use crate::pb::{LatLon, WxHazard};
use crate::sources::timestamp;

/// The formats read here.
pub const FORMATS: &[&str] = &["awc-isigmet", "awc-airsigmet", "awc-gairmet", "awc-aircraftreports", "awc-taf", "rdt"];

const FT: f64 = 0.3048;
const KT: f64 = 0.514_444;

pub fn is_aviation(format: &str) -> bool {
    FORMATS.contains(&format)
}

/// What `body` holds, in the file's format, now being `now_ms`. Everything goes in the file's first layer.
pub fn read(f: &SourceFile, body: &[u8], now_ms: i64) -> Result<Vec<Item>, String> {
    match f.format.as_str() {
        "awc-isigmet" => Ok(json(body)?.iter().filter_map(isigmet).filter(|i| in_force(i, now_ms)).collect()),
        "awc-airsigmet" => Ok(json(body)?.iter().filter_map(airsigmet).filter(|i| in_force(i, now_ms)).collect()),
        "awc-gairmet" => Ok(gairmets(&json(body)?, now_ms)),
        "awc-aircraftreports" => reports(body),
        "awc-taf" => tafs(body),
        "rdt" => storm_cells(body),
        other => Err(format!("no adapter for {other}")),
    }
}

fn json(body: &[u8]) -> Result<Vec<Value>, String> {
    match serde_json::from_slice::<Value>(body).map_err(|e| format!("not JSON: {e}"))? {
        Value::Array(a) => Ok(a),
        _ => Err("not a list".into()),
    }
}

/// Still in force: a hazard whose time is over is not published at all.
fn in_force(item: &Item, now_ms: i64) -> bool {
    item.hazard.as_ref().and_then(|h| h.valid_to.as_ref()).is_none_or(|t| crate::sources::ms(t) > now_ms)
}

fn num(v: &Value, key: &str) -> Option<f64> {
    match v.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn text(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// An ISO time, or seconds since the epoch, as milliseconds.
fn time_of(v: &Value, key: &str) -> Option<i64> {
    match v.get(key)? {
        Value::Number(n) => n.as_f64().map(|s| (s * 1000.0) as i64),
        Value::String(s) => iso_ms(s),
        _ => None,
    }
}

fn iso_ms(s: &str) -> Option<i64> {
    crate::sources::parse_iso(s.trim())
}

/// The ring its coordinates make, listed open, and its middle; None for fewer than three points.
fn ring(v: &Value) -> Option<(Vec<LatLon>, (f64, f64))> {
    let mut pts: Vec<LatLon> = v
        .get("coords")?
        .as_array()?
        .iter()
        .filter_map(|c| Some(LatLon { lat_deg: num(c, "lat")?, lon_deg: num(c, "lon")? }))
        .collect();
    if pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    if pts.len() < 3 {
        return None;
    }
    let n = pts.len() as f64;
    let mid = (pts.iter().map(|p| p.lat_deg).sum::<f64>() / n, pts.iter().map(|p| p.lon_deg).sum::<f64>() / n);
    Some((pts, mid))
}

/// A compass point as degrees: "SW" is 225.
fn compass(s: &str) -> Option<f64> {
    const POINTS: [&str; 16] = ["N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW", "NW", "NNW"];
    POINTS.iter().position(|p| *p == s.trim()).map(|i| i as f64 * 22.5)
}

/// "FL190" or "SFC/FL190" as a label.
fn levels_text(base_m: f64, top_m: f64) -> String {
    let fl = |m: f64| format!("FL{:03.0}", m / FT / 100.0);
    match (base_m > 0.0, top_m > 0.0) {
        (false, true) => format!("SFC–{}", fl(top_m)),
        (true, true) => format!("{}–{}", fl(base_m), fl(top_m)),
        (true, false) => format!("Above {}", fl(base_m)),
        (false, false) => String::new(),
    }
}

fn hazard_item(id: String, name: String, h: WxHazard, mid: (f64, f64), raw: String, mut tags: Vec<(String, String)>, time_ms: Option<i64>) -> Item {
    let levels = levels_text(h.base_m, h.top_m);
    // As a briefing reads it: valid when, moving where.
    let when = |t: &Option<prost_types::Timestamp>| t.as_ref().map(|t| day_time(crate::sources::ms(t))).unwrap_or_default();
    tags.insert(0, ("Valid".into(), format!("{}–{}", when(&h.valid_from), when(&h.valid_to))));
    if h.speed_mps > 0.0 {
        const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
        let to = POINTS[((h.moving_to_deg / 45.0).round() as usize) % 8];
        tags.insert(1, ("Moving".into(), format!("{to} {:.0} kt", h.speed_mps / KT)));
    }
    if !levels.is_empty() {
        tags.insert(0, ("Levels".into(), levels));
    }
    tags.insert(0, ("Report".into(), raw));
    Item {
        id: safe_id(&id),
        layer: 0,
        name,
        kind: h.kind.clone(),
        coords: vec![mid],
        tags,
        time_ms,
        magnitude: 0.0,
        hazard: Some(h),
    }
}

/// An international SIGMET: its FIR, hazard, levels, validity and movement.
fn isigmet(v: &Value) -> Option<Item> {
    let (area, mid) = ring(v)?;
    let from = time_of(v, "validTimeFrom")?;
    let to = time_of(v, "validTimeTo")?;
    let kind = text(v, "hazard");
    let fir = text(v, "firId");
    let speed_kt = num(v, "spd").unwrap_or(0.0);
    let h = WxHazard {
        kind: kind.clone(),
        // The qualifier says how it is seen (EMBD, OBSC, FRQ) or what it is (ERUPTION MT SANGAY): a severity only
        // when it says SEV.
        severity: if text(v, "qualifier").contains("SEV") { "SEV".into() } else { String::new() },
        base_m: num(v, "base").unwrap_or(0.0) * FT,
        top_m: num(v, "top").unwrap_or(0.0) * FT,
        valid_from: Some(timestamp(from)),
        valid_to: Some(timestamp(to)),
        // SIGMETs say where it moves to: MOV W.
        moving_to_deg: compass(&text(v, "dir")).unwrap_or(0.0),
        speed_mps: if compass(&text(v, "dir")).is_some() { speed_kt * KT } else { 0.0 },
        area,
        product: "SIGMET".into(),
        issuer: fir.clone(),
    };
    let id = format!("{fir}-{}-{}", text(v, "seriesId"), from / 1000);
    let name = format!("{kind} · {}", text(v, "firName"));
    let mut tags = vec![("FIR".into(), text(v, "firName"))];
    if !text(v, "qualifier").is_empty() {
        tags.push(("Qualifier".into(), text(v, "qualifier")));
    }
    Some(hazard_item(id, name, h, mid, text(v, "rawSigmet"), tags, Some(from)))
}

/// A US SIGMET or AIRMET (convective SIGMETs among them). Its movement is where it comes from: MOV FROM 25025KT.
fn airsigmet(v: &Value) -> Option<Item> {
    let (area, mid) = ring(v)?;
    let from = time_of(v, "validTimeFrom")?;
    let to = time_of(v, "validTimeTo")?;
    let product = text(v, "airSigmetType");
    let kind = text(v, "hazard");
    let from_deg = num(v, "movementDir");
    let h = WxHazard {
        kind: kind.clone(),
        severity: num(v, "severity").map_or(String::new(), |s| format!("{s:.0}")),
        base_m: num(v, "altitudeLow1").unwrap_or(0.0) * FT,
        top_m: num(v, "altitudeHi1").unwrap_or(0.0) * FT,
        valid_from: Some(timestamp(from)),
        valid_to: Some(timestamp(to)),
        moving_to_deg: from_deg.map_or(0.0, |d| (d + 180.0) % 360.0),
        speed_mps: from_deg.and(num(v, "movementSpd")).unwrap_or(0.0) * KT,
        area,
        product: product.clone(),
        issuer: text(v, "icaoId"),
    };
    let id = format!("{}-{}-{}", text(v, "icaoId"), text(v, "seriesId"), from / 1000);
    let name = format!("{kind} · {product} {}", text(v, "seriesId"));
    Some(hazard_item(id, name, h, mid, text(v, "rawAirSigmet"), Vec::new(), Some(from)))
}

/// The G-AIRMETs: a snapshot of each hazard every three hours. Only the snapshot nearest now is kept of each, valid
/// for the hour and a half either side of its time.
fn gairmets(list: &[Value], now_ms: i64) -> Vec<Item> {
    const HALF: i64 = 90 * 60_000;
    let mut best: std::collections::BTreeMap<String, (i64, &Value)> = std::collections::BTreeMap::new();
    for v in list {
        let Some(t) = time_of(v, "validTime") else { continue };
        if t + HALF <= now_ms {
            continue;
        }
        let key = format!("{}-{}-{}", text(v, "product"), text(v, "tag"), text(v, "hazard"));
        let e = best.entry(key).or_insert((t, v));
        if (t - now_ms).abs() < (e.0 - now_ms).abs() {
            *e = (t, v);
        }
    }
    best.into_iter()
        .filter_map(|(key, (t, v))| {
            let (area, mid) = ring(v)?;
            let level = |k: &str| match text(v, k).as_str() {
                "SFC" | "" => 0.0,
                // "FZL": the freezing level, which the model gives; the volume is said from the surface.
                s => s.parse::<f64>().map_or(0.0, |fl| fl * 100.0 * FT),
            };
            let kind = text(v, "hazard");
            let h = WxHazard {
                kind: kind.clone(),
                severity: text(v, "severity"),
                base_m: level("base"),
                top_m: level("top"),
                valid_from: Some(timestamp(t - HALF)),
                valid_to: Some(timestamp(t + HALF)),
                area,
                product: "G-AIRMET".into(),
                issuer: "KKCI".into(),
                ..Default::default()
            };
            let due = text(v, "due_to");
            let raw = format!("G-AIRMET {} {} {} valid {}", text(v, "product"), text(v, "tag"), kind, text(v, "validTime"));
            let tags = if due.is_empty() { Vec::new() } else { vec![("Due to".into(), due)] };
            Some(hazard_item(key, format!("{kind} · G-AIRMET"), h, mid, raw, tags, Some(t)))
        })
        .collect()
}

/// Pilot and aircraft reports, worldwide (the bulk CSV). Every PIREP; an AIREP only when it reports turbulence or
/// icing (the rest are routine position reports). Moderate or worse is a hazard for an hour, a thousand feet either
/// side of where it was met unless the report gives its layer.
fn reports(body: &[u8]) -> Result<Vec<Item>, String> {
    let mut r = csv::ReaderBuilder::new().flexible(true).from_reader(body);
    let head: Vec<String> = r.headers().map_err(|e| e.to_string())?.iter().map(str::to_string).collect();
    // Some columns repeat (two turbulence layers, two icing layers): the first of each is taken.
    let col = |name: &str| head.iter().position(|h| h == name);
    let need = |name: &str| col(name).ok_or_else(|| format!("no {name} column"));
    let (lat_i, lon_i, alt_i, time_i) = (need("latitude")?, need("longitude")?, need("altitude_ft_msl")?, need("observation_time")?);
    let (type_i, raw_i, ac_i) = (need("report_type")?, need("raw_text")?, need("aircraft_ref")?);
    let (tb_i, tbb_i, tbt_i) = (need("turbulence_intensity")?, col("turbulence_base_ft_msl"), col("turbulence_top_ft_msl"));
    let (ic_i, icb_i, ict_i) = (need("icing_intensity")?, col("icing_base_ft_msl"), col("icing_top_ft_msl"));
    let mut out = Vec::new();
    for rec in r.records().flatten() {
        let get = |i: usize| rec.get(i).unwrap_or("").trim();
        let getn = |i: Option<usize>| i.and_then(|i| get(i).parse::<f64>().ok());
        let (Ok(lat), Ok(lon)) = (get(lat_i).parse::<f64>(), get(lon_i).parse::<f64>()) else { continue };
        let Some(t) = iso_ms(get(time_i)) else { continue };
        let kind = get(type_i).to_string();
        let (tb, ic) = (get(tb_i).to_string(), get(ic_i).to_string());
        let felt = |s: &str| !s.is_empty() && s != "NEG" && s != "SMTH" && s != "NONE";
        if kind == "AIREP" && !felt(&tb) && !felt(&ic) {
            continue;
        }
        let alt_ft = get(alt_i).parse::<f64>().ok();
        let severe = |s: &str| s.contains("MOD") || s.contains("SEV") || s.contains("EXTRM");
        // Turbulence first: it is what a report is most often about.
        let hit = if severe(&tb) {
            Some(("TURB", tb.clone(), getn(tbb_i), getn(tbt_i)))
        } else if severe(&ic) {
            Some(("ICE", ic.clone(), getn(icb_i), getn(ict_i)))
        } else {
            None
        };
        let hazard = hit.map(|(k, sev, base, top)| {
            let at = alt_ft.unwrap_or(0.0);
            WxHazard {
                kind: k.into(),
                severity: sev,
                base_m: base.unwrap_or((at - 1000.0).max(0.0)) * FT,
                top_m: top.unwrap_or(at + 1000.0) * FT,
                valid_from: Some(timestamp(t)),
                valid_to: Some(timestamp(t + 3_600_000)),
                product: "PIREP".into(),
                ..Default::default()
            }
        });
        let ac = get(ac_i).to_string();
        let mut tags = vec![("Report".to_string(), get(raw_i).to_string())];
        if let Some(a) = alt_ft {
            tags.push(("Level".into(), format!("FL{:03.0}", a / 100.0)));
        }
        if felt(&tb) {
            tags.push(("Turbulence".into(), tb.clone()));
        }
        if felt(&ic) {
            tags.push(("Icing".into(), ic.clone()));
        }
        if !ac.is_empty() {
            tags.push(("Aircraft".into(), ac.clone()));
        }
        let what = match &hazard {
            Some(h) => format!("{} {}", h.severity, h.kind),
            None if felt(&tb) => format!("{tb} TURB"),
            None if felt(&ic) => format!("{ic} ICE"),
            None => kind.clone(),
        };
        out.push(Item {
            id: safe_id(&format!("{}-{ac}-{:.3}-{:.3}", t / 1000, lat, lon)),
            layer: 0,
            name: what,
            kind: if hazard.is_some() { "hazard".into() } else { kind.to_ascii_lowercase().replace(' ', "-") },
            coords: vec![(lat, lon)],
            tags,
            time_ms: Some(t),
            magnitude: 0.0,
            hazard,
        });
    }
    Ok(out)
}

/// Meteosat's storm cells (RDT, Rapid Developing Thunderstorms, from EUMETSAT's nowcasting centre) come every 15
/// minutes for its disk; EUMETView's WFS holds years of them, so the newest slot is asked for by its exact time
/// (its `>=` filter answers nothing), newest first: a slot comes about half an hour after its time.
pub async fn fetch_rdt(f: &SourceFile, now_ms: i64) -> Result<Vec<u8>, String> {
    const SLOT: i64 = 15 * 60_000;
    let newest = now_ms.div_euclid(SLOT) * SLOT;
    let mut last = String::from("no storm cells in the last hour");
    for k in 0..5 {
        let filter = format!("time = '{}'", iso_of(newest - k * SLOT));
        let url = format!(
            "{}?service=WFS&version=2.0.0&request=GetFeature&typeNames=msg_fes:rdt&outputFormat=application/json&CQL_FILTER={}",
            f.url,
            super::http::encode(&filter)
        );
        let req = super::http::Request {
            url: &url,
            form: None,
            timeout: std::time::Duration::from_secs(60),
            max_bytes: f.max_mb as usize * 1_000_000,
            range: None,
        };
        match super::http::fetch(&req).await {
            // An empty slot answers a collection of nothing, about 150 bytes.
            Ok(body) if body.len() > 200 => return Ok(body.to_vec()),
            Ok(_) => {}
            Err(why) => last = why,
        }
    }
    Err(last)
}

/// "2026-11-05T17:30:00Z".
fn iso_of(ms: i64) -> String {
    let s = ms.div_euclid(1000);
    let (y, m, d) = civil(s.div_euclid(86_400));
    let rest = s.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The year, month and day of a count of days since 1970 (Howard Hinnant's civil-from-days).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The cells of one slot: each a hazard from the surface to its cloud top (its pressure as a height at the standard
/// atmosphere), moving as the product says (km/h), in force for 45 minutes, so a late slot doesn't leave a gap.
fn storm_cells(body: &[u8]) -> Result<Vec<Item>, String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| format!("not JSON: {e}"))?;
    let features = v.get("features").and_then(Value::as_array).ok_or("no features")?;
    let mut out = Vec::new();
    for f in features {
        let p = f.get("properties").cloned().unwrap_or_default();
        let Some(t) = time_of(&p, "time") else { continue };
        // The outer ring of its first polygon.
        let Some(outer) = f.pointer("/geometry/coordinates/0/0").and_then(Value::as_array) else { continue };
        let mut area: Vec<LatLon> = outer
            .iter()
            .filter_map(|c| Some(LatLon { lat_deg: c.get(1)?.as_f64()?, lon_deg: c.get(0)?.as_f64()? }))
            .collect();
        if area.len() > 1 && area.first() == area.last() {
            area.pop();
        }
        if area.len() < 3 {
            continue;
        }
        let n = area.len() as f64;
        let mid = (area.iter().map(|q| q.lat_deg).sum::<f64>() / n, area.iter().map(|q| q.lon_deg).sum::<f64>() / n);
        // Cloud-top pressure in hPa (older products gave Pa).
        let top_m = num(&p, "CTPressure").map_or(0.0, |hpa| {
            let hpa = if hpa > 1100.0 { hpa / 100.0 } else { hpa };
            44_330.8 * (1.0 - (hpa / 1013.25).powf(0.190_263))
        });
        let to_deg = num(&p, "MvtDirecti").unwrap_or(0.0);
        let speed_kmh = num(&p, "MvtSpeed").unwrap_or(0.0);
        let phase = text(&p, "PhaseLife").replace('_', " ");
        let h = WxHazard {
            kind: "TS".into(),
            base_m: 0.0,
            top_m,
            valid_from: Some(timestamp(t)),
            valid_to: Some(timestamp(t + 45 * 60_000)),
            moving_to_deg: to_deg,
            speed_mps: speed_kmh / 3.6,
            area,
            product: "RDT".into(),
            issuer: "EUMETSAT".into(),
            ..Default::default()
        };
        let fl = format!("FL{:03.0}", top_m / FT / 100.0);
        let raw = format!("RDT storm cell {} · {phase} · top {fl} · moving {to_deg:.0}° {speed_kmh:.0} km/h", text(&p, "time"));
        let mut tags = vec![("Phase".to_string(), phase.clone())];
        if let Some(bt) = num(&p, "BTmin") {
            tags.push(("Coldest top".into(), format!("{bt:.0} °C")));
        }
        if let Some(r) = num(&p, "CRainRate") {
            tags.push(("Rain rate".into(), format!("{r:.1} mm/h")));
        }
        let id = format!("{}-{}", t / 1000, text(f, "id"));
        out.push(hazard_item(id, format!("Storm cell · {phase}"), h, mid, raw, tags, Some(t)));
    }
    Ok(out)
}

/// Every airfield's forecast (the bulk XML): the raw TAF first, then each change group decoded on its own line.
fn tafs(body: &[u8]) -> Result<Vec<Item>, String> {
    use quick_xml::events::Event as Xml;
    let text = String::from_utf8_lossy(body);
    let mut reader = quick_xml::Reader::from_str(&text);
    let mut out = Vec::new();
    let mut path: Vec<String> = Vec::new();
    let mut taf: Option<Taf> = None;
    let mut group: Option<Group> = None;
    loop {
        match reader.read_event().map_err(|e| format!("TAF XML: {e}"))? {
            Xml::Start(e) => {
                let name = e.name().as_ref().to_string();
                match name.as_str() {
                    "TAF" => taf = Some(Taf::default()),
                    "forecast" => group = Some(Group::default()),
                    _ => {}
                }
                path.push(name);
            }
            Xml::Empty(e) => {
                if e.name().as_ref() == "sky_condition"
                    && let Some(g) = group.as_mut()
                {
                    let attr = |k: &str| e.attributes().flatten().find(|a| a.key.as_ref() == k).and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok().map(|v| v.to_string()));
                    let cover = attr("sky_cover").unwrap_or_default();
                    let base = attr("cloud_base_ft_agl").and_then(|b| b.parse::<f64>().ok());
                    g.sky.push(match base {
                        Some(b) => format!("{cover} {:03.0}", b / 100.0),
                        None => cover,
                    });
                }
            }
            Xml::Text(t) => {
                let v = quick_xml::escape::unescape(&t.xml10_content()).map(|s| s.to_string()).unwrap_or_default();
                set(&path, &v, taf.as_mut(), group.as_mut());
            }
            Xml::CData(t) => {
                let v = t.into_inner().to_string();
                set(&path, &v, taf.as_mut(), group.as_mut());
            }
            Xml::End(e) => {
                match e.name().as_ref() {
                    "forecast" => {
                        if let (Some(t), Some(g)) = (taf.as_mut(), group.take()) {
                            t.groups.push(g);
                        }
                    }
                    "TAF" => {
                        if let Some(t) = taf.take()
                            && let Some(item) = taf_item(t)
                        {
                            out.push(item);
                        }
                    }
                    _ => {}
                }
                path.pop();
            }
            Xml::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Taf {
    raw: String,
    station: String,
    issued: String,
    lat: Option<f64>,
    lon: Option<f64>,
    groups: Vec<Group>,
}

#[derive(Default)]
struct Group {
    from: String,
    to: String,
    change: String,
    probability: String,
    wind_dir: String,
    wind_kt: String,
    gust_kt: String,
    vis_sm: String,
    wx: String,
    sky: Vec<String>,
}

fn set(path: &[String], v: &str, taf: Option<&mut Taf>, group: Option<&mut Group>) {
    let Some(leaf) = path.last() else { return };
    if let Some(g) = group {
        match leaf.as_str() {
            "fcst_time_from" => g.from = v.into(),
            "fcst_time_to" => g.to = v.into(),
            "change_indicator" => g.change = v.into(),
            "probability" => g.probability = v.into(),
            "wind_dir_degrees" => g.wind_dir = v.into(),
            "wind_speed_kt" => g.wind_kt = v.into(),
            "wind_gust_kt" => g.gust_kt = v.into(),
            "visibility_statute_mi" => g.vis_sm = v.into(),
            "wx_string" => g.wx = v.into(),
            _ => {}
        }
        return;
    }
    if let Some(t) = taf {
        match leaf.as_str() {
            "raw_text" => t.raw = v.trim().into(),
            "station_id" => t.station = v.into(),
            "issue_time" => t.issued = v.into(),
            "latitude" => t.lat = v.parse().ok(),
            "longitude" => t.lon = v.parse().ok(),
            _ => {}
        }
    }
}

/// "05 17:58Z": the day of the month and the time, UTC, as a briefing writes it.
fn day_time(ms: i64) -> String {
    let s = ms.div_euclid(1000);
    let (days, rest) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // The day of the month from the days since 1970 (Howard Hinnant's civil-from-days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    format!("{d:02} {:02}:{:02}Z", rest / 3600, rest % 3600 / 60)
}

/// "05 18Z" from an ISO time.
fn day_hour(iso: &str) -> String {
    match iso.get(8..10).zip(iso.get(11..13)) {
        Some((d, h)) => format!("{d} {h}Z"),
        None => iso.into(),
    }
}

fn taf_item(mut t: Taf) -> Option<Item> {
    let (lat, lon) = (t.lat?, t.lon?);
    // In time order, the base forecast before what changes from the same hour.
    t.groups.sort_by(|a, b| (&a.from, !a.change.is_empty()).cmp(&(&b.from, !b.change.is_empty())));
    let mut tags = vec![("Report".to_string(), t.raw.clone())];
    for g in &t.groups {
        let label = match g.change.as_str() {
            "" => "Base".to_string(),
            "PROB" => format!("PROB{}", g.probability),
            c => c.to_string(),
        };
        let mut parts = Vec::new();
        if !g.wind_kt.is_empty() {
            let gust = if g.gust_kt.is_empty() { String::new() } else { format!("G{}", g.gust_kt) };
            parts.push(format!("{}° {}{} kt", g.wind_dir, g.wind_kt, gust));
        }
        if !g.vis_sm.is_empty() {
            parts.push(format!("{} SM", g.vis_sm));
        }
        if !g.wx.is_empty() {
            parts.push(g.wx.clone());
        }
        if !g.sky.is_empty() {
            parts.push(g.sky.join(" "));
        }
        tags.push((format!("{label} {}–{}", day_hour(&g.from), day_hour(&g.to)), parts.join(" · ")));
    }
    Some(Item {
        id: safe_id(&t.station),
        layer: 0,
        name: t.station.clone(),
        kind: "taf".into(),
        coords: vec![(lat, lon)],
        tags,
        time_ms: iso_ms(&t.issued),
        magnitude: 0.0,
        hazard: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(format: &str) -> SourceFile {
        SourceFile::parse(&format!(
            "id = \"x\"\nname = \"x\"\ngroup = \"Flight weather\"\nshape = \"live\"\ntier = \"event\"\nformat = \"{format}\"\nurl = \"https://x\"\nlicence = \"x\"\nattribution = \"x\"\n[[layers]]\nid = \"l\"\nname = \"L\"\nstyle = \"area\"\n"
        ))
        .unwrap()
    }

    const NOW: i64 = 1_793_890_000_000;

    /// Today's real answers, saved in a folder: `C2_AWC_DIR=<dir> cargo test -p c2-node --lib real_answers -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_answers() {
        let dir = std::env::var("C2_AWC_DIR").unwrap();
        let now = crate::node::Node::now_ms();
        let read_file = |name: &str| std::fs::read(format!("{dir}/{name}")).unwrap();
        let gunzip = |b: Vec<u8>| {
            use std::io::Read;
            let mut out = Vec::new();
            flate2::read::MultiGzDecoder::new(&b[..]).read_to_end(&mut out).unwrap();
            out
        };
        for (format, name) in [("awc-isigmet", "isigmet.json"), ("awc-airsigmet", "airsigmet.json"), ("awc-gairmet", "gairmet.json")] {
            let items = read(&file(format), &read_file(name), now).unwrap();
            let areas = items.iter().filter(|i| i.hazard.as_ref().is_some_and(|h| h.area.len() >= 3)).count();
            println!("{format}: {} items, {areas} with areas; first {:?}", items.len(), items.first().map(|i| (i.name.clone(), i.tags.get(1).cloned())));
            assert!(areas == items.len());
        }
        let reps = read(&file("awc-aircraftreports"), &gunzip(read_file("air.csv.gz")), now).unwrap();
        println!("reports: {} kept, {} hazards", reps.len(), reps.iter().filter(|i| i.hazard.is_some()).count());
        let tafs = read(&file("awc-taf"), &gunzip(read_file("tafs.xml.gz")), now).unwrap();
        println!("tafs: {}; {:?}", tafs.len(), tafs.first().map(|t| &t.tags[..t.tags.len().min(3)]));
        assert!(tafs.len() > 2_000 && reps.len() > 100);
    }

    #[test]
    fn an_international_sigmet_is_its_volume_moving_where_it_says() {
        let body = br#"[{"icaoId":"SEGU","firId":"SEFG","firName":"SEFG GUAYAQUIL","validTimeFrom":1793879880,"validTimeTo":1793901480,"seriesId":"3","hazard":"VA","qualifier":"ERUPTION MT SANGAY","base":0,"top":19000,"geom":"AREA","coords":[{"lon":-78.333,"lat":-2},{"lon":-78.333,"lat":-2.017},{"lon":-79.033,"lat":-2.3},{"lon":-79.067,"lat":-2.117},{"lon":-78.333,"lat":-2}],"dir":"W","spd":"15","rawSigmet":"SEFG SIGMET 3 VALID 051158/051758 SEGU- VA"}]"#;
        let items = read(&file("awc-isigmet"), body, NOW).unwrap();
        let h = items[0].hazard.as_ref().unwrap();
        assert_eq!((h.kind.as_str(), h.product.as_str(), h.issuer.as_str()), ("VA", "SIGMET", "SEFG"));
        assert_eq!(h.area.len(), 4, "the ring, open");
        assert!((h.top_m - 5_791.2).abs() < 0.1 && h.base_m == 0.0);
        assert_eq!(h.moving_to_deg, 270.0);
        assert!((h.speed_mps - 7.72).abs() < 0.01);
        assert_eq!(items[0].tags[0].0, "Report");
        assert_eq!(items[0].tags[1], ("Levels".into(), "SFC–FL190".into()));
        assert_eq!(items[0].tags[2], ("Valid".into(), "05 11:58Z–05 17:58Z".into()));
        assert_eq!(items[0].tags[3], ("Moving".into(), "W 15 kt".into()));
        // Over by now: not published.
        assert!(read(&file("awc-isigmet"), body, 1_793_901_480_000).unwrap().is_empty());
    }

    #[test]
    fn a_convective_sigmet_moves_away_from_where_it_comes_from() {
        let body = br#"[{"icaoId":"KKCI","seriesId":"17C","validTimeFrom":1793897700,"validTimeTo":1793904900,"airSigmetType":"SIGMET","hazard":"CONVECTIVE","altitudeHi1":32000,"altitudeLow1":null,"movementDir":250,"movementSpd":25,"rawAirSigmet":"CONVECTIVE SIGMET 17C","severity":5,"coords":[{"lon":-98.989,"lat":38.467},{"lon":-95.977,"lat":37.397},{"lon":-97.61,"lat":34.695},{"lon":-98.989,"lat":38.467}]}]"#;
        let h = read(&file("awc-airsigmet"), body, NOW).unwrap().remove(0).hazard.unwrap();
        assert_eq!(h.moving_to_deg, 70.0, "MOV FROM 250");
        assert!((h.top_m - 9_753.6).abs() < 0.1);
    }

    #[test]
    fn a_g_airmet_keeps_the_snapshot_nearest_now() {
        let snap = |hour: u32, t: &str| format!(r#"{{"tag":"1E","forecastHour":{hour},"validTime":"{t}","hazard":"ICE","severity":"MOD","base":"120","top":"240","product":"ZULU","coords":[{{"lat":"47.6","lon":"-69.3"}},{{"lat":"45.6","lon":"-68.5"}},{{"lat":"44.3","lon":"-70.1"}}]}}"#);
        let body = format!("[{},{}]", snap(3, "2026-11-05T18:00:00.000Z"), snap(6, "2026-11-05T21:00:00.000Z"));
        // 17:00 UTC: the 18:00 snapshot.
        let items = read(&file("awc-gairmet"), body.as_bytes(), 1_793_898_000_000).unwrap();
        assert_eq!(items.len(), 1);
        let h = items[0].hazard.as_ref().unwrap();
        assert!((h.base_m - 3_657.6).abs() < 0.1 && (h.top_m - 7_315.2).abs() < 0.1 && h.severity == "MOD");
    }

    #[test]
    fn a_pirep_of_moderate_turbulence_is_a_hazard_and_a_routine_airep_is_dropped() {
        let head = "receipt_time,observation_time,mid_point_assumed,no_time_stamp,flt_lvl_range,above_ground_level_indicated,no_flt_lvl,bad_location,aircraft_ref,latitude,longitude,altitude_ft_msl,sky_cover,cloud_base_ft_msl,cloud_top_ft_msl,sky_cover,cloud_base_ft_msl,cloud_top_ft_msl,turbulence_type,turbulence_intensity,turbulence_base_ft_msl,turbulence_top_ft_msl,turbulence_freq,turbulence_type,turbulence_intensity,turbulence_base_ft_msl,turbulence_top_ft_msl,turbulence_freq,icing_type,icing_intensity,icing_base_ft_msl,icing_top_ft_msl,icing_type,icing_intensity,icing_base_ft_msl,icing_top_ft_msl,visibility_statute_mi,wx_string,temp_c,wind_dir_degrees,wind_speed_kt,vert_gust_kt,report_type,raw_text";
        let blank = |n: usize| ",".repeat(n);
        let pirep = format!("x,2026-11-05T17:19:00.000Z,,,,,,,B748,50.5,-40.0,32000{}MOD{}PIREP,QX UA /OV 5030N04000W /TM 1719 /FL320 /TP B748 /TB MOD", blank(8), blank(23));
        let airep = format!("x,2026-11-05T17:27:00.000Z,,,,,,,IBE03CP,45.7,-15.3,34800{}AIREP,ARP IBE03CP", blank(31));
        let body = format!("{head}\n{pirep}\n{airep}\n");
        let items = read(&file("awc-aircraftreports"), body.as_bytes(), NOW).unwrap();
        assert_eq!(items.len(), 1, "the routine AIREP dropped");
        let h = items[0].hazard.as_ref().unwrap();
        assert_eq!((h.kind.as_str(), h.severity.as_str()), ("TURB", "MOD"));
        assert!((h.base_m - 31_000.0 * FT).abs() < 0.1 && (h.top_m - 33_000.0 * FT).abs() < 0.1);
        assert_eq!(items[0].name, "MOD TURB");
    }

    #[test]
    fn a_storm_cell_is_a_volume_to_its_cloud_top_moving_as_it_says() {
        let body = br#"{"type":"FeatureCollection","features":[{"type":"Feature","id":"rdt.42","geometry":{"type":"MultiPolygon","coordinates":[[[[-3.98,34.76],[-3.98,34.69],[-3.84,34.54],[-3.81,34.72],[-3.98,34.76]]]]},"properties":{"BTmin":-51.07,"CTPressure":231,"MvtDirecti":83,"MvtSpeed":64.17,"PhaseLife":"Mature","CRainRate":2.2,"time":"2026-11-05T17:30:00Z"}}]}"#;
        let items = read(&file("rdt"), body, NOW).unwrap();
        let h = items[0].hazard.as_ref().unwrap();
        assert_eq!((h.kind.as_str(), h.product.as_str(), h.area.len()), ("TS", "RDT", 4));
        // 231 hPa is about 10,870 m at the standard atmosphere (226 hPa is the 11 km tropopause).
        assert!((h.top_m - 10_870.0).abs() < 10.0, "{}", h.top_m);
        assert!((h.speed_mps - 17.825).abs() < 0.01 && h.moving_to_deg == 83.0);
        assert_eq!(items[0].name, "Storm cell · Mature");
        assert_eq!(iso_of(1_793_899_800_000), "2026-11-05T17:30:00Z");
    }

    #[test]
    fn a_taf_is_its_raw_text_then_each_change_group() {
        let body = br#"<?xml version="1.0"?><response><data><TAF><raw_text><![CDATA[TAF KATW 051721Z 0518/0618 35013G26KT P6SM BKN024 TEMPO 0518/0521 6SM -SHRA BKN011]]></raw_text><station_id>KATW</station_id><issue_time>2026-11-05T17:21:00.000Z</issue_time><latitude>44.2519</latitude><longitude>-88.5260</longitude><forecast><fcst_time_from>2026-11-05T18:00:00.000Z</fcst_time_from><fcst_time_to>2026-11-06T02:00:00.000Z</fcst_time_to><wind_dir_degrees>350</wind_dir_degrees><wind_speed_kt>13</wind_speed_kt><wind_gust_kt>26</wind_gust_kt><visibility_statute_mi>6+</visibility_statute_mi><sky_condition sky_cover="BKN" cloud_base_ft_agl="2400"/></forecast><forecast><fcst_time_from>2026-11-05T18:00:00.000Z</fcst_time_from><fcst_time_to>2026-11-05T21:00:00.000Z</fcst_time_to><change_indicator>TEMPO</change_indicator><visibility_statute_mi>6</visibility_statute_mi><wx_string>-SHRA</wx_string><sky_condition sky_cover="BKN" cloud_base_ft_agl="1100"/></forecast></TAF></data></response>"#;
        let items = read(&file("awc-taf"), body, NOW).unwrap();
        assert_eq!(items.len(), 1);
        let t = &items[0];
        assert_eq!((t.name.as_str(), t.coords[0]), ("KATW", (44.2519, -88.526)));
        assert!(t.tags[0].1.starts_with("TAF KATW"));
        assert_eq!(t.tags[1], ("Base 05 18Z–06 02Z".into(), "350° 13G26 kt · 6+ SM · BKN 024".into()));
        assert_eq!(t.tags[2], ("TEMPO 05 18Z–05 21Z".into(), "6 SM · -SHRA · BKN 011".into()));
    }
}
