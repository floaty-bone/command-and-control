//! Outside data plugged in by configuration (DATA_SOURCES_PLAN.md). A gateway started with `--sources <dir>` reads
//! every `*.toml` there, fetches each on its schedule and publishes what it got as its own data: one
//! `TEMPLATE_SOURCE` entity per source with its state and layers, and either an entity per item (a live source) or
//! a snapshot of every item as objects of `FeatureSet`s (a reference source), which an operator node fetches only
//! when its browser asks. Keys stay in the gateway's environment.
#![cfg_attr(not(feature = "fetch"), allow(unused_imports, dead_code))]

#[cfg(feature = "fetch")]
pub mod adapters;
#[cfg(feature = "fetch")]
pub mod aviation;
pub mod file;
pub mod http;
pub mod lease;
#[cfg(feature = "fetch")]
pub mod lightning;
pub mod tier;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use prost::Message;
use prost_types::Timestamp;

use crate::node::Node;
use crate::pb::client_message::Body as Request;
use crate::pb::{
    Aliases, ClientRole, Entity, Feature, FeatureSet, LayerStyle, Location, Ontology, Position,
    PublishEntity, Shape as PbShape, Source, SourceLayer, SourceRole, SourceShape, SourceState,
    Tag, Template,
};
#[cfg(feature = "fetch")]
use adapters::Item;
use file::{Shape, SourceFile, Style};

/// The content type of a snapshot's parts.
pub const FEATURES: &str = "application/x-c2-features";
#[cfg(feature = "fetch")]
/// The most bytes in one part of a snapshot, under the object store's cap.
const PART_BYTES: usize = 700 * 1024;
#[cfg(feature = "fetch")]
/// The least a live item lives without being heard again.
const LEAST_LIFE_MS: i64 = 15 * 60_000;
#[cfg(feature = "fetch")]
/// Waits after failed fetches: doubling from the first, never longer than the source's own `every`.
const FIRST_RETRY: Duration = Duration::from_secs(60);
#[cfg(feature = "fetch")]
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
#[cfg(feature = "fetch")]
/// How long a withdrawn source is still seen, saying so, before it expires everywhere.
const WITHDRAWN_MS: i64 = 10 * 60_000;
#[cfg(feature = "fetch")]
/// How long after a peer comes up its live items are sent again.
const SETTLE: Duration = Duration::from_secs(5);

/// The entity a source is published as.
/// The rights an operator node stands by with (MESH_DATA_PLAN.md step 6): `data/<id>` for each perishable or event
/// source file in `dir`, by its own `tier` line, sorted. Never a right by tier: a source's tier is said by whoever
/// publishes it, so such a right would let a standby call terrain perishable and sign it.
pub fn standby_rights(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            let id = p.file_stem()?.to_string_lossy().to_ascii_lowercase();
            stands_by(&text).then(|| format!("data/{id}"))
        })
        .collect();
    out.sort();
    out
}

/// Whether a source file's tier is perishable or event, from its `tier = "..."` line.
fn stands_by(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim();
        l.strip_prefix("tier").map(str::trim_start).and_then(|r| r.strip_prefix('=')).is_some_and(|v| {
            let v = v.split('#').next().unwrap_or("").trim().trim_matches('"');
            v == "perishable" || v == "event"
        })
    })
}

/// `2026-10-28T14:05:10.123Z` as milliseconds.
pub fn parse_iso(s: &str) -> Option<i64> {
    let t = time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()?;
    i64::try_from(t.unix_timestamp_nanos() / 1_000_000).ok()
}

pub fn source_entity_id(id: &str) -> String {
    format!("src-{id}")
}

/// The entity a live source's item is published as.
pub fn item_entity_id(source: &str, item: &str) -> String {
    format!("{source}.{item}")
}

/// Who publishes it: the gateway's sources service.
pub(crate) fn owner(node: &Node) -> String {
    format!("{}/sources", node.node_id)
}

