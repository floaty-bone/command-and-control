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
    let all: Vec<Edition> = editions.iter().filter_map(read).collect();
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
    let mut all: Vec<Edition> = editions.iter().filter_map(read).collect();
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
        Some(f) if f.version == newest.version && f.revision == newest.revision && f.made_by == newest.made_by => None,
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
    let load = {
        let (node, id) = (node.mesh.get()?.node().clone(), id.to_string());
        tokio::spawn(async move { node.load(&id).await })
    };
    let (_, bytes) = tokio::time::timeout(SHEET_WAIT, load).await.ok()?.ok()??;
    let list = std::sync::Arc::new(SheetList::decode(&bytes[..]).ok()?);
    node.sheets.lock().expect("sheets").insert(id.to_string(), list.clone());
    Some(list)
}

/// Every part an edition's sheets name, its sheets fetched by their hashes; and whether every sheet was had. An edition
/// with a sheet not yet had can't be judged whole: its parts are only partly known.
pub async fn parts(node: &crate::node::Node, edition: &Edition) -> (Vec<SheetPart>, bool) {
    let mut out = Vec::new();
    let mut all = true;
    for sheet in &edition.sheets {
        match sheet_list(node, &sheet.object_id).await {
            Some(list) => out.extend(list.parts.iter().filter(|p| !p.object_id.is_empty()).cloned()),
            None => all = false,
        }
    }
    (out, all)
}

/// The edition in force on this node for a source: as its on-board pass chose it (whole for its reach), or, before
/// one has, the newest in effect.
pub fn in_force_here(node: &crate::node::Node, source_id: &str, source: &crate::pb::Source) -> Option<Edition> {
    let chosen = node.in_force.lock().expect("in force").get(source_id).cloned();
    let all: Vec<Edition> = source.editions.iter().filter_map(read).collect();
    if let Some(c) = chosen {
        // As listed now, or as this node kept it: one held whole stays in force after its publisher lists only a
        // newer revision (MESH_DATA_PLAN.md step 3).
        return Some(all.into_iter().find(|e| e.version == c.version && e.revision == c.revision && e.made_by == c.made_by).unwrap_or(c));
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
    Sheet { lat0, lon0, object_id, parts: list.parts.len() as u32 }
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
