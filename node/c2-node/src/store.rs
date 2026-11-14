//! The entity store: the picture on this node (ARCHITECTURE.md §4).
//!
//! Plain data with no I/O, so every rule is a unit test: one writer per entity, older updates
//! dropped, expiry, and operator overrides layered over what the owner publishes. Each change is
//! returned to the caller, which turns it into events for subscribers.

use std::cmp::Ordering;
use std::collections::HashMap;

use prost_types::Timestamp;

use crate::hlc;
use crate::pb::{
    ConnectionStatus, Entity, Health, HealthStatus, Hlc, Override, Overrides, Provenance,
    StreamStatus, Template,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Created,
    Updated,
    Deleted,
}

/// Something that changed in the picture, as subscribers should now see it.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub kind: ChangeKind,
    pub entity: Entity,
}

/// Why a write was refused. Sent back to the client that tried it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    NotOwner { owner: String },
    Stale,
    UnknownEntity,
    UnsupportedOverride(String),
    Invalid(&'static str),
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Rejection::NotOwner { owner } => write!(f, "owned by {owner}"),
            Rejection::Stale => write!(f, "older than what the node holds"),
            Rejection::UnknownEntity => write!(f, "no such entity"),
            Rejection::UnsupportedOverride(path) => write!(f, "{path} can't be overridden"),
            Rejection::Invalid(why) => write!(f, "{why}"),
        }
    }
}

/// One operator correction: the field it sets, the entity carrying the value, and who set it when.
#[derive(Debug, Clone, PartialEq)]
struct Correction {
    field_path: String,
    value: Entity,
    provenance: Provenance,
}

/// Whether `by` may write what `holder` published: itself, or any node's sources service for another's
/// (WEATHER_PLAN.md step 3: any node with internet fetches a source, one at a time by lease, and the next to take
/// it over writes the same entities).
fn same_owner(holder: &str, by: &str) -> bool {
    let sources = |o: &str| o == "sources" || o.ends_with("/sources");
    holder == by || (sources(holder) && sources(by))
}

/// Copies one field from an override's value onto the entity being viewed.
type CopyField = fn(&mut Entity, &Entity);

/// The fields an operator may override, and how each is copied from the override's value.
const OVERRIDABLE: &[(&str, CopyField)] = &[
    // A source switched off on board (WEATHER_PLAN.md step 3), for every node, by an operator.
    ("source.onboard_off", |to, from| {
        let off = from.source.as_ref().is_some_and(|s| s.onboard_off);
        to.source.get_or_insert_with(Default::default).onboard_off = off;
    }),
    // An asset's weather limits tightened for the day (WEATHER_PLAN.md step 6): each the lower of its own and the
    // override's, so an override never loosens them; one of zeros leaves its own.
    ("task_catalog.weather_limits", |to, from| {
        let set = from
            .task_catalog
            .as_ref()
            .and_then(|c| c.weather_limits)
            .unwrap_or_default();
        let own = to
            .task_catalog
            .get_or_insert_with(Default::default)
            .weather_limits
            .get_or_insert_with(Default::default);
        let tighter = |own: f64, set: f64| match (own > 0.0, set > 0.0) {
            (_, false) => own,
            (false, true) => set,
            (true, true) => own.min(set),
        };
        own.wind_mps = tighter(own.wind_mps, set.wind_mps);
        own.gust_mps = tighter(own.gust_mps, set.gust_mps);
    }),
    ("mil_view.disposition", |to, from| {
        let disposition = from
            .mil_view
            .as_ref()
            .map(|m| m.disposition)
            .unwrap_or_default();
        to.mil_view.get_or_insert_with(Default::default).disposition = disposition;
    }),
    ("aliases.name", |to, from| {
        let name = from
            .aliases
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default();
        to.aliases.get_or_insert_with(Default::default).name = name;
    }),
    ("target_priority.threat", |to, from| {
        let threat = from.target_priority.as_ref().is_some_and(|t| t.threat);
        to.target_priority
            .get_or_insert_with(Default::default)
            .threat = threat;
    }),
    ("target_priority.high_value_target", |to, from| {
        let hvt = from
            .target_priority
            .as_ref()
            .is_some_and(|t| t.high_value_target);
        to.target_priority
            .get_or_insert_with(Default::default)
            .high_value_target = hvt;
    }),
    ("target_priority.threat_range_m", |to, from| {
        let range = from
            .target_priority
            .as_ref()
            .map_or(0.0, |t| t.threat_range_m);
        to.target_priority
            .get_or_insert_with(Default::default)
            .threat_range_m = range;
    }),
    // The ceiling and what it is measured from go together.
    ("target_priority.threat_ceiling_m", |to, from| {
        let (ceiling, reference) = from
            .target_priority
            .as_ref()
            .map_or((0.0, 0), |t| (t.threat_ceiling_m, t.threat_ceiling_ref));
        let tp = to.target_priority.get_or_insert_with(Default::default);
        tp.threat_ceiling_m = ceiling;
        tp.threat_ceiling_ref = reference;
    }),
    ("target_priority.line_of_sight", |to, from| {
        let los = from.target_priority.as_ref().is_some_and(|t| t.line_of_sight);
        to.target_priority
            .get_or_insert_with(Default::default)
            .line_of_sight = los;
    }),
    ("target_priority.threat_antenna_m", |to, from| {
        let antenna = from.target_priority.as_ref().map_or(0.0, |t| t.threat_antenna_m);
        to.target_priority
            .get_or_insert_with(Default::default)
            .threat_antenna_m = antenna;
    }),
    // The track an operator made from a signal: the link only, the rest of the signal stays its publisher's.
    ("signal.track_id", |to, from| {
        let id = from
            .signal
            .as_ref()
            .map(|s| s.track_id.clone())
            .unwrap_or_default();
        to.signal.get_or_insert_with(Default::default).track_id = id;
    }),
    // A point dismissed, or taken back, and the track made from it: each its own override.
    ("point_of_interest.state", |to, from| {
        let state = from.point_of_interest.as_ref().map_or(0, |p| p.state);
        to.point_of_interest
            .get_or_insert_with(Default::default)
            .state = state;
    }),
    ("point_of_interest.track_id", |to, from| {
        let id = from
            .point_of_interest
            .as_ref()
            .map(|p| p.track_id.clone())
            .unwrap_or_default();
        to.point_of_interest
            .get_or_insert_with(Default::default)
            .track_id = id;
    }),
    // The flags an operator sets (IDENTITY_PLAN step 4): each its own override, the rest of `indicators` the
    // publisher's.
    (crate::identity::STARRED_PATH, |to, from| {
        let on = from.indicators.as_ref().is_some_and(|i| i.starred);
        to.indicators.get_or_insert_with(Default::default).starred = on;
    }),
    (crate::identity::EXERCISE_PATH, |to, from| {
        let on = from.indicators.as_ref().is_some_and(|i| i.exercise);
        to.indicators.get_or_insert_with(Default::default).exercise = on;
    }),
    (crate::identity::EMERGENCY_PATH, |to, from| {
        let on = from.indicators.as_ref().is_some_and(|i| i.emergency);
        to.indicators.get_or_insert_with(Default::default).emergency = on;
    }),
    // An operator's Accept or Keep on a fit waiting for one (ROUTE_PLANNING_PLAN step 2.3): the asset's node acts
    // on it; the rest of the fit stays that node's.
    ("performance_fit.decision", |to, from| {
        let d = from.performance_fit.as_ref().map(|f| f.decision.clone()).unwrap_or_default();
        to.performance_fit.get_or_insert_with(Default::default).decision = d;
    }),
    // Merge and split: the whole component, so a split's record of what it was split from goes with it.
    ("correlation", |to, from| {
        to.correlation = from.correlation.clone();
    }),
];