#[cfg(feature = "fetch")]
/// Starts every source in `dir`. A file that can't be read is published as refused, with why.
pub async fn run(node: Arc<Node>, dir: &Path) {
    let mut paths: Vec<_> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .collect(),
        Err(e) => {
            tracing::error!(dir = %dir.display(), error = %e, "can't read the sources folder");
            return;
        }
    };
    paths.sort();
    tracing::info!(dir = %dir.display(), files = paths.len(), "fetching data sources");
    tokio::spawn(reannounce(node.clone()));
    withdraw_removed(&node, &paths).await;
    for path in paths {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        // A node fetches only the sources its certificate may publish (MESH_DATA_PLAN.md step 6): an operator node
        // standing by is given the whole folder and takes the perishable and event ones; terrain on it is no error.
        if let Some(identity) = node.identity.get()
            && !crate::editions::may_sign(identity, &stem.to_ascii_lowercase())
        {
            tracing::debug!(source = stem, "not this node's to fetch: no right to publish it");
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string());
        if let Ok(t) = &text
            && crate::weather::terrain::is_terrain(t)
        {
            match crate::weather::terrain::TerrainFile::parse(t) {
                Ok(f) => {
                    tokio::spawn(crate::weather::terrain::keep(node.clone(), f));
                }
                Err(why) => {
                    tracing::warn!(file = %path.display(), why, "terrain source refused");
                    let refused = Source { name: stem.clone(), shape: SourceShape::Grid as i32, state: SourceState::Refused as i32, error: why, ..Default::default() };
                    publish(&node, entity_of(&stem.to_ascii_lowercase(), refused)).await;
                }
            }
            continue;
        }
        if let Ok(t) = &text
            && crate::weather::is_grid(t)
        {
            match crate::weather::file::WeatherFile::parse(t) {
                Ok(f) => {
                    tokio::spawn(crate::weather::keep(node.clone(), f));
                }
                Err(why) => {
                    tracing::warn!(file = %path.display(), why, "weather source refused");
                    let refused = Source {
                        name: stem.clone(),
                        shape: SourceShape::Grid as i32,
                        state: SourceState::Refused as i32,
                        error: why,
                        ..Default::default()
                    };
                    publish(&node, entity_of(&stem.to_ascii_lowercase(), refused)).await;
                }
            }
            continue;
        }
        let parsed = text.and_then(|t| SourceFile::parse(&t));
        match parsed {
            Ok(f) if lightning::is_lightning(&f.format) => {
                tokio::spawn(lightning::keep(node.clone(), f));
            }
            Ok(f) => {
                tokio::spawn(keep(node.clone(), f));
            }
            Err(why) => {
                tracing::warn!(file = %path.display(), why, "source refused");
                let id: String = stem
                    .to_ascii_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect();
                let refused = Source {
                    name: stem.clone(),
                    state: SourceState::Refused as i32,
                    error: why,
                    ..Default::default()
                };
                publish(&node, entity_of(&id, refused)).await;
            }
        }
    }
}

#[cfg(feature = "fetch")]
/// Withdraws the sources this gateway published before whose files are gone. A source never expires by itself,
/// and a node that held one before it was deleted here would keep it, so it is published once more, saying it was
/// removed, to expire everywhere in `WITHDRAWN_MS`; `reannounce` sends it to nodes that come up meanwhile. Its live
/// items expire on their own.
async fn withdraw_removed(node: &Node, paths: &[std::path::PathBuf]) {
    let ids: std::collections::HashSet<String> = paths
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter_map(|t| toml::from_str::<toml::Table>(&t).ok())
        .filter_map(|t| t.get("id").and_then(|v| v.as_str()).map(source_entity_id))
        .chain(
            paths
                .iter()
                .filter_map(|p| p.file_stem())
                .map(|s| source_entity_id(&s.to_string_lossy().to_ascii_lowercase())),
        )
        .collect();
    let mine = owner(node);
    let gone: Vec<Entity> = {
        let st = node.state.lock().await;
        st.store
            .all_published()
            .filter(|(o, e)| {
                (*o == mine || *o == "sources")
                    && e.ontology.as_ref().map(|o| o.template) == Some(Template::Source as i32)
                    && e.no_expiry
                    && !ids.contains(&e.entity_id)
            })
            .map(|(_, e)| e.clone())
            .collect()
    };
    for e in gone {
        tracing::info!(id = e.entity_id, "source file removed; withdrawing it");
        let mut source = e.source.clone().unwrap_or_default();
        source.state = SourceState::Refused as i32;
        source.error = "Its file was removed from the gateway".into();
        publish(
            node,
            Entity {
                no_expiry: false,
                expiry_time: Some(timestamp(Node::now_ms() + WITHDRAWN_MS)),
                provenance: None,
                source: Some(source),
                ..e
            },
        )
        .await;
    }
}

