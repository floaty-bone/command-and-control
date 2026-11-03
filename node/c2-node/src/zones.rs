//! Zones as a collaborative record (ARCHITECTURE.md §4.2): any operator may edit any zone, and
//! two copies merge field by field, newest stamp winning.
//!
//! Plain data like `store.rs`. Clients still see each zone as a `TEMPLATE_GEO` entity, which
//! `entity` derives from the doc, so the browser and the simulator don't know zones changed.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::hlc;
use crate::pb::{
    Aliases, Entity, GeoDetails, Hlc, Ontology, Provenance, Template, ZoneDoc, ZoneKindField,
    ZoneName, ZoneShape,
};

pub(crate) fn newer(a: Option<&Hlc>, b: Option<&Hlc>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => hlc::compare(a, b) == Ordering::Greater,
        (Some(_), None) => true,
        _ => false,
    }
}

pub(crate) fn latest<'a>(stamps: impl IntoIterator<Item = Option<&'a Hlc>>) -> Option<&'a Hlc> {
    stamps
        .into_iter()
        .flatten()
        .max_by(|a, b| hlc::compare(a, b))
}

/// The newest edit to any field.
pub fn last_edit(d: &ZoneDoc) -> Option<&Hlc> {
    latest([
        d.name.as_ref().and_then(|f| f.stamp.as_ref()),
        d.kind.as_ref().and_then(|f| f.stamp.as_ref()),
        d.shape.as_ref().and_then(|f| f.stamp.as_ref()),
    ])
}

