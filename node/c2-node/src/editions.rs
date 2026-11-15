//! Editions (CRITICAL_DATA_PLAN.md step 2): data of the static, cycled and updated tiers as a known edition, signed
//! by the node that made it, so every node can check it from any holder at any time.
//!
//! The chain: the signature covers the encoded `Edition`, which names each 5° sheet by its object id (its hash), and
//! each sheet names each part (a terrain square) by its object id. One signature vouches for every byte. Only a
//! certificate of the group carrying the `data` right (`pki::DATA`), unexpired and not revoked, may sign one: a
//! compromised drone can't forge terrain.

use std::collections::BTreeMap;

use ed25519_dalek::{Signature, Signer, VerifyingKey};
use prost::Message as _;

use crate::pb::{Edition, NodeCertificate, Sheet, SheetList, SheetPart, SignedEdition};
use crate::pki::{self, Identity};

/// A sheet's content type: an encoded `SheetList`.
pub const EDITION_SHEET: &str = "application/x-c2-edition-sheet";
/// A sheet's side, degrees.
pub const SHEET_DEG: f64 = 5.0;

/// Signs an edition as this node: `made_by` is set to it.
pub fn sign(identity: &Identity, node_id: &str, mut edition: Edition) -> SignedEdition {
    edition.made_by = node_id.to_string();
    let bytes = edition.encode_to_vec();
    let signature = identity.key.sign(&bytes).to_bytes().to_vec();
    SignedEdition { edition: bytes, signature, certificate: Some(identity.certificate.clone()) }
}

/// Whether this node's certificate lets it sign editions of this source (`terrain`).
pub fn may_sign(identity: &Identity, source_id: &str) -> bool {
    NodeCertificate::decode(&identity.certificate.certificate[..]).is_ok_and(|c| pki::may_publish(&c.rights, source_id))
}

/// Checks a signed edition: its certificate from the group's CA, for the group, unexpired, not revoked and carrying
/// the `data` right; its signature by that certificate's key over exactly its bytes; and that it names its signer as
/// its maker. Returns the edition.
pub fn check(
    signed: &SignedEdition,
    ca: &VerifyingKey,
    group: &str,
    revoked: impl Fn(&str) -> bool,
) -> Result<Edition, String> {
    let cert = signed.certificate.as_ref().ok_or("no certificate")?;
    // Who it says it is, read first, then checked against the CA.
    let claimed = NodeCertificate::decode(&cert.certificate[..]).map_err(|_| "a malformed certificate")?;
    let cert = pki::verify(ca, cert, &claimed.node_id, group).map_err(|why| format!("its certificate: {why}"))?;
    if revoked(&cert.node_id) {
        return Err(format!("signed by {}, which is revoked", cert.node_id));
    }
    let key = pki::public_key(&cert)?;
    let signature = Signature::from_slice(&signed.signature).map_err(|_| "a malformed signature")?;
    key.verify_strict(&signed.edition, &signature)
        .map_err(|_| format!("not as {} signed it", cert.node_id))?;
    let edition = Edition::decode(&signed.edition[..]).map_err(|_| "a malformed edition")?;
    // The right for the very source it is an edition of: `data`, or `data/<that source>`.
    let source = edition.source_id.strip_prefix("src-").unwrap_or(&edition.source_id);
    if !pki::may_publish(&cert.rights, source) {
        return Err(format!("signed by {}, which hasn't the data right for {source}", cert.node_id));
    }
    if edition.made_by != cert.node_id {
        return Err(format!("says it was made by {} but {} signed it", edition.made_by, cert.node_id));
    }
    Ok(edition)
}

/// Read without checking: for an edition already checked when it was taken.
pub fn read(signed: &SignedEdition) -> Option<Edition> {
    Edition::decode(&signed.edition[..]).ok()
}

/// Whether `a` replaces `b`: of the same version, a higher revision; of another, the later made.
pub fn replaces(a: &Edition, b: &Edition) -> bool {
    let made = |e: &Edition| e.made_time.as_ref().map_or(0, crate::sources::ms);
    if a.version == b.version && a.made_by == b.made_by {
        a.revision > b.revision
    } else {
        made(a) > made(b)
    }
}