#[cfg(feature = "fetch")]
/// Sends a live source's items again whenever an operator or gateway node comes up: they change only as often as
/// the source is fetched, every few minutes, and positioned data that expires goes out once, with no catching up
/// for a node that wasn't there (ARCHITECTURE.md §4.2: on reconnect, the current value only).
async fn reannounce(node: Arc<Node>) {
    use tokio::sync::broadcast::error::{RecvError, TryRecvError};
    let mut events = node.events.subscribe();
    // Peers up as last seen, by id, with their role. Only a peer going from down to up is sent the items again:
    // a peer event that changes something else (its route, a count) isn't a node coming up, and neither is falling
    // behind on the events. That was a loop: sending the items is more events than the channel holds, so the next
    // read lagged, and a lag sent everything again, a whole mesh's worth of updates every few seconds.
    let mut up = up_peers(&node).await;
    loop {
        let mut came: Vec<String> = Vec::new();
        match events.recv().await {
            Ok(event) => came.extend(came_up(&mut up, &event)),
            Err(RecvError::Lagged(_)) => came.extend(resync(&mut up, up_peers(&node).await)),
            Err(RecvError::Closed) => return,
        }
        if came.is_empty() {
            continue;
        }
        // A node that has just come up may not have heard this one yet, and drops what it can't check: wait for
        // both to have heard each other, then send once for every peer that came up meanwhile.
        tokio::time::sleep(SETTLE).await;
        loop {
            match events.try_recv() {
                Ok(event) => came.extend(came_up(&mut up, &event)),
                Err(TryRecvError::Lagged(_)) => came.extend(resync(&mut up, up_peers(&node).await)),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Closed) => return,
            }
        }
        // Only asset nodes came up: they are sent only what assets hold on board.
        let to_asset = came.iter().all(|role| role == "asset");
        let mine = owner(&node);
        let held: Vec<Entity> = {
            let st = node.state.lock().await;
            // An asset node is sent only the items of sources assets hold on board (WEATHER_PLAN.md step 3).
            let on_assets = |e: &Entity| {
                let src = e.feature.as_ref().map(|f| f.source_id.clone()).unwrap_or_default();
                st.store.get(&src).and_then(|s| s.source).is_some_and(|s| s.onboard.iter().any(|r| r == "asset"))
            };
            st.store
                .all_published()
                .filter(|(o, e)| {
                    (*o == mine || *o == "sources")
                        && match e.ontology.as_ref().map(|o| o.template) {
                            Some(t) if t == Template::Feature as i32 => !to_asset || on_assets(e),
                            // A withdrawn source: the only one that expires.
                            Some(t) if t == Template::Source as i32 => !e.no_expiry,
                            _ => false,
                        }
                })
                .map(|(_, e)| Entity {
                    provenance: None,
                    ..e.clone()
                })
                .collect()
        };
        if !held.is_empty() {
            tracing::debug!(
                items = held.len(),
                "a peer came up: sending the live sources' items again"
            );
        }
        for e in held {
            publish(&node, e).await;
        }
    }
}

#[cfg(feature = "fetch")]
/// The peers up now, not revoked, by id, with their role.
async fn up_peers(node: &Node) -> HashMap<String, String> {
    let st = node.state.lock().await;
    st.peers
        .iter()
        .filter(|(_, p)| p.up && !p.revoked)
        .map(|(id, p)| (id.clone(), p.role.clone()))
        .collect()
}

#[cfg(feature = "fetch")]
/// The role of the peer this event says came up, if it is one that was down; keeps `up` current.
fn came_up(up: &mut HashMap<String, String>, event: &crate::node::Event) -> Option<String> {
    let crate::node::Event::Peer { node_id, info } = event else {
        return None;
    };
    if !info.up || info.revoked {
        up.remove(node_id);
        return None;
    }
    up.insert(node_id.clone(), info.role.clone()).is_none().then(|| info.role.clone())
}

