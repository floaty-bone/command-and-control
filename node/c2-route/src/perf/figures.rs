//! A vehicle file's figures (`node/vehicles/<vehicle>.toml`), each with where it came from. A figure the file leaves
//! out falls back to the built-in placeholder and is listed as missing; a name the built-in file doesn't have is
//! listed as unknown, since a typo must not silently do nothing.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Placeholder,
    Manufacturer,
    Measured,
    Fitted,
}

impl Source {
    pub fn parse(s: &str) -> Option<Source> {
        Some(match s {
            "placeholder" => Source::Placeholder,
            "manufacturer" => Source::Manufacturer,
            "measured" => Source::Measured,
            "fitted" => Source::Fitted,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Source::Placeholder => "placeholder",
            Source::Manufacturer => "manufacturer",
            Source::Measured => "measured",
            Source::Fitted => "fitted",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Figure {
    Num(f64),
    List(Vec<f64>),
    Text(String),
}

#[derive(Debug, Clone, Default)]
pub struct Figures {
    pub vehicle: String,
    pub name: String,
    pub kind: String,
    pub flights: u32,
    /// Every figure by its dotted name ("mass.empty_kg"), with its source.
    pub all: BTreeMap<String, (Figure, Source)>,
    /// Left out of the file: the built-in placeholder stands in.
    pub missing: Vec<String>,
    /// In the file but not a figure the model has.
    pub unknown: Vec<String>,
}

const HEADER: [&str; 5] = ["vehicle", "name", "kind", "source", "flights"];

fn flatten(t: &toml::Table, prefix: &str, out: &mut BTreeMap<String, Figure>) -> Result<(), String> {
    for (k, v) in t {
        if prefix.is_empty() && (HEADER.contains(&k.as_str()) || k == "sources") {
            continue;
        }
        let key = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        let f = match v {
            toml::Value::Float(x) => Figure::Num(*x),
            toml::Value::Integer(x) => Figure::Num(*x as f64),
            toml::Value::String(s) => Figure::Text(s.clone()),
            toml::Value::Array(a) => Figure::List(
                a.iter()
                    .map(|x| match x {
                        toml::Value::Float(x) => Ok(*x),
                        toml::Value::Integer(x) => Ok(*x as f64),
                        _ => Err(format!("{key}: a list of numbers")),
                    })
                    .collect::<Result<_, _>>()?,
            ),
            toml::Value::Table(t) => {
                flatten(t, &key, out)?;
                continue;
            }
            _ => return Err(format!("{key}: a number, a list of numbers or text")),
        };
        out.insert(key, f);
    }
    Ok(())
}

fn text(t: &toml::Table, key: &str) -> String {
    t.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string()
}

/// A vehicle's figures from its file, over the built-in placeholder file for the same vehicle when there is one.
pub fn parse(file: &str, builtin: Option<&str>) -> Result<Figures, String> {
    let t: toml::Table = file.parse().map_err(|e: toml::de::Error| e.message().to_string())?;
    let mut own = BTreeMap::new();
    flatten(&t, "", &mut own)?;
    let default = match t.get("source") {
        Some(toml::Value::String(s)) => {
            Source::parse(s).ok_or_else(|| format!("source: '{s}' is not placeholder, manufacturer, measured or fitted"))?
        }
        _ => Source::Placeholder,
    };
    let named: BTreeMap<String, Source> = match t.get("sources") {
        Some(toml::Value::Table(s)) => s
            .iter()
            .map(|(k, v)| {
                let s = v.as_str().and_then(Source::parse).ok_or_else(|| format!("sources.{k}: not a source"))?;
                Ok((k.clone(), s))
            })
            .collect::<Result<_, String>>()?,
        _ => BTreeMap::new(),
    };
    let mut f = Figures {
        vehicle: text(&t, "vehicle"),
        name: text(&t, "name"),
        kind: text(&t, "kind"),
        flights: t.get("flights").and_then(|v| v.as_integer()).unwrap_or(0).max(0) as u32,
        ..Default::default()
    };
    let base = match builtin {
        Some(b) => {
            let bt: toml::Table = b.parse().map_err(|e: toml::de::Error| format!("built-in: {}", e.message()))?;
            if f.vehicle.is_empty() {
                f.vehicle = text(&bt, "vehicle");
            }
            if f.name.is_empty() {
                f.name = text(&bt, "name");
            }
            if f.kind.is_empty() {
                f.kind = text(&bt, "kind");
            }
            let mut m = BTreeMap::new();
            flatten(&bt, "", &mut m)?;
            Some(m)
        }
        None => None,
    };
    for (k, v) in &own {
        if base.as_ref().is_some_and(|b| !b.contains_key(k)) {
            f.unknown.push(k.clone());
            continue;
        }
        let source = named.get(k).copied().unwrap_or(default);
        f.all.insert(k.clone(), (v.clone(), source));
    }
    for (k, v) in base.iter().flatten() {
        if !f.all.contains_key(k) {
            f.missing.push(k.clone());
            f.all.insert(k.clone(), (v.clone(), Source::Placeholder));
        }
    }
    for k in named.keys() {
        if !f.all.contains_key(k) {
            f.unknown.push(format!("sources.{k}"));
        }
    }
    Ok(f)
}

impl Figures {
    pub fn num(&self, key: &str) -> Result<f64, String> {
        match self.all.get(key) {
            Some((Figure::Num(x), _)) if x.is_finite() => Ok(*x),
            Some(_) => Err(format!("{}: {key} is not a number", self.vehicle)),
            None => Err(format!("{}: {key} is missing", self.vehicle)),
        }
    }

    pub fn list(&self, key: &str) -> Result<Vec<f64>, String> {
        match self.all.get(key) {
            Some((Figure::List(x), _)) if !x.is_empty() => Ok(x.clone()),
            Some(_) => Err(format!("{}: {key} is not a list of numbers", self.vehicle)),
            None => Err(format!("{}: {key} is missing", self.vehicle)),
        }
    }

    pub fn text(&self, key: &str) -> Result<String, String> {
        match self.all.get(key) {
            Some((Figure::Text(x), _)) => Ok(x.clone()),
            Some(_) => Err(format!("{}: {key} is not text", self.vehicle)),
            None => Err(format!("{}: {key} is missing", self.vehicle)),
        }
    }

    /// How many figures come from each source.
    pub fn counts(&self) -> BTreeMap<Source, usize> {
        let mut out = BTreeMap::new();
        for (_, s) in self.all.values() {
            *out.entry(*s).or_default() += 1;
        }
        out
    }

    /// The model's source as the inspector says it: `Placeholder`, `Manufacturer`, `Measured` or
    /// `Fitted · 14 flights`, by the best source any of its figures has.
    pub fn source_line(&self) -> String {
        let best = self.counts().keys().next_back().copied().unwrap_or(Source::Placeholder);
        match best {
            Source::Placeholder => "Placeholder".into(),
            Source::Manufacturer => "Manufacturer".into(),
            Source::Measured => "Measured".into(),
            Source::Fitted => format!(
                "Fitted · {} flight{}",
                self.flights,
                if self.flights == 1 { "" } else { "s" }
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILTIN: &str = "vehicle = \"x\"\nname = \"X\"\nkind = \"jet\"\n[mass]\nempty_kg = 45.0\nfuel_kg = 40\n[engine]\nmap = [0.1, 1.0]\n";

    #[test]
    fn a_missing_figure_falls_back_and_says_so() {
        let f = parse("[mass]\nempty_kg = 50.0\n[sources]\n\"mass.empty_kg\" = \"measured\"\n", Some(BUILTIN)).unwrap();
        assert_eq!(f.num("mass.empty_kg").unwrap(), 50.0);
        assert_eq!(f.all["mass.empty_kg"].1, Source::Measured);
        assert_eq!(f.num("mass.fuel_kg").unwrap(), 40.0);
        assert_eq!(f.missing, vec!["engine.map".to_string(), "mass.fuel_kg".to_string()]);
        assert_eq!(f.vehicle, "x");
        assert_eq!(f.source_line(), "Measured");
    }

    #[test]
    fn a_typo_is_named() {
        let f = parse("[mass]\nempty_kgg = 50.0\n", Some(BUILTIN)).unwrap();
        assert_eq!(f.unknown, vec!["mass.empty_kgg".to_string()]);
        assert_eq!(f.num("mass.empty_kg").unwrap(), 45.0);
        assert!(parse("source = \"guess\"\n", Some(BUILTIN)).is_err());
    }

    #[test]
    fn fitted_counts_its_flights() {
        let f = parse("source = \"fitted\"\nflights = 14\n", Some(BUILTIN)).unwrap();
        // Only the figures the file gives are fitted; the rest are placeholders it left out.
        assert_eq!(f.source_line(), "Placeholder");
        let f = parse("source = \"fitted\"\nflights = 14\n[mass]\nempty_kg = 44.0\n", Some(BUILTIN)).unwrap();
        assert_eq!(f.source_line(), "Fitted · 14 flights");
    }
}
