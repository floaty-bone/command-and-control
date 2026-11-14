//! Editions on the mesh (CRITICAL_DATA_PLAN.md step 2): a source's edition signed by a node with the data right is
//! taken; one from a node without it, one changed after signing, and terrain squares with no edition at all are
//! refused whole, keeping what was held, and raised as an alert. Over time (step 4): the next edition is held beside
//! the one in force and takes over at its time; data past its tier's age is said once, and cleared when fresh.

use std::sync::Arc;
use std::time::Duration;

use c2_node::editions;
use c2_node::mesh::{Mesh, MeshConfig};
use c2_node::node::Node;
use c2_node::pb::ClientRole::Workload;
use c2_node::pb::client_message::Body;
use c2_node::pb::{Edition, Entity, Ontology, PublishEntity, SignedEdition, Source, Template, TerrainSet, WeatherTile};
use c2_node::pki::{self, Ca, Identity};
use ed25519_dalek::SigningKey;
use prost::Message as _;

fn ca() -> Ca {
    Ca::new(SigningKey::from_bytes(&[11; 32]))
}

fn identity(id: &str, role: &str, rights: &[&str]) -> Identity {
    let ca = ca();
    let mut i = ca.identity(id, role, "test");
    let rights: Vec<String> = rights.iter().map(|r| r.to_string()).collect();
    i.certificate = ca.issue_with(id, role, "test", &i.key.verifying_key(), &rights);
    i
}

async fn node(identity: Identity, port: u16, connect: &[u16]) -> (Arc<Node>, Arc<Mesh>) {
    let node = Node::new(&identity.certificate_node());
    let config = MeshConfig {
        group: "test".into(),
        identity,
        listen: vec![format!("tcp/127.0.0.1:{port}")],
        connect: connect.iter().map(|p| format!("tcp/127.0.0.1:{p}")).collect(),
    };
    let mesh = Mesh::start(node.clone(), config).await.unwrap();
    (node, mesh)
}

trait NodeId {
    fn certificate_node(&self) -> String;
}
impl NodeId for Identity {
    fn certificate_node(&self) -> String {
        c2_node::pb::NodeCertificate::decode(&self.certificate.certificate[..]).unwrap().node_id
    }
}