#[cfg(feature = "fetch")]
/// After missing events: the roles of the peers up now that weren't before, and `up` made the peers now.
fn resync(up: &mut HashMap<String, String>, now: HashMap<String, String>) -> Vec<String> {
    let came = now.iter().filter(|(id, _)| !up.contains_key(*id)).map(|(_, role)| role.clone()).collect();
    *up = now;
    came
}

#[cfg(feature = "fetch")]
/// How a source stands between fetches.
#[derive(Default)]
struct Status {
    state: SourceState,
    error: String,
    fetched_ms: i64,
    counts: Vec<u32>,
    /// A reference source's snapshot, by layer.
    parts: Vec<Vec<String>>,
    /// A live source's items published at its last fetch, by entity id.
    live: std::collections::BTreeSet<String>,
}

#[cfg(feature = "fetch")]
/// Fetches one source on its schedule, for as long as the gateway runs.
async fn keep(node: Arc<Node>, f: SourceFile) {
    let every = f.every().expect("checked when read");
    crate::sources::lease::turn(&node, &f.id).await;
    tokio::spawn(crate::sources::lease::renew(node.clone(), f.id.clone()));
    let mut status = restore(&node, &f).await;
    let key = match f.key_env.as_str() {
        "" => None,
        var => match std::env::var(var) {
            Ok(k) if !k.trim().is_empty() => Some(k.trim().to_string()),
            _ => {
                status.state = SourceState::NeedsKey;
                status.error = format!("Set {var} on the gateway");
                publish(&node, entity_of(&f.id, source_of(&f, &status))).await;
                tracing::info!(source = f.id, var, "source needs a key; not fetching");
                return;
            }
        },
    };
    // A snapshot fetched recently enough before a restart stands until it is due: it is kept on disk. A live
    // source's items aren't (they are positions, republished as they change), so it fetches at once.
    let since = Duration::from_millis((Node::now_ms() - status.fetched_ms).max(0) as u64);
    let held = status.fetched_ms > 0
        && f.shape == Shape::Reference
        && status.parts.iter().any(|p| !p.is_empty());
    if held && since < every {
        status.state = SourceState::Ok;
        publish(&node, entity_of(&f.id, source_of(&f, &status))).await;
        tokio::time::sleep(every - since).await;
    } else {
        status.state = SourceState::Starting;
        publish(&node, entity_of(&f.id, source_of(&f, &status))).await;
    }
    let mut retry = FIRST_RETRY;
    loop {
        lease::turn(&node, &f.id).await;
        let wait = match fetch(&f, key.as_deref())
            .await
            .and_then(|body| adapters::read(&f, &body))
        {
            Ok(items) => {
                let shown = take(&node, &f, &mut status, items).await;
                tracing::info!(source = f.id, items = shown, "source fetched");
                retry = FIRST_RETRY;
                every
            }
            Err(why) => {
                tracing::warn!(
                    source = f.id,
                    why,
                    "source fetch failed; keeping what it had"
                );
                status.state = SourceState::Unreachable;
                status.error = why;
                let wait = retry.min(every);
                retry = (retry * 2).min(every);
                wait
            }
        };
        publish(&node, entity_of(&f.id, source_of(&f, &status))).await;
        tokio::time::sleep(wait).await;
    }
}

#[cfg(feature = "fetch")]
/// What the gateway published last time, so a restart carries on from it.
async fn restore(node: &Node, f: &SourceFile) -> Status {
    let held = node.state.lock().await.store.get(&source_entity_id(&f.id));
    let Some(s) = held.and_then(|e| e.source) else {
        return Status::default();
    };
    Status {
        live: Default::default(),
        state: SourceState::Starting,
        error: String::new(),
        fetched_ms: s.fetched_time.as_ref().map_or(0, ms),
        counts: f
            .layers
            .iter()
            .map(|l| {
                s.layers
                    .iter()
                    .find(|h| h.id == l.id)
                    .map_or(0, |h| h.count)
            })
            .collect(),
        parts: f
            .layers
            .iter()
            .map(|l| {
                s.layers
                    .iter()
                    .find(|h| h.id == l.id)
                    .map(|h| h.snapshot_parts.clone())
                    .unwrap_or_default()
            })
            .collect(),
    }
}