/// A source's editions as kept on receipt (MESH_DATA_PLAN.md step 6): those held and those that came, the newest
/// revision of each version from each maker (a maker's revisions only add squares), so a second maker's entity no
/// longer drops the first's editions, and a revision stays once its maker lists only a newer one. Each was checked.
pub fn merge(held: &[SignedEdition], came: &[SignedEdition]) -> Vec<SignedEdition> {
    let mut best: BTreeMap<(String, String), (u32, SignedEdition)> = BTreeMap::new();
    for signed in came.iter().chain(held) {
        let Some(e) = read(signed) else { continue };
        let key = (e.version.clone(), e.made_by.clone());
        if best.get(&key).is_none_or(|(r, _)| e.revision > *r) {
            best.insert(key, (e.revision, signed.clone()));
        }
    }
    best.into_values().map(|(_, s)| s).collect()
}

/// A source's editions read as one per version (MESH_DATA_PLAN.md step 6): every maker's of that version together,
/// named by its newest (the highest revision, then the latest made), its sheets after the newest's in turn, each once,
/// each saying its maker. A square is the same bytes whoever made it, so a reader takes it from the first sheet naming
/// it (`parts`).
pub fn unions(editions: &[SignedEdition]) -> Vec<Edition> {
    let mut by: BTreeMap<String, Vec<Edition>> = BTreeMap::new();
    for e in editions.iter().filter_map(read) {
        by.entry(e.version.clone()).or_default().push(e);
    }
    by.into_values().filter_map(union).collect()
}

fn union(mut of: Vec<Edition>) -> Option<Edition> {
    let made = |e: &Edition| e.made_time.as_ref().map_or(0, crate::sources::ms);
    of.sort_by(|a, b| b.revision.cmp(&a.revision).then(made(b).cmp(&made(a))).then(a.made_by.cmp(&b.made_by)));
    let mut out = of.first()?.clone();
    out.sheets.clear();
    for e in &of {
        add_sheets(&mut out, e);
    }
    Some(out)
}

/// Adds an edition's sheets not yet in `to`, each saying its maker.
fn add_sheets(to: &mut Edition, e: &Edition) {
    for sheet in &e.sheets {
        if !to.sheets.iter().any(|s| s.object_id == sheet.object_id) {
            let made_by = if sheet.made_by.is_empty() { e.made_by.clone() } else { sheet.made_by.clone() };
            to.sheets.push(Sheet { made_by, ..sheet.clone() });
        }
    }
}

/// The union with the edition this node had in force folded in, when of one version: its sheets stay named while
/// a newer revision's arrive, so nothing held is let go meanwhile (MESH_DATA_PLAN.md steps 3, 6).
pub fn fold(mut union: Edition, kept: Option<&Edition>) -> Edition {
    if let Some(k) = kept.filter(|k| k.version == union.version) {
        add_sheets(&mut union, k);
    }
    union
}

/// The edition of each versioned source this node holds now, as a plan records it read them.
pub async fn used(node: &crate::node::Node) -> Vec<crate::pb::DataUsed> {
    let st = node.state.lock().await;
    let mut out: Vec<crate::pb::DataUsed> = st
        .store
        .all_published()
        .filter_map(|(_, e)| {
            let current = current(&e.source.as_ref()?.editions)?;
            Some(crate::pb::DataUsed {
                source_id: e.entity_id.clone(),
                version: current.version,
                revision: current.revision,
                made_by: current.made_by,
            })
        })
        .collect();
    out.sort_by(|a, b| a.source_id.cmp(&b.source_id));
    out.dedup_by(|a, b| a.source_id == b.source_id);
    out
}

/// The newest edition a source carries, effective or not: the one no other replaces. They were checked when taken.
pub fn current(editions: &[SignedEdition]) -> Option<Edition> {
    let all: Vec<Edition> = unions(editions);
    all.iter().find(|e| !all.iter().any(|o| replaces(o, e))).cloned()
}

/// Whether an edition has taken effect at `now_ms` (unset: as soon as held).
pub fn effective(e: &Edition, now_ms: i64) -> bool {
    e.effective_from.as_ref().is_none_or(|t| crate::sources::ms(t) <= now_ms)
}

/// Whether an edition is past its effective end (a cycled source's): still used, out of date.
pub fn expired(e: &Edition, now_ms: i64) -> bool {
    e.effective_until.as_ref().is_some_and(|t| crate::sources::ms(t) <= now_ms)
}

