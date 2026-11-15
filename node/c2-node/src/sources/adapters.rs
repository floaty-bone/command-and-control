//! Adapters: what a fetched answer says, as items laid out in the source's layers. Each format turns its answer
//! into records (a JSON value per item, and its geometry); what follows is shared: the fields the file names, the
//! layer an item matches, and the tags the inspector may show.

use serde_json::Value;

use super::file::{Fields, LayerFile, SourceFile, Style};

/// One item of a source, before it is published.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Unique within the source, safe in an entity id.
    pub id: String,
    /// Index into the source's layers.
    pub layer: usize,
    pub name: String,
    pub kind: String,
    /// Latitude, longitude pairs in degrees: one for a point, more for a line or a ring.
    pub coords: Vec<(f64, f64)>,
    pub tags: Vec<(String, String)>,
    pub time_ms: Option<i64>,
    pub magnitude: f64,
    /// A weather hazard's volume (WEATHER_PLAN.md step 4), for the aviation formats.
    pub hazard: Option<crate::pb::WxHazard>,
}

/// A record before the file's fields are read from it.
struct Record {
    value: Value,
    style: Style,
    coords: Vec<(f64, f64)>,
    /// Which part of a multi-part geometry this is, when there are several.
    part: Option<usize>,
}

/// What `body` holds, read by the source's format.
pub fn read(file: &SourceFile, body: &[u8]) -> Result<Vec<Item>, String> {
    let records = match file.format.as_str() {
        "geojson" => geojson(body)?,
        "csv" => csv(body, &file.fields)?,
        f if super::aviation::is_aviation(f) => return super::aviation::read(file, body, crate::node::Node::now_ms()),
        other => return Err(format!("no adapter for {other}")),
    };
    let mut out = Vec::with_capacity(records.len());
    for (i, r) in records.into_iter().enumerate() {
        if let Some(item) = item(file, r, i) {
            out.push(item);
        }
    }
    Ok(out)
}

fn item(file: &SourceFile, r: Record, index: usize) -> Option<Item> {
    let layer = file
        .layers
        .iter()
        .position(|l| l.style == r.style && matches(l, &r.value))?;
    let f = &file.fields;
    let mut id =
        f.id.as_deref()
            .and_then(|p| text(&r.value, p))
            .unwrap_or_else(|| index.to_string());
    if let Some(part) = r.part {
        id = format!("{id}.{part}");
    }
    let id = safe_id(&id);
    let get = |p: &Option<String>| {
        p.as_deref()
            .and_then(|p| text(&r.value, p))
            .unwrap_or_default()
    };
    let tags = file.layers[layer]
        .tags
        .iter()
        .filter_map(|(label, path)| {
            let v = text(&r.value, path)?;
            (!v.is_empty()).then(|| (label.clone(), v))
        })
        .collect();
    Some(Item {
        id,
        layer,
        name: get(&f.name),
        kind: get(&f.kind),
        coords: r.coords,
        tags,
        time_ms: f.time.as_deref().and_then(|p| at(&r.value, p)),
        magnitude: f
            .magnitude
            .as_deref()
            .and_then(|p| number(&r.value, p))
            .unwrap_or(0.0),
        hazard: None,
    })
}

fn matches(layer: &LayerFile, v: &Value) -> bool {
    layer
        .matches
        .iter()
        .all(|(path, allowed)| text(v, path).is_some_and(|t| allowed.iter().any(|a| *a == t)))
        && layer
            .min
            .iter()
            .all(|(path, least)| number(v, path).is_some_and(|n| n >= *least))
}