#[cfg(feature = "fetch")]
/// The source's answer, from its url or else each mirror in turn.
async fn fetch(f: &SourceFile, key: Option<&str>) -> Result<Vec<u8>, String> {
    if f.format == "rdt" {
        return aviation::fetch_rdt(f, Node::now_ms()).await;
    }
    let mut last = String::new();
    for url in std::iter::once(&f.url).chain(&f.mirrors) {
        let url = match key {
            Some(k) => url.replace("{key}", &http::encode(k)),
            None => url.clone(),
        };
        let req = http::Request {
            url: &url,
            form: None,
            timeout: FETCH_TIMEOUT,
            max_bytes: f.max_mb as usize * 1_000_000,
            range: None,
        };
        match http::fetch(&req).await {
            Ok(body) => return unzip(&body, req.max_bytes),
            // Never the url itself in the error: it may carry the key.
            Err(why) => last = why,
        }
    }
    Err(last)
}

#[cfg(feature = "fetch")]
/// The answer as sent, or unzipped when it is gzip (a `.gz` file, such as the world's METARs): read by its first
/// two bytes, whatever the server says it is.
fn unzip(body: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if !body.starts_with(&[0x1f, 0x8b]) {
        return Ok(body.to_vec());
    }
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(body)
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("not gzip after all: {e}"))?;
    if out.len() > max_bytes {
        return Err(format!("larger than {} MB unzipped", max_bytes / 1_000_000));
    }
    Ok(out)
}

#[cfg(feature = "fetch")]
/// Publishes what a fetch got, and returns how many items it holds.
async fn take(node: &Node, f: &SourceFile, status: &mut Status, items: Vec<Item>) -> usize {
    let now = Node::now_ms();
    let mut counts = vec![0u32; f.layers.len()];
    for i in &items {
        counts[i.layer] += 1;
    }
    match f.shape {
        Shape::Live => {
            let life = (3 * f.every().expect("checked").as_millis() as i64).max(LEAST_LIFE_MS);
            let rules = f.rules().expect("checked");
            let mut now_live = std::collections::BTreeSet::new();
            for item in &items {
                // As its tier says (CRITICAL_DATA_PLAN.md step 4): an event to its end, fetched again or not; a
                // perishable report at least to its age; a hazard of another tier no longer than it is in force.
                let valid_to = item.hazard.as_ref().and_then(|h| h.valid_to.as_ref()).map(ms);
                let until = rules.item_until(now, life, valid_to, item.time_ms);
                if let Some(e) = live_entity(f, item, until) {
                    now_live.insert(e.entity_id.clone());
                    publish(node, e).await;
                }
            }
            // A hazard the feed no longer lists (a SIGMET cancelled) is withdrawn at once, not left to expire.
            if aviation::is_aviation(&f.format) {
                for gone in status.live.difference(&now_live) {
                    let e = Entity { entity_id: gone.clone(), is_live: false, ..Default::default() };
                    publish(node, e).await;
                }
            }
            status.live = now_live;
        }
        Shape::Reference => match store_snapshot(node, f, &items).await {
            Ok(parts) => status.parts = parts,
            Err(why) => {
                status.state = SourceState::Unreachable;
                status.error = why;
                return items.len();
            }
        },
    }
    status.state = SourceState::Ok;
    status.error.clear();
    status.fetched_ms = now;
    status.counts = counts;
    items.len()
}

#[cfg(feature = "fetch")]
/// A live item as the entity it is published as. Live items are points; anything else isn't published.
fn live_entity(f: &SourceFile, item: &Item, expires_ms: i64) -> Option<Entity> {
    let &[(lat, lon)] = item.coords.as_slice() else {
        return None;
    };
    Some(Entity {
        entity_id: item_entity_id(&f.id, &item.id),
        is_live: true,
        expiry_time: Some(timestamp(expires_ms)),
        ontology: Some(Ontology {
            template: Template::Feature as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: item.name.clone(),
            ..Default::default()
        }),
        location: Some(Location {
            position: Some(Position {
                lat_deg: lat,
                lon_deg: lon,
                alt_hae_m: 0.0,
            }),
            ..Default::default()
        }),
        feature: Some(Feature {
            source_id: source_entity_id(&f.id),
            layer_id: f.layers[item.layer].id.clone(),
            kind: item.kind.clone(),
            tags: tags(&item.tags),
            observed_time: item.time_ms.map(timestamp),
            magnitude: item.magnitude,
            hazard: item.hazard.clone(),
        }),
        ..Default::default()
    })
}

