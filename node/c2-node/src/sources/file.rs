//! A source file (`node/sources/<id>.toml`, DATA_SOURCES_PLAN.md): what to fetch, how often, in which format, under
//! which licence, and how its items fall into layers. Read once when the gateway starts; a file that is wrong is
//! refused with the reason, and the others start.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;

/// The formats an adapter reads.
pub const FORMATS: &[&str] = &["geojson", "csv", "glm", "li-afa", "awc-isigmet", "awc-airsigmet", "awc-gairmet", "awc-aircraftreports", "awc-taf", "rdt"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Live,
    Reference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Coverage {
    /// Small enough to hold whole: fetched whole.
    #[default]
    World,
    /// Fetched by 1° cell (step 2).
    Cells,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Point,
    Line,
    Area,
}

/// Where in an item each of its parts is: a dotted path into a GeoJSON feature, or a CSV column.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fields {
    pub id: Option<String>,
    pub name: Option<String>,
    pub kind: Option<String>,
    /// When the source saw it: milliseconds or seconds since 1970, or an RFC 3339 time.
    pub time: Option<String>,
    pub magnitude: Option<String>,
    /// CSV only: the columns holding its position.
    pub lat: Option<String>,
    pub lon: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerFile {
    pub id: String,
    pub name: String,
    pub style: Style,
    /// Only items whose field is one of these values. Items matching no layer are dropped.
    #[serde(default, rename = "match")]
    pub matches: BTreeMap<String, Vec<String>>,
    /// Only items whose field is at least this.
    #[serde(default)]
    pub min: BTreeMap<String, f64>,
    /// What the inspector shows, as `[label, field]`: nothing else of an item crosses the mesh.
    #[serde(default)]
    pub tags: Vec<(String, String)>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceFile {
    pub id: String,
    pub name: String,
    pub group: String,
    pub shape: Shape,
    pub format: String,
    /// `{key}` is replaced by the key, which is never published or logged.
    pub url: String,
    #[serde(default)]
    pub mirrors: Vec<String>,
    #[serde(default = "default_every")]
    pub every: String,
    pub licence: String,
    pub attribution: String,
    #[serde(default)]
    pub key_env: String,
    #[serde(default)]
    pub coverage: Coverage,
    /// The largest answer taken, in MB.
    #[serde(default = "default_max_mb")]
    pub max_mb: u32,
    #[serde(default)]
    pub fields: Fields,
    pub layers: Vec<LayerFile>,
    /// Where a regional source is fetched, degrees: south, west, north, east. Lightning only (it sees half the
    /// globe; we keep our regions).
    #[serde(default)]
    pub bounds: Option<[f64; 4]>,
    /// Who holds it on board (WEATHER_PLAN.md step 3): "asset", "operator". Empty: operators, as they look.
    /// Its tier and the tier's limit (CRITICAL_DATA_PLAN.md step 1): `tier` is required.
    #[serde(default)]
    pub tier: Option<crate::sources::tier::Tier>,
    #[serde(default)]
    pub stale_after: Option<String>,
    #[serde(default)]
    pub max_age: Option<String>,
    #[serde(default)]
    pub onboard: Vec<String>,
    /// A wrong value could put a drone into the ground (DATA_STRATEGY.md section 2): an order whose asset doesn't
    /// hold it along its route asks the operator to confirm (MESH_DATA_PLAN.md step 1).
    #[serde(default)]
    pub critical: bool,
}

fn default_every() -> String {
    "1h".into()
}

fn default_max_mb() -> u32 {
    32
}

impl SourceFile {
    /// Its tier's rules (CRITICAL_DATA_PLAN.md step 1), or why the file is refused.
    pub fn rules(&self) -> Result<crate::sources::tier::Rules, String> {
        let keys = crate::sources::tier::TierKeys { tier: self.tier, stale_after: self.stale_after.clone(), max_age: self.max_age.clone() };
        keys.rules(crate::sources::tier::Defaults { every: self.every().ok(), run: None })
    }

    /// Reads and checks a source file.
    pub fn parse(text: &str) -> Result<SourceFile, String> {
        let f: SourceFile = toml::from_str(text).map_err(|e| e.to_string().trim().to_string())?;
        f.check()?;
        Ok(f)
    }

    fn check(&self) -> Result<(), String> {
        let good_id = |s: &str| {
            !s.is_empty()
                && s.len() <= 40
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        crate::sources::check_onboard(&self.onboard)?;
        self.rules()?;
        if !good_id(&self.id) {
            return Err(format!(
                "id {:?}: lowercase letters, digits and dashes, at most 40",
                self.id
            ));
        }
        if !FORMATS.contains(&self.format.as_str()) {
            return Err(format!(
                "format {:?} isn't one we read ({})",
                self.format,
                FORMATS.join(", ")
            ));
        }
        for url in std::iter::once(&self.url).chain(&self.mirrors) {
            if !url.starts_with("https://") && !url.starts_with("http://") {
                return Err(format!("url {url:?} must start with https:// or http://"));
            }
        }
        if self.url.contains("{key}") != !self.key_env.is_empty() {
            return Err(
                "a url with {key} needs key_env, and key_env needs {key} in the url".into(),
            );
        }
        let every = self.every()?;
        if every < Duration::from_secs(30) {
            return Err("every: at least 30s".into());
        }
        if self.coverage == Coverage::Cells {
            return Err("coverage = \"cells\" isn't read yet".into());
        }
        if self.format == "csv" && (self.fields.lat.is_none() || self.fields.lon.is_none()) {
            return Err("a csv source needs fields.lat and fields.lon".into());
        }
        if self.layers.is_empty() {
            return Err("no [[layers]]".into());
        }
        if matches!(self.format.as_str(), "glm" | "li-afa") {
            if self.shape != Shape::Live || self.layers.len() != 1 {
                return Err("a lightning source is shape = \"live\" with one layer".into());
            }
            match self.bounds {
                Some([s, w, n, e]) if s < n && w < e && (-90.0..=90.0).contains(&s) && (-90.0..=90.0).contains(&n) => {}
                _ => return Err("a lightning source needs bounds = [south, west, north, east]".into()),
            }
        }
        let mut seen = std::collections::HashSet::new();
        for l in &self.layers {
            if !good_id(&l.id) {
                return Err(format!(
                    "layer id {:?}: lowercase letters, digits and dashes",
                    l.id
                ));
            }
            if !seen.insert(&l.id) {
                return Err(format!("layer {:?} twice", l.id));
            }
        }
        Ok(())
    }

    pub fn every(&self) -> Result<Duration, String> {
        parse_every(&self.every)
            .ok_or_else(|| format!("every {:?}: a number then s, m, h or d", self.every))
    }
}

/// "30s", "5m", "1h", "7d".
pub fn parse_every(s: &str) -> Option<Duration> {
    let s = s.trim();
    let (n, unit) = s.split_at(s.len().checked_sub(1)?);
    let n: u64 = n.parse().ok()?;
    let secs = match unit {
        "s" => n,
        "m" => n * 60,
        "h" => n * 3600,
        "d" => n * 86_400,
        _ => return None,
    };
    Some(Duration::from_secs(secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
id = "usgs-quakes"
name = "Earthquakes"
group = "Hazards"
shape = "live"
tier = "perishable"
format = "geojson"
url = "https://example.org/q.geojson"
every = "5m"
licence = "Public domain"
attribution = "USGS"

[fields]
id = "id"
name = "properties.place"

[[layers]]
id = "quakes"
name = "Earthquakes"
style = "point"
min = { "properties.mag" = 2.5 }
tags = [["Magnitude", "properties.mag"]]
"#;

    #[test]
    fn a_good_file_is_read() {
        let f = SourceFile::parse(GOOD).unwrap();
        assert_eq!(f.id, "usgs-quakes");
        assert_eq!(f.every().unwrap(), Duration::from_secs(300));
        assert_eq!(
            f.layers[0].tags[0],
            ("Magnitude".into(), "properties.mag".into())
        );
        assert_eq!(f.layers[0].min["properties.mag"], 2.5);
    }

    #[test]
    fn a_wrong_file_says_why() {
        let bad = |from: &str, to: &str| SourceFile::parse(&GOOD.replace(from, to)).unwrap_err();
        assert!(bad("id = \"usgs-quakes\"", "id = \"USGS quakes\"").contains("lowercase"));
        assert!(
            bad("format = \"geojson\"", "format = \"shapefile\"").contains("isn't one we read")
        );
        assert!(bad("every = \"5m\"", "every = \"5 minutes\"").contains("every"));
        assert!(bad("every = \"5m\"", "every = \"10s\"").contains("at least 30s"));
        assert!(bad("q.geojson", "q.geojson?k={key}").contains("key_env"));
        assert!(bad("style = \"point\"", "style = \"blob\"").contains("unknown variant"));
        assert!(bad("licence = ", "licens = ").contains("unknown field"));
        assert!(bad("tier = \"perishable\"
", "").contains("tier: required"));
        assert!(bad("tier = \"perishable\"", "tier = \"fresh\"").contains("unknown variant"));
        assert!(bad("tier = \"perishable\"", "tier = \"static\"
max_age = \"1h\"").contains("max_age"));
        assert!(
            bad("[[layers]]\nid = \"quakes\"", "[[layers]]\nid = \"Quakes\"").contains("layer id")
        );
    }
}