/// The value at a dotted path: `properties.mag`, `geometry.coordinates.2`, or a CSV column.
fn at_path<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    if let Some(direct) = v.get(path) {
        return Some(direct);
    }
    let mut cur = v;
    for part in path.split('.') {
        cur = match cur {
            Value::Object(m) => m.get(part)?,
            Value::Array(a) => a.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn text(v: &Value, path: &str) -> Option<String> {
    match at_path(v, path)? {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn number(v: &Value, path: &str) -> Option<f64> {
    match at_path(v, path)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A time as milliseconds since 1970: a number (seconds if it is too small to be milliseconds), or RFC 3339.
fn at(v: &Value, path: &str) -> Option<i64> {
    if let Some(n) = number(v, path) {
        let ms = if n.abs() < 1e11 { n * 1000.0 } else { n };
        return Some(ms as i64);
    }
    crate::sources::parse_iso(&text(v, path)?)
}

/// Keeps what is safe in an entity id; anything else becomes `_`.
pub(crate) fn safe_id(s: &str) -> String {
    s.chars()
        .take(80)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn valid(lat: f64, lon: f64) -> bool {
    lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
}

// --- GeoJSON ----------------------------------------------------------------------------------

fn geojson(body: &[u8]) -> Result<Vec<Record>, String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| format!("not GeoJSON: {e}"))?;
    let features = match v["type"].as_str() {
        Some("FeatureCollection") => v["features"].as_array().cloned().unwrap_or_default(),
        Some("Feature") => vec![v],
        _ => return Err("not a GeoJSON feature collection".into()),
    };
    let mut out = Vec::new();
    for feature in features {
        let parts = geometry(&feature["geometry"]);
        let many = parts.len() > 1;
        for (i, (style, coords)) in parts.into_iter().enumerate() {
            out.push(Record {
                value: feature.clone(),
                style,
                coords,
                part: many.then_some(i),
            });
        }
    }
    Ok(out)
}

/// A GeoJSON geometry as parts, each its style and points (lat, lon). Areas keep their outer ring only.
fn geometry(g: &Value) -> Vec<(Style, Vec<(f64, f64)>)> {
    let pt = |p: &Value| -> Option<(f64, f64)> {
        let (lon, lat) = (p.get(0)?.as_f64()?, p.get(1)?.as_f64()?);
        valid(lat, lon).then_some((lat, lon))
    };
    let line = |l: &Value| -> Option<Vec<(f64, f64)>> {
        let pts: Vec<_> = l.as_array()?.iter().filter_map(pt).collect();
        (pts.len() >= 2).then_some(pts)
    };
    let ring = |r: &Value| line(r.get(0)?).filter(|p| p.len() >= 4);
    let c = &g["coordinates"];
    let each = |f: &dyn Fn(&Value) -> Option<Vec<(f64, f64)>>,
                style: Style|
     -> Vec<(Style, Vec<(f64, f64)>)> {
        c.as_array()
            .into_iter()
            .flatten()
            .filter_map(f)
            .map(|p| (style, p))
            .collect()
    };
    match g["type"].as_str() {
        Some("Point") => pt(c)
            .map(|p| vec![(Style::Point, vec![p])])
            .unwrap_or_default(),
        Some("MultiPoint") => each(&|p| pt(p).map(|p| vec![p]), Style::Point),
        Some("LineString") => line(c).map(|l| vec![(Style::Line, l)]).unwrap_or_default(),
        Some("MultiLineString") => each(&line, Style::Line),
        Some("Polygon") => ring(c).map(|r| vec![(Style::Area, r)]).unwrap_or_default(),
        Some("MultiPolygon") => each(&ring, Style::Area),
        _ => Vec::new(),
    }
}

// --- CSV --------------------------------------------------------------------------------------

fn csv(body: &[u8], fields: &Fields) -> Result<Vec<Record>, String> {
    let (lat, lon) = match (&fields.lat, &fields.lon) {
        (Some(a), Some(b)) => (a.as_str(), b.as_str()),
        _ => return Err("a csv source needs fields.lat and fields.lon".into()),
    };
    let mut reader = ::csv::ReaderBuilder::new().flexible(true).from_reader(body);
    // A name used twice keeps both: the second is `name.2`, and so on (the METARs' four `sky_cover` columns).
    let mut seen = std::collections::HashMap::<String, usize>::new();
    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| format!("not CSV: {e}"))?
        .iter()
        .map(|h| {
            let n = seen.entry(h.to_string()).or_insert(0);
            *n += 1;
            if *n == 1 {
                h.to_string()
            } else {
                format!("{h}.{n}")
            }
        })
        .collect();
    let (Some(lat_i), Some(lon_i)) = (
        headers.iter().position(|h| h == lat),
        headers.iter().position(|h| h == lon),
    ) else {
        return Err(format!("no {lat} and {lon} columns"));
    };
    let mut out = Vec::new();
    for row in reader.records() {
        let Ok(row) = row else { continue };
        let num = |i: usize| row.get(i).and_then(|s| s.trim().parse::<f64>().ok());
        let (Some(la), Some(lo)) = (num(lat_i), num(lon_i)) else {
            continue;
        };
        if !valid(la, lo) {
            continue;
        }
        let value = Value::Object(
            headers
                .iter()
                .zip(row.iter())
                .map(|(h, v)| (h.clone(), Value::String(v.to_string())))
                .collect(),
        );
        out.push(Record {
            value,
            style: Style::Point,
            coords: vec![(la, lo)],
            part: None,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> SourceFile {
        SourceFile::parse(text).unwrap()
    }

    const QUAKES: &str = r#"
id = "usgs-quakes"
name = "Earthquakes"
group = "Hazards"
shape = "live"
tier = "perishable"
format = "geojson"
url = "https://example.org/q.geojson"
licence = "Public domain"
attribution = "USGS"
[fields]
id = "id"
name = "properties.place"
kind = "properties.type"
time = "properties.time"
magnitude = "properties.mag"
[[layers]]
id = "quakes"
name = "Earthquakes"
style = "point"
min = { "properties.mag" = 2.5 }
tags = [["Magnitude", "properties.mag"], ["Depth km", "geometry.coordinates.2"], ["Alert", "properties.alert"]]
"#;

    #[test]
    fn geojson_points_become_items_with_their_fields() {
        let body = br#"{"type":"FeatureCollection","features":[
          {"type":"Feature","id":"us7000abcd","properties":{"mag":4.1,"place":"20 km SW of Imlil, Morocco","time":1793750000123,"type":"earthquake","alert":null},
           "geometry":{"type":"Point","coordinates":[-7.95,31.1,10.5]}},
          {"type":"Feature","id":"small","properties":{"mag":1.2,"place":"x","time":1793750000000},"geometry":{"type":"Point","coordinates":[1,2,3]}},
          {"type":"Feature","id":"nowhere","properties":{"mag":5},"geometry":null}
        ]}"#;
        let items = read(&file(QUAKES), body).unwrap();
        assert_eq!(
            items.len(),
            1,
            "the small one is under min, the last has no geometry"
        );
        let q = &items[0];
        assert_eq!(q.id, "us7000abcd");
        assert_eq!(q.name, "20 km SW of Imlil, Morocco");
        assert_eq!(q.kind, "earthquake");
        assert_eq!(q.coords, vec![(31.1, -7.95)]);
        assert_eq!(q.time_ms, Some(1_793_750_000_123));
        assert_eq!(q.magnitude, 4.1);
        assert_eq!(
            q.tags,
            vec![
                ("Magnitude".into(), "4.1".into()),
                ("Depth km".into(), "10.5".into())
            ],
            "a null tag is left out"
        );
    }

    #[test]
    fn multi_part_geometries_are_an_item_each_and_areas_keep_their_outer_ring() {
        let f = file(&QUAKES.replace(
            "style = \"point\"\nmin = { \"properties.mag\" = 2.5 }",
            "style = \"line\"",
        ));
        let body = br#"{"type":"Feature","id":"a b","properties":{},"geometry":{"type":"MultiLineString","coordinates":[[[0,0],[1,1]],[[2,2],[3,3]],[[9,9]]]}}"#;
        let items = read(&f, body).unwrap();
        assert_eq!(
            items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["a_b.0", "a_b.1"]
        );
        assert_eq!(items[1].coords, vec![(2.0, 2.0), (3.0, 3.0)]);
        let ring = geometry(
            &serde_json::json!({"type":"Polygon","coordinates":[[[0,0],[1,0],[1,1],[0,0]],[[0.2,0.2],[0.3,0.2],[0.3,0.3],[0.2,0.2]]]}),
        );
        assert_eq!(ring.len(), 1);
        assert_eq!(ring[0].1.len(), 4);
    }

    const AIRFIELDS: &str = r#"
id = "ourairports"
name = "Airfields"
group = "Air"
shape = "reference"
tier = "updated"
format = "csv"
url = "https://example.org/airports.csv"
licence = "Public domain"
attribution = "OurAirports"
[fields]
id = "ident"
name = "name"
kind = "type"
lat = "latitude_deg"
lon = "longitude_deg"
[[layers]]
id = "airports"
name = "Airports"
style = "point"
match = { type = ["large_airport", "medium_airport"] }
tags = [["ICAO", "gps_code"], ["IATA", "iata_code"]]
[[layers]]
id = "heliports"
name = "Heliports"
style = "point"
match = { type = ["heliport"] }
"#;

    #[test]
    fn csv_rows_fall_into_the_layer_they_match() {
        let body = "\"id\",\"ident\",\"type\",\"name\",\"latitude_deg\",\"longitude_deg\",\"gps_code\",\"iata_code\"\n\
            1,GMMX,large_airport,\"Marrakesh Menara Airport\",31.6069,-8.0363,GMMX,RAK\n\
            2,MA-0001,heliport,\"Hospital, Helipad\",31.63,-8.0,,\n\
            3,MA-0002,closed,Old strip,31.0,-8.0,,\n\
            4,BAD,large_airport,No position,,,X,\n";
        let items = read(&file(AIRFIELDS), body.as_bytes()).unwrap();
        assert_eq!(
            items.len(),
            2,
            "closed matches no layer; one has no position"
        );
        assert_eq!(items[0].layer, 0);
        assert_eq!(items[0].name, "Marrakesh Menara Airport");
        assert_eq!(
            items[0].tags,
            vec![
                ("ICAO".into(), "GMMX".into()),
                ("IATA".into(), "RAK".into())
            ]
        );
        assert_eq!(items[1].layer, 1);
        assert_eq!(items[1].name, "Hospital, Helipad");
        assert!(items[1].tags.is_empty(), "empty columns aren't tags");
    }

    #[test]
    fn a_column_named_twice_keeps_both() {
        let f = file(&AIRFIELDS.replace(
            "tags = [[\"ICAO\", \"gps_code\"], [\"IATA\", \"iata_code\"]]",
            "tags = [[\"Cover\", \"sky\"], [\"Then\", \"sky.2\"]]",
        ));
        let body = "ident,type,name,latitude_deg,longitude_deg,sky,sky
GMMX,large_airport,M,31.6,-8.0,SCT,BKN
";
        let items = read(&f, body.as_bytes()).unwrap();
        assert_eq!(
            items[0].tags,
            vec![
                ("Cover".into(), "SCT".into()),
                ("Then".into(), "BKN".into())
            ]
        );
    }

    #[test]
    fn a_wrong_answer_says_so() {
        assert!(
            read(&file(QUAKES), b"<html>busy</html>")
                .unwrap_err()
                .contains("not GeoJSON")
        );
        assert!(
            read(&file(AIRFIELDS), b"a,b\n1,2\n")
                .unwrap_err()
                .contains("no latitude_deg")
        );
    }

    #[test]
    fn times_read_as_milliseconds_seconds_or_rfc3339() {
        let v = serde_json::json!({"ms": 1793750000123_i64, "s": 1793750000, "iso": "2026-11-04T01:53:20Z"});
        assert_eq!(at(&v, "ms"), Some(1_793_750_000_123));
        assert_eq!(at(&v, "s"), Some(1_793_750_000_000));
        assert_eq!(at(&v, "iso"), Some(1_793_757_200_000));
    }
}