#[cfg(feature = "fetch")]
/// Keeps a reference source's items as objects, layer by layer, of at most `PART_BYTES` each, and returns each
/// layer's object ids in order.
async fn store_snapshot(
    node: &Node,
    f: &SourceFile,
    items: &[Item],
) -> Result<Vec<Vec<String>>, String> {
    let mut out = Vec::with_capacity(f.layers.len());
    for layer in 0..f.layers.len() {
        let mine: Vec<&Item> = items.iter().filter(|i| i.layer == layer).collect();
        out.push(store_layer(node, f, &mine).await?);
    }
    Ok(out)
}

#[cfg(feature = "fetch")]
async fn store_layer(node: &Node, f: &SourceFile, items: &[&Item]) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut set = FeatureSet {
        source_id: source_entity_id(&f.id),
        shapes: Vec::new(),
    };
    let mut size = 0;
    for item in items {
        let shape = shape_of(f, item);
        let len = shape.encoded_len() + 4;
        if size + len > PART_BYTES && !set.shapes.is_empty() {
            parts.push(
                node.put_object(&std::mem::take(&mut set).encode_to_vec(), FEATURES)
                    .await?,
            );
            set.source_id = source_entity_id(&f.id);
            size = 0;
        }
        size += len;
        set.shapes.push(shape);
    }
    if !set.shapes.is_empty() {
        parts.push(node.put_object(&set.encode_to_vec(), FEATURES).await?);
    }
    Ok(parts)
}

#[cfg(feature = "fetch")]
fn shape_of(f: &SourceFile, item: &Item) -> PbShape {
    let layer = &f.layers[item.layer];
    PbShape {
        id: item.id.clone(),
        layer_id: layer.id.clone(),
        name: item.name.clone(),
        kind: item.kind.clone(),
        style: style_of(layer.style) as i32,
        coords: encode_coords(&item.coords),
        tags: tags(&item.tags),
    }
}

/// Points as millionths of a degree, each the difference from the one before, the first from 0, 0.
pub fn encode_coords(coords: &[(f64, f64)]) -> Vec<i32> {
    let mut out = Vec::with_capacity(coords.len() * 2);
    let (mut plat, mut plon) = (0i64, 0i64);
    for &(lat, lon) in coords {
        let (la, lo) = ((lat * 1e6).round() as i64, (lon * 1e6).round() as i64);
        out.push((la - plat) as i32);
        out.push((lo - plon) as i32);
        (plat, plon) = (la, lo);
    }
    out
}

/// The other way.
pub fn decode_coords(coords: &[i32]) -> Vec<(f64, f64)> {
    let (mut la, mut lo) = (0i64, 0i64);
    coords
        .chunks_exact(2)
        .map(|p| {
            la += i64::from(p[0]);
            lo += i64::from(p[1]);
            (la as f64 / 1e6, lo as f64 / 1e6)
        })
        .collect()
}

#[cfg(feature = "fetch")]
fn style_of(s: Style) -> LayerStyle {
    match s {
        Style::Point => LayerStyle::Point,
        Style::Line => LayerStyle::Line,
        Style::Area => LayerStyle::Area,
    }
}

#[cfg(feature = "fetch")]
fn tags(t: &[(String, String)]) -> Vec<Tag> {
    t.iter()
        .map(|(k, v)| Tag {
            key: k.clone(),
            value: v.clone(),
        })
        .collect()
}

#[cfg(feature = "fetch")]
/// The source entity's component, as it stands.
fn source_of(f: &SourceFile, s: &Status) -> Source {
    Source {
        name: f.name.clone(),
        group: f.group.clone(),
        shape: match f.shape {
            Shape::Live => SourceShape::Live,
            Shape::Reference => SourceShape::Reference,
        } as i32,
        state: s.state as i32,
        error: s.error.clone(),
        fetched_time: (s.fetched_ms > 0).then(|| timestamp(s.fetched_ms)),
        item_count: s.counts.iter().sum(),
        licence: f.licence.clone(),
        attribution: f.attribution.clone(),
        role: SourceRole::Context as i32,
        layers: f
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| SourceLayer {
                id: l.id.clone(),
                name: l.name.clone(),
                style: style_of(l.style) as i32,
                count: s.counts.get(i).copied().unwrap_or(0),
                snapshot_parts: s.parts.get(i).cloned().unwrap_or_default(),
            })
            .collect(),
        every_s: f.every().map_or(0, |d| d.as_secs() as u32),
        format: f.format.clone(),
        url: f.url.clone(),
        key_env: f.key_env.clone(),
        onboard: f.onboard.clone(),
        critical: f.critical,
        ..tier::base(f.rules())
    }
}