/// Newest first, as `replaces` orders them.
fn newest_first(editions: &[SignedEdition]) -> Vec<Edition> {
    newest_first_of(unions(editions))
}

/// Unions newest first, as `replaces` orders them.
pub fn newest_first_of(mut all: Vec<Edition>) -> Vec<Edition> {
    all.sort_by(|a, b| if replaces(a, b) { std::cmp::Ordering::Less } else if replaces(b, a) { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Equal });
    all
}

/// The edition in force on this node (CRITICAL_DATA_PLAN.md step 4): the newest that has taken effect and that the
/// node holds whole for its reach (`whole`); while none newer is whole, the one before it stays in force. With none
/// whole, the newest in effect. None before any takes effect.
pub fn in_force(editions: &[SignedEdition], now_ms: i64, whole: impl Fn(&Edition) -> bool) -> Option<Edition> {
    let live: Vec<Edition> = newest_first(editions).into_iter().filter(|e| effective(e, now_ms)).collect();
    live.iter().find(|e| whole(e)).or(live.first()).cloned()
}

/// The edition coming after the one in force: newer, and either not yet in effect or not yet whole here.
pub fn next(editions: &[SignedEdition], in_force: Option<&Edition>) -> Option<Edition> {
    let all = newest_first(editions);
    let newest = all.first()?;
    match in_force {
        // One union per version: the version in force has nothing after it (MESH_DATA_PLAN.md step 6).
        Some(f) if f.version == newest.version => None,
        _ => Some(newest.clone()),
    }
}

/// How long a sheet is waited for when it isn't held.
const SHEET_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// A sheet's list of parts: decoded once, from this node's copy or any holder's (its id is its hash).
pub async fn sheet_list(node: &crate::node::Node, id: &str) -> Option<std::sync::Arc<SheetList>> {
    if let Some(hit) = node.sheets.lock().expect("sheets").get(id) {
        return Some(hit.clone());
    }
    // A sheet is small and names what everything else is judged by, so it is waited for longer than a read on demand
    // (MESH_DATA_PLAN.md step 2): behind a square's pieces on a slow link it still comes in seconds.
    // Waited for here up to SHEET_WAIT; the load itself carries on, so what came isn't lost and the next pass has it.
    let (_, bytes) = match node.mesh.get() {
        Some(mesh) => {
            let (node, id) = (mesh.node().clone(), id.to_string());
            let load = tokio::spawn(async move { node.load(&id).await });
            tokio::time::timeout(SHEET_WAIT, load).await.ok()?.ok()??
        }
        // No mesh (the planner process, PLANNER_PROCESS_PLAN.md): what is held, or nothing.
        None => node.local_object(id).await?,
    };
    let list = std::sync::Arc::new(SheetList::decode(&bytes[..]).ok()?);
    node.sheets.lock().expect("sheets").insert(id.to_string(), list.clone());
    Some(list)
}

/// Every part an edition's sheets name, its sheets fetched by their hashes; and whether every sheet was had. An edition
/// with a sheet not yet had can't be judged whole: its parts are only partly known.
///
/// Of a union (MESH_DATA_PLAN.md step 6) each square once, from the first sheet naming it; one named under another
/// object id by a later sheet is refused, and raised as different data from two makers.
pub async fn parts(node: &crate::node::Node, edition: &Edition) -> (Vec<SheetPart>, bool) {
    let mut out = Vec::new();
    let mut seen: std::collections::HashMap<(i64, i64, i64), (usize, &str)> = std::collections::HashMap::new();
    let mut differ = None;
    let mut all = true;
    for sheet in &edition.sheets {
        let Some(list) = sheet_list(node, &sheet.object_id).await else {
            all = false;
            continue;
        };
        for p in list.parts.iter().filter(|p| !p.object_id.is_empty()) {
            match seen.get(&square_key(p)) {
                None => {
                    seen.insert(square_key(p), (out.len(), sheet.made_by.as_str()));
                    out.push(p.clone());
                }
                Some(&(i, by)) if out[i].object_id != p.object_id && differ.is_none() => {
                    differ = Some((by.to_string(), sheet.made_by.clone(), p.lat0, p.lon0));
                }
                Some(_) => {}
            }
        }
    }
    say_different(node, edition, differ).await;
    (out, all)
}

