//! NATO symbols (IDENTITY_PLAN step 5): the MIL-STD-2525C symbol id of an entity, worked out from its identity,
//! domain and platform when its publisher gives none, and a CoT type's. The browser's `data/symbology.ts` keeps the
//! same table; `proto/testdata/sidc.json` holds both to it.

use crate::pb::{Disposition, Entity, Environment, PlatformType, Template};

fn affiliation(d: Disposition) -> char {
    match d {
        Disposition::Friendly => 'F',
        Disposition::AssumedFriendly => 'A',
        Disposition::Hostile => 'H',
        Disposition::Suspicious => 'S',
        Disposition::Neutral => 'N',
        Disposition::Pending => 'P',
        Disposition::Unknown | Disposition::Unspecified => 'U',
    }
}

fn sidc(affiliation: char, dimension: char, function: &str) -> String {
    format!("S{affiliation}{dimension}P{function:-<6}-----")
}

/// Its symbol id: the publisher's if it gave one, else derived.
pub fn of(e: &Entity) -> String {
    if let Some(s) = e.symbology.as_ref().filter(|s| s.mil_std_2525c.len() == 15) {
        return s.mil_std_2525c.clone();
    }
    let disposition = e
        .mil_view
        .as_ref()
        .map_or(Disposition::Unknown, |m| m.disposition());
    let platform = e
        .ontology
        .as_ref()
        .map_or(PlatformType::Unspecified, |o| o.platform_type());
    let asset = e.ontology.as_ref().map(|o| o.template()) == Some(Template::Asset);
    let (dimension, function) = if asset {
        match e.mil_view.as_ref().map(|m| m.environment()) {
            Some(Environment::Air) => ('A', "MFQ"),
            Some(Environment::Surface) => ('S', ""),
            _ => ('G', "EV"),
        }
    } else {
        match platform {
            PlatformType::Uav => ('A', "MFQ"),
            PlatformType::Aircraft => ('A', "CF"),
            PlatformType::Car | PlatformType::Vehicle => ('G', "EV"),
            PlatformType::Person => ('G', "UCI"),
            PlatformType::SurfaceVessel => ('S', ""),
            _ => ('G', ""),
        }
    };
    sidc(affiliation(disposition), dimension, function)
}

/// A CoT atom type as its symbol id: `a-h-A-M-F-Q` is `SHAPMFQ--------`, CoT being 2525 underneath. Empty for
/// anything that isn't an atom (a spot-map marker, a route).
pub fn from_cot(cot: &str) -> String {
    let mut parts = cot.split('-');
    if parts.next() != Some("a") {
        return String::new();
    }
    let (Some(aff), Some(dim)) = (parts.next(), parts.next()) else {
        return String::new();
    };
    let aff = match aff {
        "f" => 'F',
        "a" => 'A',
        "h" | "j" | "k" => 'H',
        "s" => 'S',
        "n" => 'N',
        "p" => 'P',
        _ => 'U',
    };
    let dim = match dim {
        "A" => 'A',
        "S" => 'S',
        "U" => 'U',
        "P" => 'P',
        _ => 'G',
    };
    let function: String = parts.filter_map(|p| p.chars().next()).take(6).collect();
    sidc(aff, dim, &function)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{MilView, Ontology};

    /// The table the browser checks too (`proto/testdata/sidc.json`), so both sides draw alike.
    #[test]
    fn symbol_ids_follow_the_shared_table() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../proto/testdata/sidc.json")).unwrap();
        for row in table["rows"].as_array().unwrap() {
            let s = |k: &str| row[k].as_str().unwrap();
            let disposition = match s("disposition") {
                "friendly" => Disposition::Friendly,
                "assumedFriendly" => Disposition::AssumedFriendly,
                "hostile" => Disposition::Hostile,
                "suspicious" => Disposition::Suspicious,
                "neutral" => Disposition::Neutral,
                "pending" => Disposition::Pending,
                _ => Disposition::Unknown,
            };
            let environment = match s("domain") {
                "air" => Environment::Air,
                "sea" => Environment::Surface,
                _ => Environment::Land,
            };
            let platform = match s("platform") {
                "uav" => PlatformType::Uav,
                "aircraft" => PlatformType::Aircraft,
                "car" => PlatformType::Car,
                "vehicle" => PlatformType::Vehicle,
                "person" => PlatformType::Person,
                "animal" => PlatformType::Animal,
                _ => PlatformType::Unspecified,
            };
            let template = if s("template") == "asset" {
                Template::Asset
            } else {
                Template::Track
            };
            let e = Entity {
                ontology: Some(Ontology {
                    template: template as i32,
                    platform_type: platform as i32,
                    ..Default::default()
                }),
                mil_view: Some(MilView {
                    disposition: disposition as i32,
                    environment: environment as i32,
                }),
                ..Default::default()
            };
            assert_eq!(of(&e), s("sidc"), "{row}");
        }
        for row in table["cot"].as_array().unwrap() {
            assert_eq!(
                from_cot(row["type"].as_str().unwrap()),
                row["sidc"].as_str().unwrap(),
                "{row}"
            );
        }
    }

    #[test]
    fn a_publishers_symbol_wins() {
        let e = Entity {
            symbology: Some(crate::pb::Symbology {
                mil_std_2525c: "SFGPUCI--------".into(),
            }),
            ..Default::default()
        };
        assert_eq!(of(&e), "SFGPUCI--------");
    }
}