/// Why an `onboard` list is wrong, if it is.
pub(crate) fn check_onboard(roles: &[String]) -> Result<(), String> {
    match roles.iter().find(|r| !matches!(r.as_str(), "asset" | "operator")) {
        Some(r) => Err(format!("onboard: {r:?} isn't a role; \"asset\" or \"operator\"")),
        None => Ok(()),
    }
}

pub(crate) fn entity_of(id: &str, source: Source) -> Entity {
    Entity {
        entity_id: source_entity_id(id),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology {
            template: Template::Source as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: source.name.clone(),
            ..Default::default()
        }),
        source: Some(source),
        ..Default::default()
    }
}

pub(crate) async fn publish(node: &Node, mut entity: Entity) {
    let id = entity.entity_id.clone();
    // A source's entity says who fetches it, and holds the lease for as long again (`lease`).
    if let Some(s) = entity.source.as_mut() {
        s.fetcher = node.node_id.clone();
        // A standby extends its lease only while its own fetches reach the internet (MESH_DATA_PLAN.md step 6):
        // without, it stands by as if it weren't one, and keeps the lease end it found, so the source reads cut off
        // from newer data since the last fetcher was heard.
        let reaches = lease::rank() == 0 || http::internet() == crate::pb::NodeInternet::Up;
        s.lease_until = if reaches {
            Some(timestamp(Node::now_ms() + lease::lease().as_millis() as i64))
        } else {
            let st = node.state.lock().await;
            st.store.get(&id).and_then(|e| e.source).and_then(|s| s.lease_until)
        };
        // Its rank, and on a standby when the store it replaced was last heard (MESH_DATA_PLAN.md step 6).
        s.fetch_rank = lease::rank();
        s.standby_since = lease::standby_since(&id.strip_prefix("src-").unwrap_or(&id).to_string()).filter(|&t| t > 0).map(timestamp);
    }
    let body = Request::PublishEntity(PublishEntity {
        entity: Some(entity),
    });
    if let Err(why) = node
        .apply_here(ClientRole::Workload, &owner(node), body)
        .await
    {
        tracing::debug!(id, why, "source entity not taken");
    }
}

pub(crate) fn ms(t: &Timestamp) -> i64 {
    t.seconds * 1_000 + i64::from(t.nanos) / 1_000_000
}

pub(crate) fn timestamp(ms: i64) -> Timestamp {
    Timestamp {
        seconds: ms.div_euclid(1000),
        nanos: (ms.rem_euclid(1000) * 1_000_000) as i32,
    }
}

#[cfg(all(test, feature = "fetch"))]
mod tests {
    use super::*;