async fn eventually<F: AsyncFn() -> bool>(secs: u64, check: F) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    while tokio::time::Instant::now() < deadline {
        if check().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

/// The terrain source entity with one square, carrying these editions.
fn terrain(editions: Vec<SignedEdition>) -> Entity {
    Entity {
        entity_id: "src-terrain".into(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology { template: Template::Source as i32, ..Default::default() }),
        source: Some(Source {
            name: "Terrain heights".into(),
            terrain: Some(TerrainSet {
                tiles: vec![WeatherTile { lat0: 31.0, lon0: -8.0, size_deg: 0.25, object_id: "a".repeat(64), ..Default::default() }],
                ..Default::default()
            }),
            editions,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn edition(revision: u32) -> Edition {
    Edition { source_id: "src-terrain".into(), version: "GLO-30 · EGM96 v1".into(), revision, ..Default::default() }
}

async fn publish(node: &Node, e: Entity) {
    let owner = format!("{}/sources", node.node_id);
    node.apply_here(Workload, &owner, Body::PublishEntity(PublishEntity { entity: Some(e) })).await.unwrap();
}

/// The revision of src-terrain's edition `node` holds, if any.
async fn held_revision(node: &Node) -> Option<u32> {
    let e = node.state.lock().await.store.get("src-terrain")?;
    editions::current(&e.source?.editions).map(|e| e.revision)
}

async fn alerted(node: &Node) -> Option<String> {
    // Raised and not cleared.
    node.state.lock().await.alerts.get("edition-src-terrain").filter(|a| a.cleared_time.is_none()).map(|a| a.detail.clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_edition_signed_with_the_data_right_is_taken() {
    let gw_id = identity("gw", "gateway", &[pki::DATA]);
    let (ops, _m1) = node(identity("ops", "operator", &[]), 17701, &[]).await;
    let (gw, _m2) = node(gw_id.clone(), 17702, &[17701]).await;
    let drone_id = identity("drone", "asset", &[]);
    let (drone, _m3) = node(drone_id.clone(), 17703, &[17701]).await;

    // A real one: gw holds the right.
    publish(&gw, terrain(vec![editions::sign(&gw_id, "gw", edition(1))])).await;
    assert!(eventually(15, async || held_revision(&ops).await == Some(1)).await, "gw's edition reaches ops");
    // What a route planned on ops now records it was planned on.
    let used = editions::used(&ops).await;
    assert_eq!(used.len(), 1);
    assert_eq!((used[0].source_id.as_str(), used[0].version.as_str(), used[0].revision, used[0].made_by.as_str()), ("src-terrain", "GLO-30 · EGM96 v1", 1, "gw"));

    // A drone of the group signs terrain of its own: refused, said, and gw's is kept.
    publish(&drone, terrain(vec![editions::sign(&drone_id, "drone", edition(9))])).await;
    assert!(eventually(15, async || alerted(&ops).await.is_some_and(|d| d.contains("data right"))).await, "the drone's edition is said");
    assert_eq!(held_revision(&ops).await, Some(1));

    // Squares with no edition at all, even from gw: refused too. (From the drone they are refused sooner, for want
    // of the right: a_source_is_taken_only_from_a_node_with_the_right_for_it.)
    publish(&gw, terrain(Vec::new())).await;
    assert!(eventually(15, async || alerted(&ops).await.is_some_and(|d| d.contains("without a signed edition"))).await);
    assert_eq!(held_revision(&ops).await, Some(1));

    // gw's own edition with a byte changed after signing (the revision raised by hand): refused.
    let mut forged = editions::sign(&gw_id, "gw", edition(2));
    let mut e = Edition::decode(&forged.edition[..]).unwrap();
    e.revision = 7;
    forged.edition = e.encode_to_vec();
    publish(&gw, terrain(vec![forged])).await;
    assert!(eventually(15, async || alerted(&ops).await.is_some_and(|d| d.contains("not as gw signed it"))).await);
    assert_eq!(held_revision(&ops).await, Some(1));

    // The next real revision is taken, and the alert goes.
    publish(&gw, terrain(vec![editions::sign(&gw_id, "gw", edition(3))])).await;
    assert!(eventually(15, async || held_revision(&ops).await == Some(3)).await, "gw's next edition is taken");
    assert!(eventually(5, async || alerted(&ops).await.is_none()).await, "the alert is cleared");
}

/// A weather source's entity, as a fetcher publishes it: no edition (perishable), just its run.
fn weather(id: &str, editions: Vec<SignedEdition>) -> Entity {
    Entity {
        entity_id: format!("src-{id}"),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology { template: Template::Source as i32, ..Default::default() }),
        source: Some(Source { name: "GFS 0.25° (NOAA)".into(), editions, ..Default::default() }),
        ..Default::default()
    }
}

/// DATA_STRATEGY.md 4.3: every source, weather included, comes only from a node with the right for it; a right for
/// one source covers that source only; an edition vouches only for the source it names.
#[tokio::test(flavor = "multi_thread")]
async fn a_source_is_taken_only_from_a_node_with_the_right_for_it() {
    let (ops, _m1) = node(identity("ops", "operator", &[]), 17707, &[]).await;
    let (drone, _m2) = node(identity("drone", "asset", &[]), 17708, &[17707]).await;
    let wx_id = identity("wx", "gateway", &["data/wx-gfs"]);
    let (wx, _m3) = node(wx_id.clone(), 17709, &[17707]).await;
    let held = async |id: &str| ops.state.lock().await.store.get(id).is_some();
    let said = async |id: &str| ops.state.lock().await.alerts.get(&format!("edition-{id}")).filter(|a| a.cleared_time.is_none()).map(|a| (a.rule.clone(), a.detail.clone()));

    // A drone (hijacked, say) publishes weather: refused and said, as `Source refused`.
    publish(&drone, weather("wx-gfs", Vec::new())).await;
    assert!(
        eventually(15, async || said("src-wx-gfs").await.is_some_and(|(r, d)| r == "Source refused" && d.contains("without the data right for wx-gfs"))).await,
        "the drone's weather is refused: {:?}",
        said("src-wx-gfs").await
    );
    assert!(!held("src-wx-gfs").await);

    // The weather fetcher, holding data/wx-gfs: taken, and the alert goes.
    publish(&wx, weather("wx-gfs", Vec::new())).await;
    assert!(eventually(15, async || held("src-wx-gfs").await).await, "wx's weather is taken");
    assert!(eventually(5, async || said("src-wx-gfs").await.is_none()).await, "the alert is cleared");

    // The same fetcher can't publish terrain, even signed by itself.
    publish(&wx, terrain(vec![editions::sign(&wx_id, "wx", edition(1))])).await;
    assert!(eventually(15, async || said("src-terrain").await.is_some_and(|(r, _)| r == "Source refused")).await);
    assert!(!held("src-terrain").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edition_vouches_only_for_the_source_it_names() {
    let gw_id = identity("gw", "gateway", &[pki::DATA]);
    let (ops, _m1) = node(identity("ops", "operator", &[]), 17710, &[]).await;
    let (gw, _m2) = node(gw_id.clone(), 17713, &[17710]).await;
    // A good terrain edition put inside another source's record.
    publish(&gw, weather("wx-gfs", vec![editions::sign(&gw_id, "gw", edition(1))])).await;
    let said = async || ops.state.lock().await.alerts.get("edition-src-wx-gfs").map(|a| a.detail.clone());
    assert!(eventually(15, async || said().await.is_some_and(|d| d.contains("an edition of src-terrain in src-wx-gfs"))).await, "{:?}", said().await);
    assert!(ops.state.lock().await.store.get("src-wx-gfs").is_none());
}

/// MESH_DATA_PLAN.md step 1: an order's route is ready when every square of a critical source within the corridor
/// is held here, by the edition in force; a square the edition holds as known empty (sea) counts as held.
#[tokio::test(flavor = "multi_thread")]
async fn a_route_is_ready_only_when_its_critical_squares_are_held_here() {
    use c2_node::onboard::squares;
    use c2_node::pb::{SheetList, SheetPart};
    use c2_node::readiness::{corridor, of_route};
    let gw_id = identity("gw", "gateway", &[pki::DATA]);
    let (gw, _m) = node(gw_id.clone(), 17714, &[]).await;
    let route = [(31.1, -7.95), (31.1, -7.85)];
    let need = squares(&corridor(&route), 0.25, 100);
    assert!(need.len() >= 2, "{need:?}");
    // Every square but the last is a real object; the last is known empty, as all sea.
    let mut parts = Vec::new();
    for (k, &(lat0, lon0)) in need.iter().enumerate() {
        let id = if k + 1 == need.len() { String::new() } else { gw.put_object(format!("square {k}").as_bytes(), c2_node::weather::terrain::TERRAIN_TILE).await.unwrap() };
        parts.push(SheetPart { lat0, lon0, size_deg: 0.25, object_id: id });
    }
    let list = SheetList { parts: parts.clone() };
    let sheet = gw.put_object(&list.encode_to_vec(), editions::EDITION_SHEET).await.unwrap();
    let e = Edition { sheets: vec![editions::sheet((30.0, -10.0), &list, sheet)], ..edition(1) };
    let mut source = terrain(vec![editions::sign(&gw_id, "gw", e)]);
    let s = source.source.as_mut().unwrap();
    s.critical = true;
    s.onboard = vec!["asset".into(), "operator".into()];
    publish(&gw, source).await;

    // Nothing pinned: short by every real square.
    let r = of_route(&gw, &route).await;
    assert!(!r.ready());
    let l = &r.lines[0];
    assert_eq!((l.held, l.wanted), (1, need.len() as u32), "only the known-empty one counts: {r:?}");
    assert!(r.short().starts_with("Terrain heights 1 of"), "{}", r.short());
    // All but one pinned: still short, by one.
    for p in &parts[1..parts.len() - 1] {
        gw.state.lock().await.db.pin(&p.object_id, "src-terrain", 10).unwrap();
    }
    let r = of_route(&gw, &route).await;
    assert_eq!(r.lines[0].held, need.len() as u32 - 1);
    assert!(!r.ready());
    // The last real one: ready.
    gw.state.lock().await.db.pin(&parts[0].object_id, "src-terrain", 10).unwrap();
    let r = of_route(&gw, &route).await;
    assert!(r.ready(), "{r:?}");
    // A route the edition doesn't cover at all: short, wanted all, held none.
    let far = of_route(&gw, &[(40.1, 44.1), (40.1, 44.2)]).await;
    assert!(!far.ready() && far.lines[0].held == 0);
}

/// One square in its own sheet, stored on `node`: the edition naming it, and the square's id.
async fn one_square(node: &Node, version: &str, effective_from_ms: Option<i64>, bytes: &[u8]) -> (Edition, String) {
    use c2_node::pb::{SheetList, SheetPart};
    let square = node.put_object(bytes, c2_node::weather::terrain::TERRAIN_TILE).await.unwrap();
    let list = SheetList { parts: vec![SheetPart { lat0: 31.0, lon0: -8.0, size_deg: 0.25, object_id: square.clone() }] };
    let sheet = node.put_object(&list.encode_to_vec(), editions::EDITION_SHEET).await.unwrap();
    let e = Edition {
        version: version.into(),
        made_time: Some(c2_node::tasks::timestamp(Node::now_ms())),
        effective_from: effective_from_ms.map(c2_node::tasks::timestamp),
        sheets: vec![editions::sheet((30.0, -10.0), &list, sheet)],
        ..edition(1)
    };
    (e, square)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_edition_takes_over_at_its_time() {
    let gw_id = identity("gw", "gateway", &[pki::DATA]);
    let (ops, _m1) = node(identity("ops", "operator", &[]), 17704, &[]).await;
    let (gw, _m2) = node(gw_id.clone(), 17705, &[17704]).await;
    let (v1, old) = one_square(&gw, "GLO-30 · EGM96 v1", None, b"the ground as v1 has it").await;
    let at = Node::now_ms() + 4_000;
    let (v2, new) = one_square(&gw, "GLO-30 · EGM96 v2", Some(at), b"the ground as v2 has it").await;
    publish(&gw, terrain(vec![editions::sign(&gw_id, "gw", v2), editions::sign(&gw_id, "gw", v1)])).await;
    assert!(eventually(15, async || ops.state.lock().await.store.get("src-terrain").is_some()).await);
    let used = async || {
        let s = ops.state.lock().await.store.get("src-terrain").unwrap().source.unwrap();
        editions::named_tiles(&ops, "src-terrain", &s).await.into_iter().map(|t| t.object_id).collect::<Vec<_>>()
    };
    // Held beside, unused before its time.
    assert!(Node::now_ms() < at);
    assert_eq!(used().await, [old.clone()]);
    // Switched at it.
    assert!(eventually(10, async || used().await == [new.clone()]).await, "v2 takes over at its time");
    assert!(Node::now_ms() >= at);
}

#[tokio::test(flavor = "multi_thread")]
async fn data_past_its_age_is_said_once_and_cleared_when_fresh() {
    let (ops, _m) = node(identity("ops", "operator", &[]), 17706, &[]).await;
    let now = Node::now_ms();
    let gfs = |run_ms: i64| Source {
        name: "GFS".into(),
        tier: c2_node::pb::SourceTier::Perishable as i32,
        max_age_s: 12 * 3600,
        weather: Some(c2_node::pb::WeatherRun { model: "GFS".into(), run_time: Some(c2_node::tasks::timestamp(run_ms)), ..Default::default() }),
        ..Default::default()
    };
    let alert = async || ops.state.lock().await.alerts.get("old-ops-src-wx-gfs").cloned();
    // Fourteen hours old: said.
    c2_node::onboard::say_old(&ops, &[("src-wx-gfs".into(), gfs(now - 14 * 3_600_000))], now).await;
    let a = alert().await.expect("said");
    assert_eq!(a.detail, "ops: GFS 14 h old");
    assert!(a.cleared_time.is_none());
    // Said once: the next look doesn't raise it again.
    let raised = a.raised_time.clone();
    c2_node::onboard::say_old(&ops, &[("src-wx-gfs".into(), gfs(now - 15 * 3_600_000))], now + 1_000).await;
    assert_eq!(alert().await.unwrap().raised_time, raised);
    // A new run: cleared.
    c2_node::onboard::say_old(&ops, &[("src-wx-gfs".into(), gfs(now - 3_600_000))], now).await;
    assert!(alert().await.unwrap().cleared_time.is_some());
    // Static data never is.
    let terrain = Source { name: "Terrain".into(), tier: c2_node::pb::SourceTier::Static as i32, fetched_time: Some(c2_node::tasks::timestamp(1)), ..Default::default() };
    c2_node::onboard::say_old(&ops, &[("src-terrain".into(), terrain)], now).await;
    assert!(ops.state.lock().await.alerts.get("old-ops-src-terrain").is_none());
}
