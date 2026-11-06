//! Saved route presets (ROUTE_PLANNING_PLAN step 1.2, choice 8): an operator saves an order's settings under a name,
//! and every node sees it and any order may use it. Collaborative like a zone (`zones.rs`): its name and what it sets
//! are two fields, each keeping its newest edit, so a rename never loses an edit to the settings.

use std::collections::HashMap;

use crate::pb::{
    Aliases, Entity, Hlc, Ontology, PresetDoc, PresetNameField, PresetSpecField, Provenance,
    RoutePreset, Template,
};
use crate::zones::{latest, newer};

/// The newest edit to either field.
pub fn last_edit(d: &PresetDoc) -> Option<&Hlc> {
    latest([
        d.name.as_ref().and_then(|f| f.stamp.as_ref()),
        d.spec.as_ref().and_then(|f| f.stamp.as_ref()),
    ])
}

/// A doc's digest stamp, as `zones::stamp`.
pub fn stamp(d: &PresetDoc) -> Hlc {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    prost::Message::encode_to_vec(d).hash(&mut hasher);
    let newest = latest([last_edit(d), d.deleted.as_ref()])
        .cloned()
        .unwrap_or_default();
    Hlc {
        logical: hasher.finish() as u32,
        ..newest
    }
}

/// Whether the preset stands: never deleted, or edited since.
pub fn is_live(d: &PresetDoc) -> bool {
    d.deleted.is_none() || newer(last_edit(d), d.deleted.as_ref())
}

/// Merges `other` into `into`, field by field, newest stamp winning. Returns whether it changed.
pub fn merge(into: &mut PresetDoc, other: &PresetDoc) -> bool {
    let before = into.clone();
    if newer(
        other.name.as_ref().and_then(|f| f.stamp.as_ref()),
        into.name.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.name = other.name.clone();
    }
    if newer(
        other.spec.as_ref().and_then(|f| f.stamp.as_ref()),
        into.spec.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.spec = other.spec.clone();
    }
    if newer(other.deleted.as_ref(), into.deleted.as_ref()) {
        into.deleted = other.deleted.clone();
    }
    if into.created_by.is_empty()
        || (!other.created_by.is_empty() && other.created_by < into.created_by)
    {
        into.created_by = other.created_by.clone();
    }
    *into != before
}

/// What the preset is, with its name.
pub fn preset(d: &PresetDoc) -> RoutePreset {
    RoutePreset {
        name: d.name.as_ref().map(|f| f.value.clone()).unwrap_or_default(),
        ..d.spec
            .as_ref()
            .and_then(|f| f.value.clone())
            .unwrap_or_default()
    }
}