    #[test]
    fn a_standby_gets_the_perishable_and_event_sources_only() {
        assert!(stands_by("name = \"GFS\"
tier = \"perishable\"
"));
        assert!(stands_by("tier=\"event\" # SIGMETs"));
        assert!(!stands_by("tier = \"static\""));
        assert!(!stands_by("tier = \"updated\""));
        assert!(!stands_by("name = \"no tier\""));
        let rights = standby_rights(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../sources")));
        assert!(rights.contains(&"data/wx-gfs".to_string()) && rights.contains(&"data/sigmet".to_string()));
        assert!(!rights.contains(&"data/terrain".to_string()) && !rights.contains(&"data/ourairports".to_string()));
    }

    fn peer(id: &str, role: &str, up: bool) -> crate::node::Event {
        crate::node::Event::Peer {
            node_id: id.into(),
            info: crate::node::PeerInfo { role: role.into(), up, via: String::new(), revoked: false, bridge_rejected: 0, link_class: 0 },
        }
    }

    #[test]
    fn items_go_again_only_when_a_peer_goes_from_down_to_up() {
        let mut up = HashMap::new();
        assert_eq!(came_up(&mut up, &peer("ops-2", "operator", true)), Some("operator".into()));
        // Up again (its route or a count changed): not a node coming up.
        assert_eq!(came_up(&mut up, &peer("ops-2", "operator", true)), None);
        assert_eq!(came_up(&mut up, &peer("ops-2", "operator", false)), None);
        assert_eq!(came_up(&mut up, &peer("ops-2", "operator", true)), Some("operator".into()));
        // Events missed: only the peers up now that weren't count, and a lag with nothing new sends nothing.
        let now: HashMap<String, String> =
            [("ops-2".into(), "operator".into()), ("asset-1".into(), "asset".into())].into();
        assert_eq!(resync(&mut up, now.clone()), vec!["asset".to_string()]);
        assert!(resync(&mut up, now).is_empty());
    }

    #[test]
    fn every_shipped_source_file_is_read() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sources");
        let mut n = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|x| x != "toml") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let read = if crate::weather::terrain::is_terrain(&text) {
                crate::weather::terrain::TerrainFile::parse(&text).map(|_| ())
            } else if crate::weather::is_grid(&text) {
                crate::weather::file::WeatherFile::parse(&text).map(|_| ())
            } else {
                SourceFile::parse(&text).map(|_| ())
            };
            assert!(read.is_ok(), "{}: {read:?}", path.display());
            n += 1;
        }
        assert!(n >= 17, "{n} files");
    }

    /// The tiers and limits CRITICAL_DATA_PLAN.md step 1 gives today's files.
    #[test]
    fn every_shipped_source_file_has_its_tier() {
        use tier::Tier;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sources");
        let rules = |id: &str| {
            let text = std::fs::read_to_string(dir.join(format!("{id}.toml"))).unwrap();
            if crate::weather::terrain::is_terrain(&text) {
                crate::weather::terrain::TerrainFile::parse(&text).unwrap().rules().unwrap()
            } else if crate::weather::is_grid(&text) {
                crate::weather::file::WeatherFile::parse(&text).unwrap().rules().unwrap()
            } else {
                SourceFile::parse(&text).unwrap().rules().unwrap()
            }
        };
        let h = |n: u64| Some(Duration::from_secs(n * 60));
        assert_eq!((rules("terrain").tier, rules("terrain").limit()), (Tier::Static, None));
        assert_eq!((rules("ourairports").tier, rules("ourairports").limit()), (Tier::Updated, h(30 * 24 * 60)));
        for id in ["sigmet", "us-sigmet", "g-airmet"] {
            assert_eq!((rules(id).tier, rules(id).limit()), (Tier::Event, None), "{id}");
        }
        for id in ["metar", "taf", "pirep"] {
            assert_eq!(rules(id).max_age, h(120), "{id}");
        }
        for id in ["radar-mrms", "radar-opera", "radar-hsaf", "tops-mrms", "lightning-glm", "lightning-mtg", "storm-cells"] {
            assert_eq!(rules(id).max_age, h(30), "{id}");
        }
        // Two runs past due, from the run's time.
        assert_eq!(rules("wx-gfs").max_age, h(16 * 60 + 30));
        assert_eq!(rules("wx-hrrr").max_age, h(3 * 60 + 20));
        assert_eq!(rules("wx-ecmwf").max_age, h(32 * 60));
    }

    #[test]
    fn a_gzip_answer_is_unzipped_and_capped() {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(
            &b"a,b
"
            .repeat(1000),
        )
        .unwrap();
        let zipped = gz.finish().unwrap();
        assert_eq!(unzip(&zipped, 1_000_000).unwrap().len(), 4000);
        assert!(unzip(&zipped, 100).unwrap_err().contains("larger"));
        assert_eq!(unzip(b"plain", 10).unwrap(), b"plain");
    }

    #[test]
    fn coordinates_survive_the_round_trip_to_a_millionth_of_a_degree() {
        let pts = vec![
            (31.606_9, -8.036_3),
            (31.607_0, -8.036_1),
            (-89.999_999, 179.999_999),
        ];
        let back = decode_coords(&encode_coords(&pts));
        for (a, b) in pts.iter().zip(&back) {
            assert!((a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6);
        }
        // Close points are small numbers, which is what makes a line cheap.
        assert!(encode_coords(&pts[..2])[2..].iter().all(|d| d.abs() < 1000));
    }
}
