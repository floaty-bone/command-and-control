//! Zones as a collaborative record (ARCHITECTURE.md §4.2): any operator may edit any zone, and
//! two copies merge field by field, newest stamp winning.
//!
//! Plain data like `store.rs`. Clients still see each zone as a `TEMPLATE_GEO` entity, which
//! `entity` derives from the doc, so the browser and the simulator don't know zones changed.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::hlc;
use crate::pb::{
    AltRef, Aliases, Entity, GeoDetails, Hlc, Ontology, Provenance, Template, TimeWindow,
    ZoneActiveField, ZoneDoc, ZoneHostileField, ZoneKindField, ZoneName, ZoneShape, ZoneVertical,
    ZoneVerticalField,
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
        d.vertical.as_ref().and_then(|f| f.stamp.as_ref()),
        d.active.as_ref().and_then(|f| f.stamp.as_ref()),
        d.hostile.as_ref().and_then(|f| f.stamp.as_ref()),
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
    if newer(
        other.vertical.as_ref().and_then(|f| f.stamp.as_ref()),
        into.vertical.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.vertical = other.vertical.clone();
    }
    if newer(
        other.active.as_ref().and_then(|f| f.stamp.as_ref()),
        into.active.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.active = other.active.clone();
    }
    if newer(
        other.hostile.as_ref().and_then(|f| f.stamp.as_ref()),
        into.hostile.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.hostile = other.hostile.clone();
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
            vertical: d.vertical.as_ref().and_then(|f| f.value.clone()),
            active: d
                .active
                .as_ref()
                .map(|f| f.windows.clone())
                .unwrap_or_default(),
            hostile: d.hostile.as_ref().is_some_and(|f| f.value),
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
    let geo = e.geo_details.clone().unwrap_or_default();
    // An empty vertical is the same as none: from the ground, unlimited.
    let vertical = geo.vertical.filter(|v| *v != ZoneVertical::default());
    let windows = merge_windows(geo.active);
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
            stamp: Some(now.clone()),
        });
    }
    // These are stamped only once set, so a zone drawn without them reads as it did before them.
    let held_vertical = d.vertical.as_ref().and_then(|f| f.value.clone());
    if held_vertical != vertical {
        d.vertical = Some(ZoneVerticalField {
            value: vertical,
            stamp: Some(now.clone()),
        });
    }
    let held_windows = d
        .active
        .as_ref()
        .map(|f| f.windows.clone())
        .unwrap_or_default();
    if held_windows != windows {
        d.active = Some(ZoneActiveField {
            windows,
            stamp: Some(now.clone()),
        });
    }
    if d.hostile.as_ref().is_some_and(|f| f.value) != geo.hostile {
        d.hostile = Some(ZoneHostileField {
            value: geo.hostile,
            stamp: Some(now),
        });
    }
    d
}

fn ms(t: &Option<prost_types::Timestamp>) -> i64 {
    t.as_ref()
        .map_or(0, |t| t.seconds * 1000 + i64::from(t.nanos) / 1_000_000)
}

/// Windows in order, overlapping or touching ones joined, empty ones dropped.
pub fn merge_windows(mut w: Vec<TimeWindow>) -> Vec<TimeWindow> {
    w.retain(|x| ms(&x.end) > ms(&x.start));
    w.sort_by_key(|x| ms(&x.start));
    let mut out: Vec<TimeWindow> = Vec::with_capacity(w.len());
    for x in w {
        match out.last_mut() {
            Some(last) if ms(&x.start) <= ms(&last.end) => {
                if ms(&x.end) > ms(&last.end) {
                    last.end = x.end;
                }
            }
            _ => out.push(x),
        }
    }
    out
}

/// Why a zone as published can't stand, or `None`: a floor not below its ceiling on the same reference, or a
/// window that ends before it starts. A floor above ground and a ceiling above sea level can only be compared
/// over known ground, so they pass here.
pub fn invalid(e: &Entity) -> Option<String> {
    let geo = e.geo_details.as_ref()?;
    if let Some(v) = &geo.vertical {
        let (f, c) = (v.floor_ref(), v.ceiling_ref());
        if f != AltRef::Unspecified && f == c && v.floor_m >= v.ceiling_m {
            return Some(format!(
                "Floor {:.0} m is not below the ceiling {:.0} m",
                v.floor_m, v.ceiling_m
            ));
        }
    }
    if geo.active.iter().any(|w| ms(&w.end) <= ms(&w.start)) {
        return Some("A window ends before it starts".into());
    }
    None
}

/// Whether a zone is in force at `at_ms`: always when it lists no windows.
pub fn active_at(geo: &GeoDetails, at_ms: i64) -> bool {
    geo.active.is_empty()
        || geo
            .active
            .iter()
            .any(|w| ms(&w.start) <= at_ms && at_ms < ms(&w.end))
}

/// Whether every window has passed: such a zone stays drawn, dim, and binds nothing again.
pub fn expired(geo: &GeoDetails, at_ms: i64) -> bool {
    !geo.active.is_empty() && geo.active.iter().all(|w| ms(&w.end) <= at_ms)
}