/// The preset as clients see it.
pub fn entity(d: &PresetDoc) -> Entity {
    let edit = last_edit(d).cloned();
    let p = preset(d);
    Entity {
        entity_id: d.id.clone(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology {
            template: Template::Preset as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: p.name.clone(),
            ..Default::default()
        }),
        route_preset: Some(p),
        provenance: Some(Provenance {
            source_node_id: edit.as_ref().map(|t| t.node_id.clone()).unwrap_or_default(),
            integration_name: d.created_by.clone(),
            source_update_time: edit,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Why an operator's publish of a preset can't stand, if it can't: it needs a name, a built-in base and settings the
/// table has, each within its bounds.
pub fn invalid(e: &Entity) -> Option<String> {
    let Some(p) = e.route_preset.as_ref() else {
        return Some("No preset".into());
    };
    if p.name.trim().is_empty() {
        return Some("A preset needs a name".into());
    }
    if c2_route::settings::preset_index(&p.base).is_none() {
        return Some(format!("Unknown base preset: {}", p.base));
    }
    crate::route::check_changes(&p.settings, &p.choices).err()
}

/// An operator's publish of a preset entity, as an edit: only the fields that changed get `now`.
pub fn edit(held: Option<&PresetDoc>, e: &Entity, by: &str, now: Hlc) -> PresetDoc {
    let given = e.route_preset.clone().unwrap_or_default();
    let name = given.name.trim().to_string();
    let spec = RoutePreset {
        name: String::new(),
        ..given
    };
    let mut d = held.cloned().unwrap_or_else(|| PresetDoc {
        id: e.entity_id.clone(),
        created_by: by.to_string(),
        ..Default::default()
    });
    let fresh = held.is_none_or(|h| !is_live(h));
    if fresh || d.name.as_ref().map(|f| f.value.as_str()) != Some(name.as_str()) {
        d.name = Some(PresetNameField {
            value: name,
            stamp: Some(now.clone()),
        });
    }
    if fresh || d.spec.as_ref().and_then(|f| f.value.as_ref()) != Some(&spec) {
        d.spec = Some(PresetSpecField {
            value: Some(spec),
            stamp: Some(now),
        });
    }
    d
}

/// Every preset this node holds, deleted ones included.
#[derive(Default)]
pub struct Presets {
    by_id: HashMap<String, PresetDoc>,
}

impl Presets {
    pub fn restore(docs: Vec<PresetDoc>) -> Presets {
        Presets {
            by_id: docs.into_iter().map(|d| (d.id.clone(), d)).collect(),
        }
    }

    pub fn get(&self, id: &str) -> Option<&PresetDoc> {
        self.by_id.get(id)
    }

    /// A standing preset's settings, for an order that names it.
    pub fn live(&self, id: &str) -> Option<RoutePreset> {
        self.get(id).filter(|d| is_live(d)).map(preset)
    }

    pub fn all(&self) -> impl Iterator<Item = &PresetDoc> {
        self.by_id.values()
    }

    /// Merges a doc in. Returns the merged doc if anything changed.
    pub fn merge(&mut self, doc: PresetDoc) -> Option<PresetDoc> {
        match self.by_id.get_mut(&doc.id) {
            Some(held) => merge(held, &doc).then(|| held.clone()),
            None => {
                self.by_id.insert(doc.id.clone(), doc.clone());
                Some(doc)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64, node: &str) -> Hlc {
        Hlc {
            physical_ms: ms,
            logical: 0,
            node_id: node.into(),
        }
    }

    fn saved(name: &str, floor: f64) -> Entity {
        Entity {
            entity_id: "preset-1".into(),
            route_preset: Some(RoutePreset {
                name: name.into(),
                base: "contested".into(),
                settings: [("floor".to_string(), floor)].into(),
                choices: Default::default(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_rename_and_a_settings_edit_at_once_both_stand() {
        let first = edit(None, &saved("Night low", 60.0), "ops-1/a", at(1, "ops-1"));
        let mut one = first.clone();
        let mut two = first.clone();
        let renamed = edit(Some(&first), &saved("Coastal transit", 60.0), "ops-1/a", at(5, "ops-1"));
        let lowered = edit(Some(&first), &saved("Night low", 45.0), "ops-2/b", at(6, "ops-2"));
        assert!(merge(&mut one, &renamed));
        assert!(merge(&mut one, &lowered));
        assert!(merge(&mut two, &lowered));
        assert!(merge(&mut two, &renamed));
        assert_eq!(one, two);
        let p = preset(&one);
        assert_eq!(p.name, "Coastal transit");
        assert_eq!(p.settings["floor"], 45.0);
        // A delete stands until an edit after it.
        let mut gone = one.clone();
        gone.deleted = Some(at(7, "ops-1"));
        assert!(!is_live(&gone));
        let back = edit(Some(&gone), &saved("Coastal transit", 50.0), "ops-2/b", at(8, "ops-2"));
        assert!(is_live(&back));
    }

    #[test]
    fn a_preset_must_name_itself_and_its_settings() {
        assert_eq!(invalid(&saved(" ", 60.0)), Some("A preset needs a name".into()));
        assert!(invalid(&saved("Low", 60.0)).is_none());
        let mut typo = saved("Low", 60.0);
        typo.route_preset.as_mut().unwrap().settings = [("flor".to_string(), 60.0)].into();
        assert_eq!(invalid(&typo), Some("Unknown setting: flor".into()));
        let mut base = saved("Low", 60.0);
        base.route_preset.as_mut().unwrap().base = "auto".into();
        assert!(invalid(&base).is_some());
    }
}
