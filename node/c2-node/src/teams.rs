//! Teams as a collaborative record, like zones (`zones.rs`): any operator may rename a team or
//! change who is in it, and two copies merge to the same team in any order. The name keeps its
//! newest value; each member is in or out by its own newest stamp, so two operators adding
//! different assets at once both keep theirs.
//!
//! Clients see each team as a `TEMPLATE_TEAM` entity, which `entity` derives from the doc.

use crate::pb::{
    Aliases, Entity, Hlc, Ontology, Provenance, Team, TeamDoc, TeamMember, TeamName, Template,
};
use crate::zones::{latest, newer};

/// The newest edit to the name or any member.
pub fn last_edit(d: &TeamDoc) -> Option<&Hlc> {
    latest(
        std::iter::once(d.name.as_ref().and_then(|f| f.stamp.as_ref()))
            .chain(d.members.iter().map(|m| m.stamp.as_ref())),
    )
}

/// A doc's digest stamp, as `zones::stamp`: its newest edit or delete, with a hash of the whole
/// doc as the logical part, so any difference between two copies shows.
pub fn stamp(d: &TeamDoc) -> Hlc {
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

/// Whether the team stands: never disbanded, or edited since.
pub fn is_live(d: &TeamDoc) -> bool {
    d.deleted.is_none() || newer(last_edit(d), d.deleted.as_ref())
}

/// Who is in it, in the order they joined the doc.
pub fn members(d: &TeamDoc) -> Vec<String> {
    d.members
        .iter()
        .filter(|m| m.member)
        .map(|m| m.asset_id.clone())
        .collect()
}

/// Merges `other` into `into`: the name and each member by newest stamp. Commutative,
/// associative and idempotent. Returns whether `into` changed.
pub fn merge(into: &mut TeamDoc, other: &TeamDoc) -> bool {
    let before = into.clone();
    if newer(
        other.name.as_ref().and_then(|f| f.stamp.as_ref()),
        into.name.as_ref().and_then(|f| f.stamp.as_ref()),
    ) {
        into.name = other.name.clone();
    }
    for theirs in &other.members {
        match into
            .members
            .iter_mut()
            .find(|m| m.asset_id == theirs.asset_id)
        {
            Some(ours) if newer(theirs.stamp.as_ref(), ours.stamp.as_ref()) => {
                *ours = theirs.clone()
            }
            Some(_) => {}
            None => into.members.push(theirs.clone()),
        }
    }
    // One order for the members whatever order the copies met in.
    into.members.sort_by(|a, b| a.asset_id.cmp(&b.asset_id));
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

/// The team as clients see it.
pub fn entity(d: &TeamDoc) -> Entity {
    let edit = last_edit(d).cloned();
    Entity {
        entity_id: d.id.clone(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology {
            template: Template::Team as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: d.name.as_ref().map(|f| f.value.clone()).unwrap_or_default(),
            ..Default::default()
        }),
        team: Some(Team {
            member_ids: members(d),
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

/// An operator's publish of a team entity, as an edit: the name if it changed, and each asset
/// that joined or left, each stamped `now`. Members nobody touched keep their stamps.
pub fn edit(held: Option<&TeamDoc>, e: &Entity, by: &str, now: Hlc) -> TeamDoc {
    let name = e
        .aliases
        .as_ref()
        .map(|a| a.name.clone())
        .unwrap_or_default();
    let wanted: Vec<String> = e
        .team
        .as_ref()
        .map(|t| t.member_ids.clone())
        .unwrap_or_default();
    let mut d = held.cloned().unwrap_or_else(|| TeamDoc {
        id: e.entity_id.clone(),
        created_by: by.to_string(),
        ..Default::default()
    });
    // Making a team over a disbanded one's id brings it back with everything stamped.
    let fresh = held.is_none_or(|h| !is_live(h));
    if fresh || d.name.as_ref().map(|f| &f.value) != Some(&name) {
        d.name = Some(TeamName {
            value: name,
            stamp: Some(now.clone()),
        });
    }
    for m in d.members.iter_mut() {
        let member = wanted.contains(&m.asset_id);
        if fresh || m.member != member {
            m.member = member;
            m.stamp = Some(now.clone());
        }
    }
    for id in wanted {
        if !d.members.iter().any(|m| m.asset_id == id) {
            d.members.push(TeamMember {
                asset_id: id,
                member: true,
                stamp: Some(now.clone()),
            });
        }
    }
    d.members.sort_by(|a, b| a.asset_id.cmp(&b.asset_id));
    d
}

/// Every team this node holds, disbanded ones included (their delete stamp must travel too).
#[derive(Default)]
pub struct Teams {
    by_id: std::collections::HashMap<String, TeamDoc>,
}

impl Teams {
    pub fn restore(docs: Vec<TeamDoc>) -> Teams {
        Teams {
            by_id: docs.into_iter().map(|d| (d.id.clone(), d)).collect(),
        }
    }

    pub fn get(&self, id: &str) -> Option<&TeamDoc> {
        self.by_id.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &TeamDoc> {
        self.by_id.values()
    }

    /// Merges a doc in. Returns the merged doc if anything changed.
    pub fn merge(&mut self, doc: TeamDoc) -> Option<TeamDoc> {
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

    fn team(name: &str, members: &[&str]) -> Entity {
        Entity {
            entity_id: "t-1".into(),
            aliases: Some(Aliases {
                name: name.into(),
                ..Default::default()
            }),
            team: Some(Team {
                member_ids: members.iter().map(|m| m.to_string()).collect(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn two_operators_adding_different_members_both_keep_theirs() {
        let base = edit(
            None,
            &team("HAWK", &["a2", "a7"]),
            "ops-1/b",
            at(1, "ops-1"),
        );
        let one = edit(
            Some(&base),
            &team("HAWK", &["a2", "a7", "a3"]),
            "ops-1/b",
            at(5, "ops-1"),
        );
        let two = edit(
            Some(&base),
            &team("HAWK", &["a2", "a7", "a4"]),
            "ops-2/b",
            at(6, "ops-2"),
        );
        let mut ab = one.clone();
        merge(&mut ab, &two);
        let mut ba = two.clone();
        merge(&mut ba, &one);
        assert_eq!(ab, ba);
        assert_eq!(members(&ab), ["a2", "a3", "a4", "a7"]);
        assert!(!merge(&mut ab, &two));
    }

    #[test]
    fn a_later_removal_wins_over_an_earlier_add() {
        let base = edit(
            None,
            &team("HAWK", &["a2", "a7"]),
            "ops-1/b",
            at(1, "ops-1"),
        );
        let out = edit(
            Some(&base),
            &team("HAWK", &["a2"]),
            "ops-2/b",
            at(6, "ops-2"),
        );
        let renamed = edit(
            Some(&base),
            &team("FALCON", &["a2", "a7"]),
            "ops-1/b",
            at(5, "ops-1"),
        );
        let mut d = renamed.clone();
        merge(&mut d, &out);
        assert_eq!(members(&d), ["a2"]);
        assert_eq!(d.name.as_ref().unwrap().value, "FALCON");
        assert_eq!(entity(&d).team.unwrap().member_ids, ["a2"]);
    }

    #[test]
    fn disbanding_holds_until_a_later_edit() {
        let base = edit(None, &team("HAWK", &["a2"]), "ops-1/b", at(1, "ops-1"));
        let mut gone = base.clone();
        gone.deleted = Some(at(5, "ops-1"));
        let mut d = base.clone();
        merge(&mut d, &gone);
        assert!(!is_live(&d));
        let late = edit(
            Some(&base),
            &team("HAWK 2", &["a2"]),
            "ops-2/b",
            at(3, "ops-2"),
        );
        merge(&mut d, &late);
        assert!(!is_live(&d));
        let revived = edit(Some(&d), &team("HAWK", &["a2"]), "ops-2/b", at(9, "ops-2"));
        merge(&mut d, &revived);
        assert!(is_live(&d));
    }
}