/// Whether a zone binds something at `alt_msl` metres above sea level, over ground at `ground_msl` (if known),
/// at `at_ms`: not outside its windows, below its floor or above its ceiling. A limit above ground over ground
/// that isn't known binds, the safe side.
pub fn applies(geo: &GeoDetails, alt_msl: f64, ground_msl: Option<f64>, at_ms: i64) -> bool {
    if !active_at(geo, at_ms) {
        return false;
    }
    let Some(v) = &geo.vertical else {
        return true;
    };
    let level = |m: f64, r: AltRef| match r {
        AltRef::Unspecified => None,
        AltRef::Msl => Some(m),
        AltRef::Agl => ground_msl.map(|g| g + m),
    };
    if let Some(floor) = level(v.floor_m, v.floor_ref())
        && alt_msl < floor
    {
        return false;
    }
    if let Some(ceiling) = level(v.ceiling_m, v.ceiling_ref())
        && alt_msl > ceiling
    {
        return false;
    }
    true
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
                ..Default::default()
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

    fn t(ms: i64) -> Option<prost_types::Timestamp> {
        Some(prost_types::Timestamp {
            seconds: ms / 1000,
            nanos: 0,
        })
    }

    fn window(a: i64, b: i64) -> TimeWindow {
        TimeWindow {
            start: t(a),
            end: t(b),
        }
    }

    fn limits(z: &mut Entity, floor: (f64, AltRef), ceiling: (f64, AltRef)) {
        z.geo_details.as_mut().unwrap().vertical = Some(ZoneVertical {
            floor_m: floor.0,
            floor_ref: floor.1 as i32,
            ceiling_m: ceiling.0,
            ceiling_ref: ceiling.1 as i32,
        });
    }

    #[test]
    fn levels_times_and_hostile_merge_like_the_other_fields() {
        let base = edit(None, &zone("R-12", ZoneKind::KeepOut), "a/b", at(1, "a"));
        // A zone drawn without them stamps none of them.
        assert!(base.vertical.is_none() && base.active.is_none() && base.hostile.is_none());

        let mut levels = zone("R-12", ZoneKind::KeepOut);
        limits(&mut levels, (0.0, AltRef::Agl), (3000.0, AltRef::Msl));
        let levelled = edit(Some(&base), &levels, "a/b", at(5, "a"));
        let mut times = zone("R-12", ZoneKind::KeepOut);
        times.geo_details.as_mut().unwrap().active = vec![window(14_000, 16_000)];
        times.geo_details.as_mut().unwrap().hostile = true;
        let timed = edit(Some(&base), &times, "c/b", at(6, "c"));
        assert!(timed.vertical.is_none(), "only the changed fields are stamped");

        let mut ab = levelled.clone();
        merge(&mut ab, &timed);
        let mut ba = timed.clone();
        merge(&mut ba, &levelled);
        assert_eq!(ab, ba);
        let geo = entity(&ab).geo_details.unwrap();
        assert_eq!(geo.vertical.unwrap().ceiling_m, 3000.0);
        assert_eq!(geo.active.len(), 1);
        assert!(geo.hostile);
        assert!(!merge(&mut ab, &timed));

        // Clearing them is an edit too, and wins by its stamp.
        let cleared = edit(Some(&ab), &zone("R-12", ZoneKind::KeepOut), "a/b", at(9, "a"));
        let mut d = ab.clone();
        merge(&mut d, &cleared);
        let geo = entity(&d).geo_details.unwrap();
        assert!(geo.vertical.is_none() && geo.active.is_empty() && !geo.hostile);
    }

    #[test]
    fn overlapping_windows_merge() {
        let w = merge_windows(vec![
            window(50_000, 60_000),
            window(10_000, 20_000),
            window(15_000, 30_000),
            window(30_000, 40_000),
            window(70_000, 70_000),
        ]);
        assert_eq!(w, vec![window(10_000, 40_000), window(50_000, 60_000)]);
    }

    #[test]
    fn a_zone_binds_only_inside_its_window_and_levels() {
        let mut z = zone("R-12", ZoneKind::KeepOut);
        z.geo_details.as_mut().unwrap().active = vec![window(14_000_000, 16_000_000)];
        limits(&mut z, (100.0, AltRef::Agl), (3000.0, AltRef::Msl));
        let geo = z.geo_details.clone().unwrap();
        let ground = Some(500.0);
        // Inside the window, between its levels.
        assert!(applies(&geo, 1000.0, ground, 15_000_000));
        // Before and after it.
        assert!(!applies(&geo, 1000.0, ground, 13_999_000));
        assert!(!applies(&geo, 1000.0, ground, 16_000_000));
        // Above the ceiling, and below the floor over this ground.
        assert!(!applies(&geo, 3100.0, ground, 15_000_000));
        assert!(!applies(&geo, 550.0, ground, 15_000_000));
        // Ground unknown: a floor above it can't be judged, so it binds.
        assert!(applies(&geo, 550.0, None, 15_000_000));
        // No windows is always; all passed is expired.
        assert!(!expired(&geo, 15_000_000));
        assert!(expired(&geo, 16_000_000));
        let always = zone("NO-GO", ZoneKind::KeepOut).geo_details.unwrap();
        assert!(applies(&always, 0.0, None, 0) && !expired(&always, 0));
    }

    #[test]
    fn inverted_limits_and_backward_windows_are_refused() {
        let mut z = zone("R-12", ZoneKind::KeepOut);
        limits(&mut z, (3000.0, AltRef::Msl), (1000.0, AltRef::Msl));
        assert!(invalid(&z).unwrap().starts_with("Floor 3000 m"));
        // Different references can't be compared without the ground.
        limits(&mut z, (3000.0, AltRef::Agl), (1000.0, AltRef::Msl));
        assert_eq!(invalid(&z), None);
        z.geo_details.as_mut().unwrap().active = vec![window(20_000, 10_000)];
        assert!(invalid(&z).is_some());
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