/// A square's key: its corner and side, to a ten-thousandth of a degree.
fn square_key(p: &SheetPart) -> (i64, i64, i64) {
    ((p.lat0 * 1e4).round() as i64, (p.lon0 * 1e4).round() as i64, (p.size_deg * 1e4).round() as i64)
}

/// Raises, once per source, that two makers made different data under one version (MESH_DATA_PLAN.md step 6): the
/// square held first stays in use, the other is refused. Cleared once a reading finds them alike again.
async fn say_different(node: &crate::node::Node, edition: &Edition, differ: Option<(String, String, f64, f64)>) {
    // By version: reading another version's union, alike, doesn't clear it.
    let id = format!("different-{}-{}", edition.source_id, edition.version);
    match differ {
        Some((a, b, lat, lon)) => {
            if !node.said_different.lock().expect("said different").insert(id.clone()) {
                return;
            }
            let name = {
                let st = node.state.lock().await;
                st.store.get(&edition.source_id).and_then(|e| e.source).map(|s| s.name).filter(|n| !n.is_empty())
            }
            .unwrap_or_else(|| edition.source_id.clone());
            let who = if a == b || b.is_empty() { a.clone() } else { format!("{a} and {b}") };
            tracing::warn!(source = edition.source_id, version = edition.version, who, lat, lon, "two makers made different data");
            node.raise_alert(crate::pb::Alert {
                alert_id: id,
                level: crate::pb::AlertLevel::Warning as i32,
                subject_id: edition.source_id.clone(),
                subject_name: name.clone(),
                rule: "Different data".into(),
                detail: format!("{name} {}: {who} made different squares ({lat}, {lon}); the one held first is used, the other refused", edition.version),
                raised_time: Some(crate::sources::timestamp(crate::node::Node::now_ms())),
                ..Default::default()
            })
            .await;
        }
        None => {
            if node.said_different.lock().expect("said different").remove(&id) {
                node.clear_raised_alert(&id).await;
            }
        }
    }
}

/// The edition in force on this node for a source: as its on-board pass chose it (whole for its reach), or, before
/// one has, the newest in effect.
pub fn in_force_here(node: &crate::node::Node, source_id: &str, source: &crate::pb::Source) -> Option<Edition> {
    let chosen = node.in_force.lock().expect("in force").get(source_id).cloned();
    if let Some(c) = chosen {
        // As this node's on-board pass chose it: of its version, the union listed now with what it had folded in
        // (MESH_DATA_PLAN.md step 6); of an older version, as it kept it (item 19's rule, step 3).
        return Some(match unions(&source.editions).into_iter().find(|e| e.version == c.version) {
            Some(u) => fold(u, Some(&c)),
            None => c,
        });
    }
    in_force(&source.editions, crate::node::Node::now_ms(), |_| true)
}

/// A terrain source's squares as the edition in force names them (CRITICAL_DATA_PLAN.md steps 3, 4): the only ones
/// any reader uses. A square no held sheet names is not held, whatever the source lists; a source with no edition in
/// force has none.
pub async fn named_tiles(node: &crate::node::Node, source_id: &str, source: &crate::pb::Source) -> Vec<crate::pb::WeatherTile> {
    if source.terrain.is_none() {
        return Vec::new();
    }
    let Some(edition) = in_force_here(node, source_id, source) else { return Vec::new() };
    parts(node, &edition)
        .await
        .0
        .into_iter()
        .map(|p| crate::pb::WeatherTile { lat0: p.lat0, lon0: p.lon0, size_deg: p.size_deg, object_id: p.object_id, ..Default::default() })
        .collect()
}

/// The 5° sheet a part falls in, by its south-west corner.
pub fn sheet_of(lat: f64, lon: f64) -> (f64, f64) {
    ((lat / SHEET_DEG).floor() * SHEET_DEG, (lon / SHEET_DEG).floor() * SHEET_DEG)
}

/// Parts cut into sheets, each sorted by corner so the same parts make the same sheet (and the same object id).
pub fn sheets(parts: impl IntoIterator<Item = SheetPart>) -> Vec<((f64, f64), SheetList)> {
    let mut by: BTreeMap<(i64, i64), (f64, f64, Vec<SheetPart>)> = BTreeMap::new();
    for p in parts {
        let (la, lo) = sheet_of(p.lat0 + 1e-9, p.lon0 + 1e-9);
        by.entry(((la * 1e4).round() as i64, (lo * 1e4).round() as i64)).or_insert((la, lo, Vec::new())).2.push(p);
    }
    by.into_values()
        .map(|(la, lo, mut parts)| {
            parts.sort_by(|a, b| a.lat0.total_cmp(&b.lat0).then(a.lon0.total_cmp(&b.lon0)));
            ((la, lo), SheetList { parts })
        })
        .collect()
}

