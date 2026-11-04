//! Rules: standing orders an operator sets once (MISSIONS_PLAN step 6). A rule watches a zone and,
//! when a track enters it, sends an asset to investigate it: the one it names (or its team's nearest
//! free member), else the nearest that can go. It fires once per track until the track has left the
//! zone again, and remembers which across a restart.
//!
//! A rule is a collaborative record like a zone (`zones.rs`): what it does and whether it is on are
//! two fields, each keeping its newest edit. It is evaluated only by the node that owns the track,
//! so a track entering a zone sends one asset, not one per operator.

use std::collections::{HashMap, HashSet};

use crate::pb::{
    Aliases, Entity, GeoShape, Hlc, Ontology, PlatformType, Provenance, Rule, RuleDoc,
    RuleEnabledField, RuleSpecField, TaskType, Template, geo_shape,
};
use crate::zones::{latest, newer};

/// The newest edit to either field.
pub fn last_edit(d: &RuleDoc) -> Option<&Hlc> {
    latest([
        d.spec.as_ref().and_then(|f| f.stamp.as_ref()),
        d.enabled.as_ref().and_then(|f| f.stamp.as_ref()),
    ])
}

/// A doc's digest stamp, as `zones::stamp`.
pub fn stamp(d: &RuleDoc) -> Hlc {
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

/// Whether the rule stands: never deleted, or edited since.
pub fn is_live(d: &RuleDoc) -> bool {
    d.deleted.is_none() || newer(last_edit(d), d.deleted.as_ref())
}

/// Merges `other` into `into`, field by field, newest stamp winning. Returns whether it changed.
pub fn merge(into: &mut RuleDoc, other: &RuleDoc) -> bool {
    let before = into.clone();
    if newer(
        other.spec.as_ref().and_then(|f| f.stamp.as_ref()),
        into.spec.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.spec = other.spec.clone();
    }
    if newer(
        other.enabled.as_ref().and_then(|f| f.stamp.as_ref()),
        into.enabled.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.enabled = other.enabled.clone();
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

/// What the rule says, with whether it is on.
pub fn rule(d: &RuleDoc) -> Rule {
    Rule {
        enabled: d.enabled.as_ref().is_some_and(|f| f.value),
        ..d.spec
            .as_ref()
            .and_then(|f| f.value.clone())
            .unwrap_or_default()
    }
}

/// The rule as clients see it.
pub fn entity(d: &RuleDoc) -> Entity {
    let edit = last_edit(d).cloned();
    Entity {
        entity_id: d.id.clone(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology {
            template: Template::Rule as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases::default()),
        rule: Some(rule(d)),
        provenance: Some(Provenance {
            source_node_id: edit.as_ref().map(|t| t.node_id.clone()).unwrap_or_default(),
            integration_name: d.created_by.clone(),
            source_update_time: edit,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// An operator's publish of a rule entity, as an edit: only the fields that changed get `now`.
/// Only Investigate is a rule's to give; anything else is taken as Investigate.
pub fn edit(held: Option<&RuleDoc>, e: &Entity, by: &str, now: Hlc) -> RuleDoc {
    let given = e.rule.clone().unwrap_or_default();
    let spec = Rule {
        enabled: false,
        response: TaskType::Investigate as i32,
        ..given.clone()
    };
    let mut d = held.cloned().unwrap_or_else(|| RuleDoc {
        id: e.entity_id.clone(),
        created_by: by.to_string(),
        ..Default::default()
    });
    let fresh = held.is_none_or(|h| !is_live(h));
    if fresh || d.spec.as_ref().and_then(|f| f.value.as_ref()) != Some(&spec) {
        d.spec = Some(RuleSpecField {
            value: Some(spec),
            stamp: Some(now.clone()),
        });
    }
    if fresh || d.enabled.as_ref().map(|f| f.value) != Some(given.enabled) {
        d.enabled = Some(RuleEnabledField {
            value: given.enabled,
            stamp: Some(now),
        });
    }
    d
}

/// Every rule this node holds, deleted ones included, and which tracks each has fired for and
/// that are still inside its zone.
#[derive(Default)]
pub struct Rules {
    by_id: HashMap<String, RuleDoc>,
    /// (rule, track) pairs fired for, until the track leaves the zone.
    inside: HashSet<(String, String)>,
    /// `inside` changed since it was last kept.
    dirty: bool,
}

impl Rules {
    /// The rules as kept, and what they had fired for (`encode_fired`), so a restart doesn't send an
    /// asset again for a track already inside.
    pub fn restore(docs: Vec<RuleDoc>, fired: &[u8]) -> Rules {
        let inside = String::from_utf8_lossy(fired)
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(r, t)| (r.to_string(), t.to_string()))
            .collect();
        Rules {
            by_id: docs.into_iter().map(|d| (d.id.clone(), d)).collect(),
            inside,
            dirty: false,
        }
    }

    /// What they have fired for, to keep; `None` if nothing changed since the last time.
    pub fn take_fired(&mut self) -> Option<Vec<u8>> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let mut pairs: Vec<_> = self.inside.iter().collect();
        pairs.sort();
        Some(
            pairs
                .into_iter()
                .map(|(r, t)| format!("{r}\t{t}\n"))
                .collect::<String>()
                .into_bytes(),
        )
    }

    pub fn get(&self, id: &str) -> Option<&RuleDoc> {
        self.by_id.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &RuleDoc> {
        self.by_id.values()
    }

    /// Merges a doc in. Returns the merged doc if anything changed.
    pub fn merge(&mut self, doc: RuleDoc) -> Option<RuleDoc> {
        match self.by_id.get_mut(&doc.id) {
            Some(held) => merge(held, &doc).then(|| held.clone()),
            None => {
                self.by_id.insert(doc.id.clone(), doc.clone());
                Some(doc)
            }
        }
    }

    /// The rules `track` sets off now: standing, switched on, its zone holding it, its filters
    /// passed, and not already fired for this track since it entered; and the rules whose zones it
    /// has left since they fired, which leaving re-arms. `zone` finds a zone's shape by id.
    pub fn triggered<'a>(
        &mut self,
        track: &Entity,
        zone: impl Fn(&str) -> Option<&'a GeoShape>,
    ) -> (Vec<RuleDoc>, Vec<String>) {
        let Some(p) = track.location.as_ref().and_then(|l| l.position.as_ref()) else {
            return (Vec::new(), Vec::new());
        };
        let mut fired = Vec::new();
        let mut left = Vec::new();
        for d in self.by_id.values().filter(|d| is_live(d)) {
            let r = rule(d);
            let key = (d.id.clone(), track.entity_id.clone());
            let inside = zone(&r.zone_id).is_some_and(|z| contains(z, p.lat_deg, p.lon_deg));
            if !inside {
                if self.inside.remove(&key) {
                    self.dirty = true;
                    left.push(d.id.clone());
                }
                continue;
            }
            let hostile = track.mil_view.as_ref().map(|m| m.disposition)
                == Some(crate::pb::Disposition::Hostile as i32);
            if !r.enabled
                || (r.hostile_only && !hostile)
                || (r.air_only && !airborne(track))
                || self.inside.contains(&key)
            {
                continue;
            }
            self.inside.insert(key);
            self.dirty = true;
            fired.push(d.clone());
        }
        (fired, left)
    }

    /// Arms a rule just made or switched on: the tracks already inside its zone count as fired
    /// for, so it sends someone for what comes in from now on, not for everything already there.
    pub fn arm<'a>(&mut self, rule_id: &str, inside: impl IntoIterator<Item = &'a str>) {
        self.inside.retain(|(r, _)| r != rule_id);
        for t in inside {
            self.inside.insert((rule_id.to_string(), t.to_string()));
        }
        self.dirty = true;
    }

    /// A track gone from the picture leaves every zone: the rules it was inside, by id.
    pub fn forget(&mut self, track_id: &str) -> Vec<String> {
        let was: Vec<String> = self
            .inside
            .iter()
            .filter(|(_, t)| t == track_id)
            .map(|(r, _)| r.clone())
            .collect();
        if !was.is_empty() {
            self.inside.retain(|(_, t)| t != track_id);
            self.dirty = true;
        }
        was
    }
}

/// Whether a track flies: only something in the air can be reached by aircraft alone.
pub fn airborne(track: &Entity) -> bool {
    matches!(
        track.ontology.as_ref().map(|o| o.platform_type()),
        Some(PlatformType::Uav | PlatformType::Aircraft)
    )
}

/// Whether a point is inside a zone's shape, on the flat-earth approximation the map uses.
pub fn contains(shape: &GeoShape, lat: f64, lon: f64) -> bool {
    match &shape.shape {
        Some(geo_shape::Shape::Circle(c)) => c.center.as_ref().is_some_and(|o| {
            let north = (lat - o.lat_deg) * 111_320.0;
            let east = (lon - o.lon_deg) * 111_320.0 * o.lat_deg.to_radians().cos();
            north.hypot(east) <= c.radius_m
        }),
        Some(geo_shape::Shape::Polygon(poly)) => {
            let pts = &poly.points;
            let mut inside = false;
            let mut j = pts.len().wrapping_sub(1);
            for i in 0..pts.len() {
                let (a, b) = (&pts[i], &pts[j]);
                if (a.lat_deg > lat) != (b.lat_deg > lat)
                    && lon
                        < (b.lon_deg - a.lon_deg) * (lat - a.lat_deg) / (b.lat_deg - a.lat_deg)
                            + a.lon_deg
                {
                    inside = !inside;
                }
                j = i;
            }
            inside
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Circle, LatLon, Location, Position};

    fn at(ms: u64, node: &str) -> Hlc {
        Hlc {
            physical_ms: ms,
            logical: 0,
            node_id: node.into(),
        }
    }

    fn rule_entity(zone: &str, enabled: bool, hostile_only: bool) -> Entity {
        Entity {
            entity_id: "r-1".into(),
            rule: Some(Rule {
                zone_id: zone.into(),
                hostile_only,
                enabled,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn track_at(lat: f64) -> Entity {
        Entity {
            entity_id: "trk-1".into(),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: lat,
                    lon_deg: 0.0,
                    alt_hae_m: 0.0,
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn switching_off_and_editing_on_two_nodes_keep_both() {
        let base = edit(
            None,
            &rule_entity("z-1", true, false),
            "ops-1/b",
            at(1, "ops-1"),
        );
        let off = edit(
            Some(&base),
            &rule_entity("z-1", false, false),
            "ops-1/b",
            at(5, "ops-1"),
        );
        let hostile = edit(
            Some(&base),
            &rule_entity("z-1", true, true),
            "ops-2/b",
            at(6, "ops-2"),
        );
        let mut a = off.clone();
        merge(&mut a, &hostile);
        let mut b = hostile.clone();
        merge(&mut b, &off);
        assert_eq!(a, b);
        assert!(!rule(&a).enabled);
        assert!(rule(&a).hostile_only);
        assert_eq!(rule(&a).response, TaskType::Investigate as i32);
    }

    #[test]
    fn fires_once_a_visit_and_again_after_leaving() {
        let zone = GeoShape {
            shape: Some(geo_shape::Shape::Circle(Circle {
                center: Some(LatLon {
                    lat_deg: 0.0,
                    lon_deg: 0.0,
                }),
                radius_m: 1_000.0,
            })),
        };
        let mut rules = Rules::default();
        rules.merge(edit(
            None,
            &rule_entity("z-1", true, false),
            "ops-1/b",
            at(1, "ops-1"),
        ));
        let shape = |id: &str| (id == "z-1").then_some(&zone);
        assert!(
            rules.triggered(&track_at(0.1), shape).0.is_empty(),
            "outside"
        );
        assert_eq!(rules.triggered(&track_at(0.0), shape).0.len(), 1, "enters");
        assert!(
            rules.triggered(&track_at(0.001), shape).0.is_empty(),
            "still inside"
        );
        assert!(
            rules.triggered(&track_at(0.1), shape).0.is_empty(),
            "leaves"
        );
        assert_eq!(
            rules.triggered(&track_at(0.0), shape).0.len(),
            1,
            "enters again"
        );
    }

    #[test]
    fn a_polygon_holds_what_is_inside_it() {
        let pt = |lat, lon| LatLon {
            lat_deg: lat,
            lon_deg: lon,
        };
        let square = GeoShape {
            shape: Some(geo_shape::Shape::Polygon(crate::pb::Polygon {
                points: vec![pt(0.0, 0.0), pt(0.0, 1.0), pt(1.0, 1.0), pt(1.0, 0.0)],
            })),
        };
        assert!(contains(&square, 0.5, 0.5));
        assert!(!contains(&square, 1.5, 0.5));
        assert!(!contains(&square, 0.5, -0.1));
    }
}