/// A doc's digest stamp: its newest edit or delete, with a hash of the whole doc as the logical
/// part. Two copies can share the newest stamp yet hold different edits to other fields, so peers
/// compare zones on the whole stamp and merge on any difference.
pub fn stamp(d: &ZoneDoc) -> Hlc {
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

/// Whether the zone stands: never deleted, or edited since.
pub fn is_live(d: &ZoneDoc) -> bool {
    newer(last_edit(d), d.deleted.as_ref()) || d.deleted.is_none()
}

/// Merges `other` into `into`, field by field, newest stamp winning. Commutative, associative
/// and idempotent, so copies converge whatever order they meet in. Returns whether `into` changed.
pub fn merge(into: &mut ZoneDoc, other: &ZoneDoc) -> bool {
    let before = into.clone();
    if newer(
        other.name.as_ref().and_then(|f| f.stamp.as_ref()),
        into.name.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.name = other.name.clone();
    }
    if newer(
        other.kind.as_ref().and_then(|f| f.stamp.as_ref()),
        into.kind.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.kind = other.kind.clone();
    }
    if newer(
        other.shape.as_ref().and_then(|f| f.stamp.as_ref()),
        into.shape.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.shape = other.shape.clone();
    }
    if newer(other.deleted.as_ref(), into.deleted.as_ref()) {
        into.deleted = other.deleted.clone();
    }
    // The first author stands; ties broken by the smaller key so both sides agree.
    if into.created_by.is_empty()
        || (!other.created_by.is_empty() && other.created_by < into.created_by)
    {
        into.created_by = other.created_by.clone();
    }
    *into != before
}

/// The zone as clients see it.
pub fn entity(d: &ZoneDoc) -> Entity {
    let edit = last_edit(d).cloned();
    Entity {
        entity_id: d.id.clone(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology {
            template: Template::Geo as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: d.name.as_ref().map(|f| f.value.clone()).unwrap_or_default(),
            ..Default::default()
        }),
        geo_shape: d.shape.as_ref().and_then(|f| f.value.clone()),
        geo_details: Some(GeoDetails {
            zone_kind: d.kind.as_ref().map(|f| f.value).unwrap_or_default(),
        }),
        provenance: Some(Provenance {
            source_node_id: edit.as_ref().map(|t| t.node_id.clone()).unwrap_or_default(),
            integration_name: d.created_by.clone(),
            source_update_time: edit,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// An operator's publish of a zone entity, as an edit: only the fields that differ from `held`
/// get the new stamp, so an edit never overwrites what someone else changed in another field.
pub fn edit(held: Option<&ZoneDoc>, e: &Entity, by: &str, now: Hlc) -> ZoneDoc {
    let name = e
        .aliases
        .as_ref()
        .map(|a| a.name.clone())
        .unwrap_or_default();
    let kind = e
        .geo_details
        .as_ref()
        .map(|g| g.zone_kind)
        .unwrap_or_default();
    let shape = e.geo_shape.clone();
    let mut d = held.cloned().unwrap_or_else(|| ZoneDoc {
        id: e.entity_id.clone(),
        created_by: by.to_string(),
        ..Default::default()
    });
    // Drawing over a deleted zone's id, or editing it, brings it back with everything stamped.
    let fresh = held.is_none_or(|h| !is_live(h));
    if fresh || d.name.as_ref().map(|f| &f.value) != Some(&name) {
        d.name = Some(ZoneName {
            value: name,
            stamp: Some(now.clone()),
        });
    }
    if fresh || d.kind.as_ref().map(|f| f.value) != Some(kind) {
        d.kind = Some(ZoneKindField {
            value: kind,
            stamp: Some(now.clone()),
        });
    }
    if fresh || d.shape.as_ref().map(|f| &f.value) != Some(&shape) {
        d.shape = Some(ZoneShape {
            value: shape,
            stamp: Some(now),
        });
    }
    d
}

/// A zone stored before zones were collaborative: an entity, every field stamped with its
/// provenance stamp.
pub fn from_entity(e: &Entity, owner: &str) -> ZoneDoc {
    let stamp = e
        .provenance
        .as_ref()
        .and_then(|p| p.source_update_time.clone())
        .unwrap_or_default();
    let mut d = edit(None, e, owner, stamp);
    d.created_by = owner.to_string();
    d
}

/// Every zone this node holds, deleted ones included (their delete stamp must travel too).
#[derive(Default)]
pub struct Zones {
    by_id: HashMap<String, ZoneDoc>,
}

impl Zones {
    pub fn restore(docs: Vec<ZoneDoc>) -> Zones {
        Zones {
            by_id: docs.into_iter().map(|d| (d.id.clone(), d)).collect(),
        }
    }

    pub fn get(&self, id: &str) -> Option<&ZoneDoc> {
        self.by_id.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &ZoneDoc> {
        self.by_id.values()
    }

    /// Merges a doc in. Returns the merged doc if anything changed.
    pub fn merge(&mut self, doc: ZoneDoc) -> Option<ZoneDoc> {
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
    use crate::pb::ZoneKind;

    fn at(ms: u64, node: &str) -> Hlc {
        Hlc {
            physical_ms: ms,
            logical: 0,
            node_id: node.into(),
        }
    }

    fn zone(name: &str, kind: ZoneKind) -> Entity {
        Entity {
            entity_id: "z-1".into(),
            aliases: Some(Aliases {
                name: name.into(),
                ..Default::default()
            }),
            geo_details: Some(GeoDetails {
                zone_kind: kind as i32,
            }),
            ..Default::default()
        }
    }

    fn name(d: &ZoneDoc) -> &str {
        &d.name.as_ref().unwrap().value
    }

    fn kind(d: &ZoneDoc) -> i32 {
        d.kind.as_ref().unwrap().value
    }

    #[test]
    fn edits_to_different_fields_both_survive_in_any_order() {
        let base = edit(None, &zone("NO-GO", ZoneKind::KeepOut), "a/b", at(1, "a"));
        let renamed = edit(
            Some(&base),
            &zone("NO-GO 2", ZoneKind::KeepOut),
            "a/b",
            at(5, "a"),
        );
        let rekinded = edit(
            Some(&base),
            &zone("NO-GO", ZoneKind::Watch),
            "c/b",
            at(6, "c"),
        );
        // Only the changed field is stamped.
        assert_eq!(renamed.kind, base.kind);

        let mut ab = renamed.clone();
        merge(&mut ab, &rekinded);
        let mut ba = rekinded.clone();
        merge(&mut ba, &renamed);
        assert_eq!(ab, ba);
        assert_eq!(name(&ab), "NO-GO 2");
        assert_eq!(kind(&ab), ZoneKind::Watch as i32);

        // Idempotent.
        assert!(!merge(&mut ab, &rekinded));
    }

    #[test]
    fn the_same_field_keeps_the_newest() {
        let base = edit(None, &zone("A", ZoneKind::Watch), "a/b", at(1, "a"));
        let early = edit(
            Some(&base),
            &zone("EARLY", ZoneKind::Watch),
            "a/b",
            at(5, "a"),
        );
        let late = edit(
            Some(&base),
            &zone("LATE", ZoneKind::Watch),
            "c/b",
            at(6, "c"),
        );
        let mut d = late.clone();
        merge(&mut d, &early);
        assert_eq!(name(&d), "LATE");
    }

    #[test]
    fn a_later_delete_wins_and_a_later_edit_brings_it_back() {
        let base = edit(None, &zone("A", ZoneKind::Watch), "a/b", at(1, "a"));
        let mut gone = base.clone();
        gone.deleted = Some(at(5, "a"));
        let mut d = base.clone();
        merge(&mut d, &gone);
        assert!(!is_live(&d));
        assert!(entity(&base).is_live);

        // An edit made before the delete, arriving late, doesn't revive it.
        let stale = edit(Some(&base), &zone("B", ZoneKind::Watch), "c/b", at(3, "c"));
        merge(&mut d, &stale);
        assert!(!is_live(&d));

        // One made after does.
        let revived = edit(Some(&d), &zone("C", ZoneKind::Watch), "c/b", at(9, "c"));
        merge(&mut d, &revived);
        assert!(is_live(&d));
        assert_eq!(name(&d), "C");
    }
}