/// A sheet as an edition lists it, once its list is stored under `object_id`.
pub fn sheet((lat0, lon0): (f64, f64), list: &SheetList, object_id: String) -> Sheet {
    Sheet { lat0, lon0, object_id, parts: list.parts.len() as u32, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    fn ca() -> pki::Ca {
        pki::Ca::new(SigningKey::from_bytes(&[9; 32]))
    }

    /// A node of the test group with these rights.
    fn node(ca: &pki::Ca, id: &str, rights: &[&str]) -> Identity {
        let mut i = ca.identity(id, "gateway", "test");
        let rights: Vec<String> = rights.iter().map(|r| r.to_string()).collect();
        i.certificate = ca.issue_with(id, "gateway", "test", &i.key.verifying_key(), &rights);
        i
    }

    fn edition(revision: u32) -> Edition {
        Edition { source_id: "src-terrain".into(), version: "GLO-30 · EGM96 v1".into(), revision, ..Default::default() }
    }

    #[test]
    fn an_edition_checks_out_only_from_a_signer_with_the_data_right() {
        let ca = ca();
        let none = |_: &str| false;
        let gw = node(&ca, "gw-1", &[pki::DATA]);
        assert!(may_sign(&gw, "terrain"));
        let signed = sign(&gw, "gw-1", edition(3));
        let e = check(&signed, &ca.public(), "test", none).unwrap();
        assert_eq!((e.revision, e.made_by.as_str()), (3, "gw-1"));
        // A drone of the same group, without the right: refused.
        let drone = node(&ca, "asset-1", &[]);
        assert!(!may_sign(&drone, "terrain"));
        let why = check(&sign(&drone, "asset-1", edition(4)), &ca.public(), "test", none).unwrap_err();
        assert!(why.contains("data right"), "{why}");
        // Revoked: refused.
        let why = check(&signed, &ca.public(), "test", |n| n == "gw-1").unwrap_err();
        assert!(why.contains("revoked"), "{why}");
        // Another group's CA, or another group.
        assert!(check(&signed, &pki::Ca::new(SigningKey::from_bytes(&[1; 32])).public(), "test", none).is_err());
        assert!(check(&signed, &ca.public(), "other", none).is_err());
    }

    #[test]
    fn a_right_for_one_source_signs_that_source_only() {
        let ca = ca();
        let none = |_: &str| false;
        let terrain = node(&ca, "store-1", &["data/terrain"]);
        assert!(may_sign(&terrain, "terrain") && !may_sign(&terrain, "wx-gfs"));
        assert!(check(&sign(&terrain, "store-1", edition(1)), &ca.public(), "test", none).is_ok());
        // A weather fetcher's key, stolen, can't sign terrain.
        let wx = node(&ca, "wx-1", &["data/wx-gfs"]);
        let why = check(&sign(&wx, "wx-1", edition(2)), &ca.public(), "test", none).unwrap_err();
        assert!(why.contains("data right for terrain"), "{why}");
    }

    #[test]
    fn an_edition_changed_after_signing_is_refused() {
        let ca = ca();
        let gw = node(&ca, "gw-1", &[pki::DATA]);
        let mut signed = sign(&gw, "gw-1", edition(3));
        // One byte of the edition changed: the revision bumped by hand.
        let mut e = Edition::decode(&signed.edition[..]).unwrap();
        e.revision = 9;
        signed.edition = e.encode_to_vec();
        assert!(check(&signed, &ca.public(), "test", |_| false).unwrap_err().contains("not as gw-1 signed it"));
        // Signed by gw-1 but naming another maker.
        let mut lie = edition(1);
        lie.made_by = "gw-2".into();
        let bytes = lie.encode_to_vec();
        let forged = SignedEdition { signature: gw.key.sign(&bytes).to_bytes().to_vec(), edition: bytes, certificate: Some(gw.certificate.clone()) };
        assert!(check(&forged, &ca.public(), "test", |_| false).unwrap_err().contains("made by gw-2"));
    }

    fn at(ms: i64) -> Option<prost_types::Timestamp> {
        Some(crate::sources::timestamp(ms))
    }

    /// CRITICAL_DATA_PLAN.md step 4: the next edition held but unused before its time, switched at it; a node short
    /// of part of it keeps the old.
    #[test]
    fn the_next_edition_takes_over_at_its_time_and_once_whole() {
        let ca = ca();
        let gw = node(&ca, "gw-1", &[pki::DATA]);
        let old = Edition { version: "v1".into(), made_time: at(1_000), ..edition(5) };
        let new = Edition { version: "v2".into(), made_time: at(2_000), effective_from: at(10_000), ..edition(1) };
        let signed = vec![sign(&gw, "gw-1", new.clone()), sign(&gw, "gw-1", old.clone())];
        let whole = |_: &Edition| true;
        // Before its time: the old one is in force, the new one next.
        let f = in_force(&signed, 9_999, whole).unwrap();
        assert_eq!(f.version, "v1");
        assert_eq!(next(&signed, Some(&f)).unwrap().version, "v2");
        // At it: switched.
        let f = in_force(&signed, 10_000, whole).unwrap();
        assert_eq!(f.version, "v2");
        assert!(next(&signed, Some(&f)).is_none());
        // In effect but not held whole here: the old one stays.
        let short = |e: &Edition| e.version != "v2";
        assert_eq!(in_force(&signed, 20_000, short).unwrap().version, "v1");
        // Nothing whole: the newest in effect. Nothing in effect yet: none.
        assert_eq!(in_force(&signed, 20_000, |_| false).unwrap().version, "v2");
        let only_new = vec![sign(&gw, "gw-1", new.clone())];
        assert!(in_force(&only_new, 9_999, whole).is_none());
        // A cycled edition past its end: still used, out of date.
        let ended = Edition { effective_until: at(30_000), ..new };
        assert!(!expired(&ended, 29_999) && expired(&ended, 30_000));
    }

    fn with_sheets(e: Edition, ids: &[&str]) -> Edition {
        Edition { sheets: ids.iter().map(|id| Sheet { object_id: id.to_string(), ..Default::default() }).collect(), ..e }
    }

    /// MESH_DATA_PLAN.md step 6: a maker's newest revision kept per version, the first maker's kept when a second's
    /// record comes.
    #[test]
    fn a_merge_keeps_each_makers_newest_revision() {
        let ca = ca();
        let (a, b) = (node(&ca, "store-a", &[pki::DATA]), node(&ca, "store-b", &[pki::DATA]));
        let held = vec![sign(&a, "store-a", edition(2)), sign(&a, "store-a", edition(1))];
        let came = vec![sign(&b, "store-b", edition(5))];
        let kept: Vec<(String, u32)> = merge(&held, &came).iter().filter_map(read).map(|e| (e.made_by, e.revision)).collect();
        assert_eq!(kept, vec![("store-a".into(), 2), ("store-b".into(), 5)]);
        // A maker's newer revision replaces its older; an older one coming late doesn't.
        let kept: Vec<u32> = merge(&held, &[sign(&a, "store-a", edition(3))]).iter().filter_map(read).map(|e| e.revision).collect();
        assert_eq!(kept, vec![3]);
        let kept: Vec<u32> = merge(&held, &[sign(&a, "store-a", edition(1))]).iter().filter_map(read).map(|e| e.revision).collect();
        assert_eq!(kept, vec![2]);
    }

    /// One version read as one: named by its newest, its sheets after the newest's, each once and saying its maker; the
    /// edition held folded in.
    #[test]
    fn one_version_reads_as_one_union() {
        let ca = ca();
        let (a, b) = (node(&ca, "store-a", &[pki::DATA]), node(&ca, "store-b", &[pki::DATA]));
        let older = Edition { version: "v0".into(), made_time: at(500), ..with_sheets(edition(9), &["old"]) };
        let signed = vec![
            sign(&a, "store-a", Edition { made_time: at(1_000), ..with_sheets(edition(2), &["s1", "s2"]) }),
            sign(&b, "store-b", Edition { made_time: at(2_000), ..with_sheets(edition(3), &["s2", "s3"]) }),
            sign(&a, "store-a", older),
        ];
        let all = unions(&signed);
        assert_eq!(all.len(), 2, "one per version");
        let u = all.iter().find(|e| e.version == "GLO-30 · EGM96 v1").unwrap();
        assert_eq!((u.revision, u.made_by.as_str()), (3, "store-b"));
        let named: Vec<(&str, &str)> = u.sheets.iter().map(|s| (s.object_id.as_str(), s.made_by.as_str())).collect();
        assert_eq!(named, vec![("s2", "store-b"), ("s3", "store-b"), ("s1", "store-a")]);
        // The newest of all is this version's union; the older version comes after.
        assert_eq!(current(&signed).unwrap().revision, 3);
        // The edition held, of this version, keeps its sheets in the union; of another, nothing changes.
        let held = Edition { made_by: "store-a".into(), ..with_sheets(edition(1), &["s0"]) };
        assert!(fold(u.clone(), Some(&held)).sheets.iter().any(|s| s.object_id == "s0" && s.made_by == "store-a"));
        let other = Edition { version: "v9".into(), ..with_sheets(edition(1), &["x"]) };
        assert_eq!(fold(u.clone(), Some(&other)).sheets.len(), 3);
        // The version in force has nothing after it.
        assert!(next(&signed, Some(u)).is_none());
    }

    /// Two makers' sheets naming one square under two objects (MESH_DATA_PLAN.md step 6): the first sheet's is read,
    /// the other refused, and it is raised as different data naming both; alike, it clears.
    #[tokio::test]
    async fn a_square_under_two_objects_is_refused_and_raised() {
        let node = crate::node::Node::new("ops-t");
        let part = |object_id: &str| SheetPart { lat0: 31.5, lon0: -8.0, size_deg: 0.25, object_id: object_id.into() };
        let other = SheetPart { lat0: 31.75, lon0: -8.0, size_deg: 0.25, object_id: "b-2".into() };
        for (id, parts) in [("sa", vec![part("a-1")]), ("sb", vec![part("b-1"), other.clone()]), ("sc", vec![part("a-1")])] {
            node.sheets.lock().unwrap().insert(id.into(), std::sync::Arc::new(SheetList { parts }));
        }
        let sheet = |id: &str, by: &str| Sheet { object_id: id.into(), made_by: by.into(), ..Default::default() };
        let u = Edition { source_id: "src-terrain".into(), version: "v1".into(), sheets: vec![sheet("sa", "store-a"), sheet("sb", "store-b")], ..Default::default() };
        let (got, all) = parts(&node, &u).await;
        assert!(all);
        let ids: Vec<&str> = got.iter().map(|p| p.object_id.as_str()).collect();
        assert_eq!(ids, vec!["a-1", "b-2"], "the first sheet's square, the other's square it alone names");
        let raised = node.state.lock().await.alerts.get("different-src-terrain-v1").cloned().expect("raised");
        assert!(raised.detail.contains("store-a and store-b") && raised.detail.contains("31.5, -8"), "{}", raised.detail);
        // Alike again: cleared.
        let alike = Edition { sheets: vec![sheet("sa", "store-a"), sheet("sc", "store-b")], ..u };
        assert_eq!(parts(&node, &alike).await.0.len(), 1);
        assert!(node.state.lock().await.alerts.get("different-src-terrain-v1").is_some_and(|a| a.cleared_time.is_some()));
    }

    #[test]
    fn a_higher_revision_replaces_a_lower_one() {
        assert!(replaces(&edition(4), &edition(3)));
        assert!(!replaces(&edition(3), &edition(3)));
        assert!(!replaces(&edition(2), &edition(3)));
    }

    #[test]
    fn parts_fall_into_their_five_degree_sheets_in_one_order() {
        let part = |lat0: f64, lon0: f64| SheetPart { lat0, lon0, size_deg: 0.25, object_id: format!("{lat0},{lon0}") };
        let s = sheets([part(31.25, -7.5), part(31.0, -8.0), part(34.75, -5.25), part(35.0, -5.0), part(-0.25, -0.25)]);
        let corners: Vec<(f64, f64)> = s.iter().map(|(c, _)| *c).collect();
        assert_eq!(corners, vec![(-5.0, -5.0), (30.0, -10.0), (35.0, -5.0)]);
        let morocco = &s[1].1.parts;
        assert_eq!(morocco.iter().map(|p| (p.lat0, p.lon0)).collect::<Vec<_>>(), vec![(31.0, -8.0), (31.25, -7.5), (34.75, -5.25)]);
    }
}