#[derive(Default)]
pub struct Store {
    /// What each owner last published, by entity id.
    published: HashMap<String, (String, Entity)>,
    /// Operator corrections by entity id. Kept apart from `published`, so they survive the owner's
    /// next publish and the entity expiring and coming back.
    corrections: HashMap<String, Vec<Correction>>,
    /// Assets whose job's agent says its model isn't answering (NODE_AGENT_PLAN step 5): a problem on each.
    thinking_down: std::collections::HashSet<String>,
}

fn source_time(e: &Entity) -> Option<&Hlc> {
    e.provenance
        .as_ref()
        .and_then(|p| p.source_update_time.as_ref())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn ms(t: &Timestamp) -> i64 {
    t.seconds * 1_000 + i64::from(t.nanos) / 1_000_000
}

impl Store {
    pub fn new() -> Self {
        Self::default()
    }

    /// A store holding what was read from storage, without the ownership and age checks.
    /// Entities come with their owner; a correction applies when its entity is published.
    pub fn restore(
        entities: Vec<(String, Entity)>,
        corrections: Vec<(String, String, Entity, Provenance)>,
    ) -> Store {
        let mut store = Store::new();
        for (owner, entity) in entities {
            store
                .published
                .insert(entity.entity_id.clone(), (owner, entity));
        }
        for (id, field_path, value, provenance) in corrections {
            let list = store.corrections.entry(id).or_default();
            list.retain(|c| c.field_path != field_path);
            list.push(Correction {
                field_path,
                value,
                provenance,
            });
        }
        store
    }

    /// The node's own write of an asset's link state, which skips the ownership check and
    /// leaves the provenance stamp alone: the owner's next publish isn't refused as stale and
    /// puts the asset back online itself. `None` if it isn't an asset or nothing changes.
    pub fn set_connection(&mut self, id: &str, status: ConnectionStatus) -> Option<Change> {
        let (_, held) = self.published.get_mut(id)?;
        if held.ontology.as_ref().map(|o| o.template()) != Some(Template::Asset) {
            return None;
        }
        let health = held.health.get_or_insert_with(Health::default);
        let offline = status == ConnectionStatus::Offline;
        if health.connection_status() == status
            && (!offline || health.status() == HealthStatus::Offline)
        {
            return None;
        }
        health.set_connection_status(status);
        if offline {
            health.set_status(HealthStatus::Offline);
            // Nothing from its cameras reaches us either: inactive until it reports again and says otherwise.
            let sensors = held.sensors.iter_mut().flat_map(|s| s.sensors.iter_mut());
            for video in sensors.filter_map(|s| s.video.as_mut()) {
                video.set_status(StreamStatus::Inactive);
            }
        }
        let held = held.clone();
        Some(Change {
            kind: ChangeKind::Updated,
            entity: self.view(&held),
        })
    }

    /// Whether an asset is online and its owner has published it since `cutoff_ms`.
    pub fn heard_since(&self, id: &str, cutoff_ms: i64) -> bool {
        self.published.get(id).is_some_and(|(_, e)| {
            e.health.as_ref().map(|h| h.connection_status()) != Some(ConnectionStatus::Offline)
                && source_time(e).is_some_and(|t| t.physical_ms as i64 >= cutoff_ms)
        })
    }

    /// Ids of assets whose last stamp is older than `cutoff_ms` and that aren't marked offline yet.
    pub fn silent_assets(&self, cutoff_ms: u64) -> Vec<String> {
        let mut ids: Vec<String> = self
            .published
            .iter()
            .filter(|(_, (_, e))| {
                e.ontology.as_ref().map(|o| o.template()) == Some(Template::Asset)
                    && e.health.as_ref().map(|h| h.connection_status())
                        != Some(ConnectionStatus::Offline)
                    && source_time(e).is_some_and(|t| t.physical_ms < cutoff_ms)
            })
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// Assets that have gone quiet since `cutoff_ms` without being marked offline, with how they
    /// look now: their problems say the link is late, which nothing else would announce.
    pub fn late_assets(&self, cutoff_ms: u64) -> Vec<(String, Change)> {
        self.silent_assets(cutoff_ms)
            .into_iter()
            .filter_map(|id| {
                let (_, e) = self.published.get(&id)?;
                let change = Change {
                    kind: ChangeKind::Updated,
                    entity: self.view(e),
                };
                Some((id, change))
            })
            .collect()
    }

    /// The owner and the entity as published, before corrections: what gets stored.
    pub fn published(&self, id: &str) -> Option<(&str, &Entity)> {
        self.published.get(id).map(|(o, e)| (o.as_str(), e))
    }

    /// Sets an entity the node derives itself, such as a zone from its doc, without the
    /// ownership and age checks.
    pub fn set_derived(&mut self, owner: &str, entity: Entity) -> Change {
        let kind = match self.published.contains_key(&entity.entity_id) {
            true => ChangeKind::Updated,
            false => ChangeKind::Created,
        };
        let view = self.view(&entity);
        self.published
            .insert(entity.entity_id.clone(), (owner.to_string(), entity));
        Change { kind, entity: view }
    }

    /// Removes a derived entity, if held.
    pub fn remove_derived(&mut self, id: &str) -> Option<Change> {
        let (_, e) = self.published.remove(id)?;
        Some(Change {
            kind: ChangeKind::Deleted,
            entity: self.view(&e),
        })
    }

    /// Every entity as published, with its owner.
    pub fn all_published(&self) -> impl Iterator<Item = (&str, &Entity)> {
        self.published.values().map(|(o, e)| (o.as_str(), e))
    }

    /// Every correction: entity id, field path, value, and who made it.
    pub fn all_corrections(&self) -> Vec<(String, String, Entity, Provenance)> {
        let mut all = Vec::new();
        for (id, list) in &self.corrections {
            for c in list {
                let (path, value, by) =
                    (c.field_path.clone(), c.value.clone(), c.provenance.clone());
                all.push((id.clone(), path, value, by));
            }
        }
        all
    }

    /// A correction made on another node. The newest by its provenance stamp wins, and it is
    /// kept even if the entity isn't here yet. Returns the entity as it now looks, if held.
    pub fn merge_correction(
        &mut self,
        id: &str,
        field_path: &str,
        value: Entity,
        by: Provenance,
    ) -> Result<Option<Change>, Rejection> {
        if !OVERRIDABLE.iter().any(|(path, _)| *path == field_path) {
            return Err(Rejection::UnsupportedOverride(field_path.to_string()));
        }
        let stamp = |p: &Provenance| p.source_update_time.clone().unwrap_or_default();
        let list = self.corrections.entry(id.to_string()).or_default();
        if let Some(held) = list.iter().find(|c| c.field_path == field_path)
            && hlc::compare(&stamp(&by), &stamp(&held.provenance)) != Ordering::Greater
        {
            return Err(Rejection::Stale);
        }
        list.retain(|c| c.field_path != field_path);
        list.push(Correction {
            field_path: field_path.to_string(),
            value,
            provenance: by,
        });
        Ok(self.published.get(id).map(|(_, held)| Change {
            kind: ChangeKind::Updated,
            entity: self.view(held),
        }))
    }

    /// The corrections held for an entity: field path, value, and who made it.
    pub fn corrections_of(&self, id: &str) -> Vec<(String, Entity, Provenance)> {
        self.corrections
            .get(id)
            .map(|list| {
                list.iter()
                    .map(|c| (c.field_path.clone(), c.value.clone(), c.provenance.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        self.published.len()
    }

    pub fn is_empty(&self) -> bool {
        self.published.is_empty()
    }

    /// The entity as subscribers see it: what the owner published with corrections on top.
    pub fn get(&self, id: &str) -> Option<Entity> {
        self.published.get(id).map(|(_, e)| self.view(e))
    }

    /// Every live entity, as subscribers see it.
    pub fn snapshot(&self) -> Vec<Entity> {
        let mut all: Vec<Entity> = self.published.values().map(|(_, e)| self.view(e)).collect();
        all.sort_by(|a, b| a.entity_id.cmp(&b.entity_id));
        all
    }

    /// The live entities `keep` takes, as subscribers see them, in the snapshot's order: the same as filtering
    /// `snapshot()`, without making a view of every entity held. With the map's features the node holds some 15,000,
    /// and a snapshot made them all under the state lock, which every other question and update waits on. `keep` is
    /// asked of the view, and the published entity first only where no correction can change what it reads.
    pub fn matching(&self, keep: impl Fn(&Entity) -> bool) -> Vec<Entity> {
        let mut all: Vec<Entity> = self
            .published
            .values()
            .filter(|(_, e)| self.corrections.contains_key(&e.entity_id) || keep(e))
            .map(|(_, e)| self.view(e))
            .filter(|e| keep(e))
            .collect();
        all.sort_by(|a, b| a.entity_id.cmp(&b.entity_id));
        all
    }

    /// Creates or updates an entity on behalf of `owner`. `now` stamps it if the publisher didn't.
    pub fn publish(
        &mut self,
        owner: &str,
        mut entity: Entity,
        now: Hlc,
    ) -> Result<Change, Rejection> {
        if entity.entity_id.is_empty() {
            return Err(Rejection::Invalid("entity_id is empty"));
        }
        if !entity.is_live {
            return self.delete(owner, &entity.entity_id);
        }
        let provenance = entity.provenance.get_or_insert_with(Default::default);
        provenance.integration_name = owner.to_string();
        if provenance.source_node_id.is_empty() {
            provenance.source_node_id = now.node_id.clone();
        }
        if provenance.source_update_time.is_none() {
            provenance.source_update_time = Some(now);
        }
        let kind = match self.published.get(&entity.entity_id) {
            Some((holder, _)) if !same_owner(holder, owner) => {
                return Err(Rejection::NotOwner {
                    owner: holder.clone(),
                });
            }
            Some((_, held)) => {
                // Equal counts as stale too: it's the same update arriving twice.
                if let (Some(new), Some(old)) = (source_time(&entity), source_time(held))
                    && hlc::compare(new, old) != Ordering::Greater
                {
                    return Err(Rejection::Stale);
                }
                ChangeKind::Updated
            }
            None => ChangeKind::Created,
        };
        let view = self.view(&entity);
        self.published
            .insert(entity.entity_id.clone(), (owner.to_string(), entity));
        Ok(Change { kind, entity: view })
    }

    /// Removes an entity. Only its owner may.
    pub fn delete(&mut self, by: &str, id: &str) -> Result<Change, Rejection> {
        match self.published.get(id) {
            None => Err(Rejection::UnknownEntity),
            Some((owner, _)) if !same_owner(owner, by) => Err(Rejection::NotOwner {
                owner: owner.clone(),
            }),
            Some(_) => {
                let (_, e) = self.published.remove(id).expect("checked above");
                Ok(Change {
                    kind: ChangeKind::Deleted,
                    entity: self.view(&e),
                })
            }
        }
    }

    /// Sets one field of someone else's entity, as an operator's correction.
    pub fn override_field(
        &mut self,
        id: &str,
        field_path: &str,
        value: Entity,
        by: Provenance,
    ) -> Result<Change, Rejection> {
        if !OVERRIDABLE.iter().any(|(path, _)| *path == field_path) {
            return Err(Rejection::UnsupportedOverride(field_path.to_string()));
        }
        let Some((_, held)) = self.published.get(id) else {
            return Err(Rejection::UnknownEntity);
        };
        if field_path == "correlation" {
            let primary = value
                .correlation
                .as_ref()
                .map(|c| c.primary_entity_id.as_str())
                .unwrap_or_default();
            if primary == id {
                return Err(Rejection::Invalid("a track can't be merged into itself"));
            }
            if !primary.is_empty() && !self.published.contains_key(primary) {
                return Err(Rejection::UnknownEntity);
            }
        }
        let held = held.clone();
        let list = self.corrections.entry(id.to_string()).or_default();
        list.retain(|c| c.field_path != field_path);
        list.push(Correction {
            field_path: field_path.to_string(),
            value,
            provenance: by,
        });
        Ok(Change {
            kind: ChangeKind::Updated,
            entity: self.view(&held),
        })
    }

    /// Deletes every entity whose expiry has passed. Entities marked `no_expiry` never do.
    pub fn expire(&mut self, now_ms: i64) -> Vec<Change> {
        let gone: Vec<String> = self
            .published
            .iter()
            .filter(|(_, (_, e))| {
                !e.no_expiry && e.expiry_time.as_ref().is_some_and(|t| ms(t) <= now_ms)
            })
            .map(|(id, _)| id.clone())
            .collect();
        let removed: Vec<Entity> = gone
            .iter()
            .filter_map(|id| self.published.remove(id))
            .map(|(_, e)| e)
            .collect();
        removed
            .iter()
            .map(|e| Change {
                kind: ChangeKind::Deleted,
                entity: self.view(e),
            })
            .collect()
    }

    /// Sets the assets whose job's agent can't think, from the jobs this node holds. The assets whose problems
    /// changed, as they now are.
    pub fn set_thinking_down(&mut self, ids: std::collections::HashSet<String>) -> Vec<Change> {
        let changed: Vec<String> = ids
            .symmetric_difference(&self.thinking_down)
            .cloned()
            .collect();
        self.thinking_down = ids;
        changed
            .iter()
            .filter_map(|id| self.published.get(id))
            .map(|(_, e)| Change {
                kind: ChangeKind::Updated,
                entity: self.view(e),
            })
            .collect()
    }

    fn view(&self, published: &Entity) -> Entity {
        let mut e = published.clone();
        // Derived here, from what this node holds: whatever a publisher sent is ignored.
        e.problems = (e.ontology.as_ref().map(|o| o.template()) == Some(Template::Asset))
            .then(|| crate::problems::of(&e, now_ms()));
        if self.thinking_down.contains(&e.entity_id)
            && let Some(p) = e.problems.as_mut()
        {
            p.problems.push(crate::problems::thinking_down());
        }
        let twin = mode3(&e).and_then(|code| {
            let (_, o) = self.published.values().find(|(_, o)| {
                o.entity_id != e.entity_id
                    && o.is_live
                    && o.ontology.as_ref().map(|t| t.template()) == Some(Template::Asset)
                    && mode3(o) == Some(code)
            })?;
            let name = o
                .aliases
                .as_ref()
                .map_or(o.entity_id.as_str(), |a| a.name.as_str());
            Some(crate::problems::shared_code(code, name))
        });
        if let (Some(p), Some(twin)) = (e.problems.as_mut(), twin) {
            p.problems.push(twin);
        }
        // Its reach not fully held by the data it decides with (CRITICAL_DATA_PLAN.md step 5), as the node holding for
        // it says on its own entity.
        if let Some(p) = e.problems.as_mut() {
            let held = self.published.values().filter_map(|(_, n)| n.held_data.as_ref()).find(|h| h.role == "asset" && h.asset_ids.contains(&e.entity_id));
            if let Some(h) = held {
                for s in h.sources.iter().filter(|s| !s.edition.is_empty() && s.wanted > 0 && s.held < s.wanted) {
                    p.problems.push(crate::problems::reach_short(&s.name, s.held, s.wanted));
                }
            }
        }
        // The weather where it is: hazards and lightning this node holds (WEATHER_PLAN.md step 4).
        let heard = e.problems.as_ref().is_some_and(|p| {
            !p.problems
                .iter()
                .any(|x| x.id == "link" && x.level == crate::pb::ProblemLevel::Warning as i32)
        });
        if heard {
            let items = self.published.values().map(|(_, o)| o).filter(|o| {
                o.feature
                    .as_ref()
                    .is_some_and(|f| f.hazard.is_some() || f.kind == "flash")
            });
            let wx = crate::problems::weather(&e, items, now_ms());
            // The route ahead, as its home node checked it (ROUTE_PLANNING_PLAN step 3.4).
            let route = self
                .published
                .get(&crate::checks::entity_id(&e.entity_id))
                .and_then(|(_, c)| c.route_check.as_ref())
                .map(crate::checks::problems)
                .unwrap_or_default();
            if let Some(p) = e.problems.as_mut() {
                p.problems.extend(wx);
                p.problems.extend(route);
            }
        }
        let Some(list) = self.corrections.get(&e.entity_id) else {
            return emergency_first(e);
        };
        for c in list {
            if let Some((_, apply)) = OVERRIDABLE.iter().find(|(path, _)| *path == c.field_path) {
                apply(&mut e, &c.value);
            }
        }
        e.overrides = Some(Overrides {
            overrides: list
                .iter()
                .map(|c| Override {
                    field_path: c.field_path.clone(),
                    provenance: Some(c.provenance.clone()),
                })
                .collect(),
        });
        emergency_first(e)
    }
}

/// An asset in an emergency carries it at the top of its problem line (IDENTITY_PLAN step 4).
fn emergency_first(mut e: Entity) -> Entity {
    let em = crate::identity::emergency(&e);
    if let (Some(p), Some(em)) = (e.problems.as_mut(), em) {
        p.problems.insert(0, crate::problems::emergency(&em));
    }
    e
}

/// An entity's own Mode 3/A code, when it has one.
fn mode3(e: &Entity) -> Option<u32> {
    e.transponder_codes
        .as_ref()
        .map(|t| t.mode3)
        .filter(|c| *c != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Aliases, Disposition, MilView};

    fn at(ms: u64) -> Hlc {
        Hlc {
            physical_ms: ms,
            logical: 0,
            node_id: "n1".into(),
        }
    }

    fn track(id: &str, update_ms: u64, disposition: Disposition) -> Entity {
        Entity {
            entity_id: id.into(),
            is_live: true,
            provenance: Some(Provenance {
                source_update_time: Some(at(update_ms)),
                ..Default::default()
            }),
            mil_view: Some(MilView {
                disposition: disposition as i32,
                ..Default::default()
            }),
            aliases: Some(Aliases {
                name: "TRK-001".into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn classified_as(d: Disposition) -> Entity {
        Entity {
            mil_view: Some(MilView {
                disposition: d as i32,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn operator() -> Provenance {
        Provenance {
            source_node_id: "n1".into(),
            integration_name: "browser".into(),
            ..Default::default()
        }
    }

    #[test]
    fn two_assets_on_one_code_each_say_so() {
        use crate::pb::{Ontology, TransponderCodes};
        let asset = |id: &str, name: &str, code: u32| Entity {
            entity_id: id.into(),
            is_live: true,
            ontology: Some(Ontology {
                template: Template::Asset as i32,
                ..Default::default()
            }),
            aliases: Some(Aliases {
                name: name.into(),
                ..Default::default()
            }),
            transponder_codes: Some(TransponderCodes {
                mode3: code,
                ..Default::default()
            }),
            ..Default::default()
        };
        let code_problem = |s: &Store, id: &str| {
            s.get(id)
                .unwrap()
                .problems
                .unwrap()
                .problems
                .into_iter()
                .find(|p| p.id == "code")
                .map(|p| p.detail)
        };
        let mut s = Store::new();
        s.publish("sim", asset("a1", "ALPHA-1", 4501), at(1))
            .unwrap();
        s.publish("sim", asset("h7", "GOLF-7", 4502), at(1))
            .unwrap();
        assert_eq!(code_problem(&s, "a1"), None);
        s.publish("sim", asset("h7", "GOLF-7", 4501), at(2))
            .unwrap();
        assert_eq!(
            code_problem(&s, "a1").as_deref(),
            Some("4501 also on GOLF-7")
        );
        assert_eq!(
            code_problem(&s, "h7").as_deref(),
            Some("4501 also on ALPHA-1")
        );
    }

    /// CRITICAL_DATA_PLAN.md step 5: an asset whose node holds part of its reach of a versioned source says so.
    #[test]
    fn an_asset_whose_reach_is_not_all_held_says_so() {
        use crate::pb::{HeldData, HeldSource, Ontology};
        let asset = Entity {
            entity_id: "a2".into(),
            is_live: true,
            ontology: Some(Ontology { template: Template::Asset as i32, ..Default::default() }),
            ..Default::default()
        };
        let node = |held: u32| Entity {
            entity_id: "node-asset-1".into(),
            is_live: true,
            held_data: Some(HeldData {
                role: "asset".into(),
                asset_ids: vec!["a2".into()],
                sources: vec![
                    HeldSource { source_id: "src-terrain".into(), name: "Terrain heights".into(), held, wanted: 50, edition: "GLO-30 · EGM96 v1 r3".into(), ..Default::default() },
                    // Weather isn't versioned: a run filling in is not this.
                    HeldSource { source_id: "src-wx-gfs".into(), name: "GFS".into(), held: 1, wanted: 9, ..Default::default() },
                ],
                ..Default::default()
            }),
            ..Default::default()
        };
        let short = |s: &Store| {
            s.get("a2").unwrap().problems.unwrap().problems.into_iter().filter(|p| p.id == "reach-data").map(|p| p.detail).collect::<Vec<_>>()
        };
        let mut s = Store::new();
        s.publish("asset-1/onboard", node(41), at(1)).unwrap();
        s.publish("sim", asset.clone(), at(1)).unwrap();
        assert_eq!(short(&s), ["Terrain heights 82% of reach held"]);
        s.publish("asset-1/onboard", node(50), at(2)).unwrap();
        s.publish("sim", asset, at(2)).unwrap();
        assert!(short(&s).is_empty(), "all held");
    }

    #[test]
    fn first_publish_creates_and_later_ones_update() {
        let mut s = Store::new();
        assert_eq!(
            s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
                .unwrap()
                .kind,
            ChangeKind::Created
        );
        assert_eq!(
            s.publish("sim", track("t1", 2, Disposition::Unknown), at(2))
                .unwrap()
                .kind,
            ChangeKind::Updated
        );
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn only_the_owner_may_write() {
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        assert_eq!(
            s.publish("other", track("t1", 2, Disposition::Hostile), at(2)),
            Err(Rejection::NotOwner {
                owner: "sim".into()
            })
        );
        assert_eq!(
            s.delete("other", "t1"),
            Err(Rejection::NotOwner {
                owner: "sim".into()
            })
        );
    }

    #[test]
    fn an_older_or_repeated_update_is_dropped() {
        let mut s = Store::new();
        s.publish("sim", track("t1", 5, Disposition::Unknown), at(5))
            .unwrap();
        assert_eq!(
            s.publish("sim", track("t1", 4, Disposition::Unknown), at(6)),
            Err(Rejection::Stale)
        );
        assert_eq!(
            s.publish("sim", track("t1", 5, Disposition::Unknown), at(6)),
            Err(Rejection::Stale)
        );
    }

    #[test]
    fn an_unstamped_publish_is_stamped_by_the_node() {
        let mut s = Store::new();
        let mut e = track("t1", 0, Disposition::Unknown);
        e.provenance = None;
        let change = s.publish("sim", e, at(42)).unwrap();
        let p = change.entity.provenance.unwrap();
        assert_eq!(p.source_update_time.unwrap().physical_ms, 42);
        assert_eq!(
            (p.source_node_id.as_str(), p.integration_name.as_str()),
            ("n1", "sim")
        );
    }

    #[test]
    fn an_override_survives_the_owners_next_publish() {
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        let change = s
            .override_field(
                "t1",
                "mil_view.disposition",
                classified_as(Disposition::Hostile),
                operator(),
            )
            .unwrap();
        assert_eq!(
            change.entity.mil_view.unwrap().disposition(),
            Disposition::Hostile
        );

        // The sensor still thinks it's unknown, and says so every tick: the classification stands.
        s.publish("sim", track("t1", 2, Disposition::Unknown), at(2))
            .unwrap();
        let seen = s.get("t1").unwrap();
        assert_eq!(seen.mil_view.unwrap().disposition(), Disposition::Hostile);
        assert_eq!(
            seen.overrides.unwrap().overrides[0].field_path,
            "mil_view.disposition"
        );
    }

    #[test]
    fn matching_is_a_filtered_snapshot_corrections_and_all() {
        let mut s = Store::new();
        for (id, d) in [("t3", Disposition::Hostile), ("t1", Disposition::Unknown), ("t2", Disposition::Unknown), ("t4", Disposition::Friendly)] {
            s.publish("sim", track(id, 1, d), at(1)).unwrap();
        }
        // Published unknown, made hostile by an operator: matched by what subscribers see, not what was published.
        s.override_field("t2", "mil_view.disposition", classified_as(Disposition::Hostile), operator()).unwrap();
        // And the other way round: published hostile, corrected to friend.
        s.override_field("t3", "mil_view.disposition", classified_as(Disposition::Friendly), operator()).unwrap();
        let hostile = |e: &Entity| e.mil_view.as_ref().is_some_and(|m| m.disposition() == Disposition::Hostile);
        let ids = |v: Vec<Entity>| v.into_iter().map(|e| e.entity_id).collect::<Vec<_>>();
        assert_eq!(ids(s.matching(hostile)), ["t2"]);
        assert_eq!(s.matching(hostile), s.snapshot().into_iter().filter(|e| hostile(e)).collect::<Vec<_>>());
        assert_eq!(ids(s.matching(|_| true)), ["t1", "t2", "t3", "t4"], "in the snapshot's order");
    }

    #[test]
    fn weather_limits_are_only_tightened() {
        use crate::pb::{TaskCatalog, WeatherLimits};
        let limits = |wind_mps, gust_mps| TaskCatalog {
            weather_limits: Some(WeatherLimits { wind_mps, gust_mps }),
            ..Default::default()
        };
        let mut s = Store::new();
        let mut asset = track("a1", 1, Disposition::Friendly);
        asset.task_catalog = Some(limits(10.0, 14.0));
        s.publish("sim", asset.clone(), at(1)).unwrap();
        let set = |s: &mut Store, wind, gust| {
            let by = Entity {
                task_catalog: Some(limits(wind, gust)),
                ..Default::default()
            };
            let e = s
                .override_field("a1", "task_catalog.weather_limits", by, operator())
                .unwrap()
                .entity;
            let l = e.task_catalog.unwrap().weather_limits.unwrap();
            (l.wind_mps, l.gust_mps)
        };
        // Tighter for the day; the gust it set looser stays its own.
        assert_eq!(set(&mut s, 6.0, 20.0), (6.0, 14.0));
        // Through the asset's next publish.
        asset.provenance.as_mut().unwrap().source_update_time = Some(at(2));
        s.publish("sim", asset, at(2)).unwrap();
        let l = s
            .get("a1")
            .unwrap()
            .task_catalog
            .unwrap()
            .weather_limits
            .unwrap();
        assert_eq!((l.wind_mps, l.gust_mps), (6.0, 14.0));
        // Zeros take it off.
        assert_eq!(set(&mut s, 0.0, 0.0), (10.0, 14.0));
    }

    #[test]
    fn the_two_flags_are_set_apart() {
        use crate::pb::TargetPriority;
        let flag = |threat, high_value_target| Entity {
            target_priority: Some(TargetPriority {
                threat,
                high_value_target,
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        // Two operators, one flag each: neither value carries the other's, and both stand.
        s.override_field(
            "t1",
            "target_priority.threat",
            flag(true, false),
            operator(),
        )
        .unwrap();
        s.override_field(
            "t1",
            "target_priority.high_value_target",
            flag(false, true),
            operator(),
        )
        .unwrap();
        s.publish("sim", track("t1", 2, Disposition::Unknown), at(2))
            .unwrap();
        let p = s.get("t1").unwrap().target_priority.unwrap();
        assert!(p.threat && p.high_value_target);

        s.override_field(
            "t1",
            "target_priority.threat",
            flag(false, false),
            operator(),
        )
        .unwrap();
        let p = s.get("t1").unwrap().target_priority.unwrap();
        assert!(!p.threat && p.high_value_target);
    }

    #[test]
    fn a_threats_ceiling_and_line_of_sight_are_overrides_of_their_own() {
        use crate::pb::TargetPriority;
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        let with = |p: TargetPriority| Entity {
            target_priority: Some(p),
            ..Default::default()
        };
        let range = with(TargetPriority {
            threat_range_m: 20_000.0,
            ..Default::default()
        });
        s.override_field("t1", "target_priority.threat_range_m", range, operator())
            .unwrap();
        let ceiling = with(TargetPriority {
            threat_ceiling_m: 6000.0,
            threat_ceiling_ref: crate::pb::AltRef::Agl as i32,
            ..Default::default()
        });
        s.override_field(
            "t1",
            "target_priority.threat_ceiling_m",
            ceiling,
            operator(),
        )
        .unwrap();
        let los = with(TargetPriority {
            line_of_sight: true,
            ..Default::default()
        });
        s.override_field("t1", "target_priority.line_of_sight", los, operator())
            .unwrap();
        let antenna = with(TargetPriority {
            threat_antenna_m: 25.0,
            ..Default::default()
        });
        s.override_field("t1", "target_priority.threat_antenna_m", antenna, operator())
            .unwrap();
        s.publish("sim", track("t1", 2, Disposition::Unknown), at(2))
            .unwrap();
        // Each set by its own path, none undoing another, all surviving the next report.
        let p = s.get("t1").unwrap().target_priority.unwrap();
        assert_eq!(
            (p.threat_range_m, p.threat_ceiling_m, p.line_of_sight, p.threat_antenna_m),
            (20_000.0, 6000.0, true, 25.0)
        );
        assert_eq!(p.threat_ceiling_ref(), crate::pb::AltRef::Agl, "the reference goes with the ceiling");
    }

    #[test]
    fn a_threat_range_and_a_signals_track_survive_the_next_report() {
        use crate::pb::{Signal, TargetPriority};
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        let range = Entity {
            target_priority: Some(TargetPriority {
                threat_range_m: 2000.0,
                ..Default::default()
            }),
            ..Default::default()
        };
        s.override_field("t1", "target_priority.threat_range_m", range, operator())
            .unwrap();
        let link = Entity {
            signal: Some(Signal {
                track_id: "trk-9".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        s.override_field("t1", "signal.track_id", link, operator())
            .unwrap();
        // The publisher reports again, knowing nothing of either.
        let mut again = track("t1", 2, Disposition::Unknown);
        again.signal = Some(Signal {
            frequency_mhz: 433.9,
            ..Default::default()
        });
        s.publish("sim", again, at(2)).unwrap();
        let seen = s.get("t1").unwrap();
        assert_eq!(seen.target_priority.unwrap().threat_range_m, 2000.0);
        let signal = seen.signal.unwrap();
        assert_eq!(
            (signal.track_id.as_str(), signal.frequency_mhz),
            ("trk-9", 433.9)
        );
    }

    #[test]
    fn a_merge_points_one_track_at_another_and_a_split_takes_it_back() {
        use crate::pb::Correlation;
        let into = |primary: &str, from: &str| Entity {
            correlation: Some(Correlation {
                primary_entity_id: primary.into(),
                decorrelated_from: from.into(),
            }),
            ..Default::default()
        };
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        s.publish("sim", track("t2", 1, Disposition::Unknown), at(1))
            .unwrap();
        assert_eq!(
            s.override_field("t2", "correlation", into("t2", ""), operator()),
            Err(Rejection::Invalid("a track can't be merged into itself"))
        );
        assert_eq!(
            s.override_field("t2", "correlation", into("t9", ""), operator()),
            Err(Rejection::UnknownEntity)
        );
        s.override_field("t2", "correlation", into("t1", ""), operator())
            .unwrap();
        // The sensor keeps publishing t2 as its own; the merge stands.
        s.publish("sim", track("t2", 2, Disposition::Unknown), at(2))
            .unwrap();
        let c = s.get("t2").unwrap().correlation.unwrap();
        assert_eq!(c.primary_entity_id, "t1");

        s.override_field("t2", "correlation", into("", "t1"), operator())
            .unwrap();
        let c = s.get("t2").unwrap().correlation.unwrap();
        assert_eq!(
            (c.primary_entity_id.as_str(), c.decorrelated_from.as_str()),
            ("", "t1")
        );
    }

    #[test]
    fn an_override_outlives_the_entity_and_returns_with_it() {
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        s.override_field(
            "t1",
            "mil_view.disposition",
            classified_as(Disposition::Hostile),
            operator(),
        )
        .unwrap();
        s.delete("sim", "t1").unwrap();
        s.publish("sim", track("t1", 3, Disposition::Unknown), at(3))
            .unwrap();
        assert_eq!(
            s.get("t1").unwrap().mil_view.unwrap().disposition(),
            Disposition::Hostile
        );
    }

    #[test]
    fn only_listed_fields_can_be_overridden() {
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        assert_eq!(
            s.override_field("t1", "location.position", Entity::default(), operator()),
            Err(Rejection::UnsupportedOverride("location.position".into()))
        );
    }

    #[test]
    fn expiry_deletes_all_but_no_expiry_entities() {
        let mut s = Store::new();
        let mut old = track("t1", 1, Disposition::Unknown);
        old.expiry_time = Some(Timestamp {
            seconds: 10,
            nanos: 0,
        });
        let mut zone = track("z1", 1, Disposition::Unknown);
        zone.expiry_time = Some(Timestamp {
            seconds: 10,
            nanos: 0,
        });
        zone.no_expiry = true;
        s.publish("sim", old, at(1)).unwrap();
        s.publish("browser", zone, at(1)).unwrap();

        assert!(s.expire(9_999).is_empty());
        let gone = s.expire(10_000);
        assert_eq!(gone.len(), 1);
        assert_eq!(
            (gone[0].kind, gone[0].entity.entity_id.as_str()),
            (ChangeKind::Deleted, "t1")
        );
        assert!(s.get("z1").is_some());
    }

    #[test]
    fn a_node_side_offline_keeps_the_stamp_and_a_newer_publish_brings_it_back() {
        let asset = |ms| {
            let mut e = track("a1", ms, Disposition::Unknown);
            e.ontology = Some(crate::pb::Ontology {
                template: Template::Asset as i32,
                ..Default::default()
            });
            e.health = Some(Health {
                connection_status: ConnectionStatus::Online as i32,
                status: HealthStatus::Healthy as i32,
                ..Default::default()
            });
            e.sensors = Some(crate::pb::Sensors {
                sensors: vec![crate::pb::Sensor {
                    video: Some(crate::pb::VideoStream {
                        url: "http://media/A-1/whep".into(),
                        status: StreamStatus::Live as i32,
                    }),
                    ..Default::default()
                }],
            });
            e
        };
        let video = |e: &Entity| {
            e.sensors.as_ref().unwrap().sensors[0]
                .video
                .as_ref()
                .unwrap()
                .status()
        };
        let mut s = Store::new();
        s.publish("sim", asset(5), at(5)).unwrap();
        assert_eq!(s.silent_assets(10), ["a1"]);
        assert!(s.silent_assets(5).is_empty());

        let change = s.set_connection("a1", ConnectionStatus::Offline).unwrap();
        assert_eq!(video(&change.entity), StreamStatus::Inactive);
        let health = change.entity.health.unwrap();
        assert_eq!(health.connection_status(), ConnectionStatus::Offline);
        assert_eq!(health.status(), HealthStatus::Offline);
        assert_eq!(
            source_time(&s.get("a1").unwrap()).unwrap().physical_ms,
            5,
            "stamp untouched"
        );
        assert!(s.set_connection("a1", ConnectionStatus::Offline).is_none());
        assert!(s.silent_assets(10).is_empty(), "already offline");

        // The owner's next publish, newer than the stamp, is accepted and online again.
        s.publish("sim", asset(6), at(6)).unwrap();
        assert_eq!(video(&s.get("a1").unwrap()), StreamStatus::Live);
        let back = s.get("a1").unwrap().health.unwrap();
        assert_eq!(back.connection_status(), ConnectionStatus::Online);
        assert_eq!(back.status(), HealthStatus::Healthy);
    }

    #[test]
    fn only_assets_have_a_connection() {
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        assert!(s.set_connection("t1", ConnectionStatus::Offline).is_none());
        assert!(
            s.set_connection("nope", ConnectionStatus::Offline)
                .is_none()
        );
    }

    #[test]
    fn publishing_not_live_deletes() {
        let mut s = Store::new();
        s.publish("sim", track("t1", 1, Disposition::Unknown), at(1))
            .unwrap();
        let mut dead = track("t1", 2, Disposition::Unknown);
        dead.is_live = false;
        assert_eq!(
            s.publish("sim", dead, at(2)).unwrap().kind,
            ChangeKind::Deleted
        );
        assert!(s.is_empty());
    }
}
