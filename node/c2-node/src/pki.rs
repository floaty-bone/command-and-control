//! Node identity (ARCHITECTURE.md §10): Ed25519 keys and certificates signed by the group's CA.
//!
//! The CA's key signs a `NodeCertificate` for each node. A node announces its certificate, and a
//! peer counts it only once the certificate checks out against the CA's public key. Keys live in
//! one directory (`--pki`): `ca.pub` on every node, `ca.key` only where certificates are issued,
//! and `<node>.key` / `<node>.cert` for each node.
//!
//! Links also run TLS with mutual authentication, which needs X.509: a second CA for the group
//! (`tls-ca.pem`, `tls-ca.key.pem`) and a certificate per node (`<node>.tls.pem`,
//! `<node>.tls.key.pem`), issued alongside the node's own. The Ed25519 certificate stays what a
//! node is judged by, end to end; TLS keeps strangers off the links and the traffic private.

use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use prost::Message as _;

use crate::pb::{NodeCertificate, RevocationList, SignedCertificate, SignedRevocations};

/// How long a certificate is valid. Short, so a lost key stops working on its own (§10).
pub const VALIDITY_MS: i64 = 30 * 24 * 3600 * 1000;
/// The right to publish outside data and sign its editions (CRITICAL_DATA_PLAN.md step 2): `data` for every source,
/// `data/<source id>` for one (`data/terrain`, `data/wx-gfs`), so a stolen weather key can't sign terrain
/// (DATA_STRATEGY.md 4.3). A node without it may still fetch, but no other node takes what it publishes.
pub const DATA: &str = "data";
/// Every right a certificate may carry, besides `data/<source id>`.
pub const RIGHTS: &[&str] = &[DATA];

/// Whether a certificate carries a right.
pub fn has_right(cert: &NodeCertificate, right: &str) -> bool {
    cert.rights.iter().any(|r| r == right)
}

/// Whether these rights let a node publish this source (its id as in its file, `terrain`, not `src-terrain`).
pub fn may_publish(rights: &[String], source_id: &str) -> bool {
    !source_id.is_empty() && rights.iter().any(|r| r == DATA || r.strip_prefix("data/") == Some(source_id))
}

/// Whether `c2-node pki` may put this right in a certificate.
pub fn known_right(r: &str) -> bool {
    RIGHTS.contains(&r)
        || r.strip_prefix("data/").is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

/// A role as `c2-node pki --node` takes it, with any rights after it: "gateway:data" is the role "gateway" with the
/// right "data". Rights sorted, so the same ones always compare equal.
pub fn split_rights(role: &str) -> (String, Vec<String>) {
    let mut parts = role.split(':');
    let role = parts.next().unwrap_or_default().to_string();
    let mut rights: Vec<String> = parts.flat_map(|p| p.split(',')).filter(|r| !r.is_empty()).map(str::to_string).collect();
    rights.sort();
    rights.dedup();
    (role, rights)
}

/// A certificate this close to expiry is re-issued by `c2-node pki`.
const RENEW_WITHIN_MS: i64 = 24 * 3600 * 1000;

fn now_ms() -> i64 {
    crate::node::Node::now_ms()
}

/// A new random signing key.
pub fn generate() -> SigningKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).expect("the OS has no random source");
    SigningKey::from_bytes(&seed)
}

/// The group's certificate authority.
pub struct Ca {
    key: SigningKey,
    /// The X.509 CA for links, when identities it issues should run TLS.
    tls: Option<TlsCa>,
}

impl Ca {
    pub fn new(key: SigningKey) -> Ca {
        Ca { key, tls: None }
    }

    /// A CA whose identities carry TLS certificates too, from a new X.509 CA.
    pub fn with_tls(key: SigningKey, group: &str) -> Result<Ca, String> {
        Ok(Ca {
            key,
            tls: Some(TlsCa::generate(group)?),
        })
    }

    pub fn public(&self) -> VerifyingKey {
        self.key.verifying_key()
    }

    /// Signs a certificate for `public_key`, valid from now for `VALIDITY_MS`.
    pub fn issue(
        &self,
        node_id: &str,
        role: &str,
        group: &str,
        public_key: &VerifyingKey,
    ) -> SignedCertificate {
        self.issue_with(node_id, role, group, public_key, &[])
    }

    /// The same, carrying `rights` beyond the role (`DATA`).
    pub fn issue_with(
        &self,
        node_id: &str,
        role: &str,
        group: &str,
        public_key: &VerifyingKey,
        rights: &[String],
    ) -> SignedCertificate {
        let issued_ms = now_ms();
        let cert = NodeCertificate {
            node_id: node_id.into(),
            role: role.into(),
            group: group.into(),
            public_key: public_key.to_bytes().to_vec(),
            issued_ms,
            expires_ms: issued_ms + VALIDITY_MS,
            serial: issued_ms as u64,
            rights: rights.to_vec(),
        };
        let certificate = cert.encode_to_vec();
        let signature = self.key.sign(&certificate).to_bytes().to_vec();
        SignedCertificate {
            certificate,
            signature,
        }
    }

    /// Signs a revocation list naming `revoked`.
    pub fn revocations(&self, group: &str, serial: u64, revoked: Vec<String>) -> SignedRevocations {
        let list = RevocationList {
            group: group.into(),
            serial,
            issued_ms: now_ms(),
            revoked,
        }
        .encode_to_vec();
        let signature = self.key.sign(&list).to_bytes().to_vec();
        SignedRevocations { list, signature }
    }

    /// A key and certificate for a node, in one step: for tests and the demo.
    pub fn identity(&self, node_id: &str, role: &str, group: &str) -> Identity {
        let key = generate();
        let certificate = self.issue(node_id, role, group, &key.verifying_key());
        let tls = self
            .tls
            .as_ref()
            .map(|t| t.issue(node_id).expect("issue a TLS certificate"));
        Identity {
            key,
            certificate,
            ca: self.public(),
            tls,
        }
    }
}

/// A node's X.509 identity for TLS on its links, as PEM text: the group's link CA, the node's
/// certificate and its private key.
#[derive(Clone)]
pub struct Tls {
    pub ca: String,
    pub cert: String,
    pub key: String,
}

/// The group's X.509 CA for links, as PEM text.
pub struct TlsCa {
    cert: String,
    key: String,
}

impl TlsCa {
    pub fn generate(group: &str) -> Result<TlsCa, String> {
        let key = rcgen::KeyPair::generate().map_err(|e| e.to_string())?;
        let mut params =
            rcgen::CertificateParams::new(Vec::<String>::new()).map_err(|e| e.to_string())?;
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, format!("c2 {group} link CA"));
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        params.key_usages = vec![
            rcgen::KeyUsagePurpose::KeyCertSign,
            rcgen::KeyUsagePurpose::DigitalSignature,
        ];
        let cert = params.self_signed(&key).map_err(|e| e.to_string())?;
        Ok(TlsCa {
            cert: cert.pem(),
            key: key.serialize_pem(),
        })
    }

    /// A certificate for `node_id`, named by it, for either end of a link, valid as long as the
    /// node's own. Names aren't checked on connect: who a node is, is settled by its Ed25519
    /// certificate, and a radio address says nothing about it.
    pub fn issue(&self, node_id: &str) -> Result<Tls, String> {
        let err = |e: rcgen::Error| e.to_string();
        let ca_key = rcgen::KeyPair::from_pem(&self.key).map_err(err)?;
        let issuer = rcgen::Issuer::from_ca_cert_pem(&self.cert, ca_key).map_err(err)?;
        let key = rcgen::KeyPair::generate().map_err(err)?;
        let mut params = rcgen::CertificateParams::new(vec![
            node_id.to_string(),
            "localhost".into(),
            "127.0.0.1".into(),
        ])
        .map_err(err)?;
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, node_id);
        params.extended_key_usages = vec![
            rcgen::ExtendedKeyUsagePurpose::ServerAuth,
            rcgen::ExtendedKeyUsagePurpose::ClientAuth,
        ];
        let now = time::OffsetDateTime::now_utc();
        params.not_before = now - time::Duration::hours(1);
        params.not_after = now + time::Duration::milliseconds(VALIDITY_MS);
        let cert = params.signed_by(&key, &issuer).map_err(err)?;
        Ok(Tls {
            ca: self.cert.clone(),
            cert: cert.pem(),
            key: key.serialize_pem(),
        })
    }
}

/// Checks `signed` against the CA's key, and that it is for `node_id` in `group` and not expired.
/// Returns what it vouches for.
pub fn verify(
    ca: &VerifyingKey,
    signed: &SignedCertificate,
    node_id: &str,
    group: &str,
) -> Result<NodeCertificate, String> {
    let signature = Signature::from_slice(&signed.signature).map_err(|_| "malformed signature")?;
    ca.verify_strict(&signed.certificate, &signature)
        .map_err(|_| "not signed by this group's CA")?;
    let cert = NodeCertificate::decode(&signed.certificate[..]).map_err(|_| "malformed")?;
    if cert.node_id != node_id {
        return Err(format!("issued to {}, not {node_id}", cert.node_id));
    }
    if cert.group != group {
        return Err(format!("issued for group {}", cert.group));
    }
    if cert.expires_ms <= now_ms() {
        return Err("expired".into());
    }
    public_key(&cert)?;
    Ok(cert)
}

/// Checks a revocation list against the CA's key and that it is for `group`. Returns the list.
pub fn verify_revocations(
    ca: &VerifyingKey,
    signed: &SignedRevocations,
    group: &str,
) -> Result<RevocationList, String> {
    let signature = Signature::from_slice(&signed.signature).map_err(|_| "malformed signature")?;
    ca.verify_strict(&signed.list, &signature)
        .map_err(|_| "revocations not signed by this group's CA")?;
    let list = RevocationList::decode(&signed.list[..]).map_err(|_| "malformed revocations")?;
    if list.group != group {
        return Err(format!("revocations for group {}", list.group));
    }
    Ok(list)
}

/// A held list's serial, read without checking: it was checked when it was taken up.
pub fn serial(signed: &SignedRevocations) -> u64 {
    RevocationList::decode(&signed.list[..])
        .map(|l| l.serial)
        .unwrap_or(0)
}

/// Adds `nodes` to the CA's revocation list in `dir` (`revoked.bin`), with a new serial, and
/// returns the new list. Needs `ca.key`.
pub fn revoke(dir: &Path, group: &str, nodes: &[String]) -> Result<SignedRevocations, String> {
    let io = |e: std::io::Error| e.to_string();
    let ca = Ca::new(SigningKey::from_bytes(&bytes32(
        &std::fs::read(dir.join("ca.key")).map_err(io)?,
    )?));
    let file = dir.join("revoked.bin");
    let held = std::fs::read(&file)
        .ok()
        .and_then(|b| SignedRevocations::decode(&b[..]).ok())
        .and_then(|s| verify_revocations(&ca.public(), &s, group).ok());
    let mut revoked = held.as_ref().map(|l| l.revoked.clone()).unwrap_or_default();
    for n in nodes {
        if !revoked.contains(n) {
            revoked.push(n.clone());
        }
    }
    let serial = (now_ms() as u64).max(held.map_or(0, |l| l.serial + 1));
    let signed = ca.revocations(group, serial, revoked);
    std::fs::write(&file, signed.encode_to_vec()).map_err(io)?;
    Ok(signed)
}

/// The key a certificate vouches for.
pub fn public_key(cert: &NodeCertificate) -> Result<VerifyingKey, String> {
    let bytes: [u8; 32] = cert.public_key[..]
        .try_into()
        .map_err(|_| "malformed public key")?;
    VerifyingKey::from_bytes(&bytes).map_err(|_| "malformed public key".into())
}

/// A node's own key and certificate, and the CA it trusts.
#[derive(Clone)]
pub struct Identity {
    pub key: SigningKey,
    pub certificate: SignedCertificate,
    pub ca: VerifyingKey,
    /// The node's TLS identity for its links; `None` runs them in the clear.
    pub tls: Option<Tls>,
}

impl Identity {
    /// Reads `<node>.key`, `<node>.cert` and `ca.pub` from `dir`, and checks the certificate.
    /// Takes the TLS files too, when all three are there.
    pub fn load(dir: &Path, node_id: &str, group: &str) -> Result<Identity, String> {
        let read = |name: String| {
            std::fs::read(dir.join(&name)).map_err(|e| format!("{}: {e}", dir.join(name).display()))
        };
        let key = SigningKey::from_bytes(&bytes32(&read(format!("{node_id}.key"))?)?);
        let certificate = SignedCertificate::decode(&read(format!("{node_id}.cert"))?[..])
            .map_err(|_| format!("{node_id}.cert is malformed"))?;
        let ca = VerifyingKey::from_bytes(&bytes32(&read("ca.pub".into())?)?)
            .map_err(|_| "ca.pub is malformed")?;
        let cert = verify(&ca, &certificate, node_id, group)
            .map_err(|e| format!("{node_id}.cert: {e}"))?;
        if cert.public_key != key.verifying_key().to_bytes() {
            return Err(format!("{node_id}.cert is for another key"));
        }
        let text = |name: String| std::fs::read_to_string(dir.join(name)).ok();
        let tls = match (
            text("tls-ca.pem".into()),
            text(format!("{node_id}.tls.pem")),
            text(format!("{node_id}.tls.key.pem")),
        ) {
            (Some(ca), Some(cert), Some(key)) => Some(Tls { ca, cert, key }),
            _ => None,
        };
        Ok(Identity {
            key,
            certificate,
            ca,
            tls,
        })
    }

    /// The role the CA gave this node.
    pub fn role(&self) -> String {
        NodeCertificate::decode(&self.certificate.certificate[..])
            .map(|c| c.role)
            .unwrap_or_default()
    }
}

fn bytes32(bytes: &[u8]) -> Result<[u8; 32], String> {
    bytes
        .try_into()
        .map_err(|_| "a key file is malformed".into())
}

/// Makes what is missing in `dir`: the CA, then a key and certificate for each `(node, role)`, the role with any
/// rights after it ("gateway:data", `split_rights`). Existing keys are kept; a certificate that is missing, close to
/// expiry, or for another role or other rights is issued again. Returns what it wrote, for the log.
pub fn ensure(dir: &Path, group: &str, nodes: &[(String, String)]) -> Result<Vec<String>, String> {
    let io = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(dir).map_err(io)?;
    let mut wrote = Vec::new();
    let ca_key = dir.join("ca.key");
    let ca = if ca_key.exists() {
        Ca::new(SigningKey::from_bytes(&bytes32(
            &std::fs::read(&ca_key).map_err(io)?,
        )?))
    } else {
        let ca = Ca::new(generate());
        std::fs::write(&ca_key, ca.key.to_bytes()).map_err(io)?;
        wrote.push("ca.key".into());
        ca
    };
    std::fs::write(dir.join("ca.pub"), ca.public().to_bytes()).map_err(io)?;
    let tls_ca = match (
        std::fs::read_to_string(dir.join("tls-ca.pem")),
        std::fs::read_to_string(dir.join("tls-ca.key.pem")),
    ) {
        (Ok(cert), Ok(key)) => TlsCa { cert, key },
        _ => {
            let made = TlsCa::generate(group)?;
            std::fs::write(dir.join("tls-ca.pem"), &made.cert).map_err(io)?;
            std::fs::write(dir.join("tls-ca.key.pem"), &made.key).map_err(io)?;
            wrote.push("tls-ca.pem".into());
            made
        }
    };
    for (node, role) in nodes {
        let (role, rights) = split_rights(role);
        let role = &role;
        let key_file = dir.join(format!("{node}.key"));
        let key = if key_file.exists() {
            SigningKey::from_bytes(&bytes32(&std::fs::read(&key_file).map_err(io)?)?)
        } else {
            let key = generate();
            std::fs::write(&key_file, key.to_bytes()).map_err(io)?;
            wrote.push(format!("{node}.key"));
            key
        };
        let cert_file = dir.join(format!("{node}.cert"));
        let current = std::fs::read(&cert_file)
            .ok()
            .and_then(|b| SignedCertificate::decode(&b[..]).ok())
            .and_then(|c| verify(&ca.public(), &c, node, group).ok())
            .is_some_and(|c| {
                c.role == *role
                    && c.rights == rights
                    && c.public_key == key.verifying_key().to_bytes()
                    && c.expires_ms - now_ms() > RENEW_WITHIN_MS
            });
        if !current {
            let cert = ca.issue_with(node, role, group, &key.verifying_key(), &rights);
            std::fs::write(&cert_file, cert.encode_to_vec()).map_err(io)?;
            wrote.push(format!("{node}.cert"));
        }
        // The link certificate is renewed with the node's own.
        let tls_file = dir.join(format!("{node}.tls.pem"));
        if !current || !tls_file.exists() {
            let tls = tls_ca.issue(node)?;
            std::fs::write(&tls_file, tls.cert).map_err(io)?;
            std::fs::write(dir.join(format!("{node}.tls.key.pem")), tls.key).map_err(io)?;
            wrote.push(format!("{node}.tls.pem"));
        }
    }
    Ok(wrote)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_checks_out_only_for_its_node_group_and_ca() {
        let ca = Ca::new(generate());
        let id = ca.identity("ops-1", "operator", "demo");
        let cert = verify(&ca.public(), &id.certificate, "ops-1", "demo").unwrap();
        assert_eq!(cert.role, "operator");
        assert_eq!(id.role(), "operator");

        let other = Ca::new(generate());
        assert!(verify(&other.public(), &id.certificate, "ops-1", "demo").is_err());
        assert!(verify(&ca.public(), &id.certificate, "asset-1", "demo").is_err());
        assert!(verify(&ca.public(), &id.certificate, "ops-1", "other").is_err());

        // Changing a byte breaks the signature.
        let mut altered = id.certificate.clone();
        let last = altered.certificate.len() - 1;
        altered.certificate[last] ^= 1;
        assert!(verify(&ca.public(), &altered, "ops-1", "demo").is_err());
    }

    #[test]
    fn an_expired_certificate_is_refused() {
        let ca = Ca::new(generate());
        let key = generate();
        let cert = NodeCertificate {
            node_id: "asset-1".into(),
            role: "asset".into(),
            group: "demo".into(),
            public_key: key.verifying_key().to_bytes().to_vec(),
            issued_ms: 0,
            expires_ms: now_ms() - 1,
            serial: 1,
            rights: Vec::new(),
        };
        let certificate = cert.encode_to_vec();
        let signature = ca.key.sign(&certificate).to_bytes().to_vec();
        let signed = SignedCertificate {
            certificate,
            signature,
        };
        assert_eq!(
            verify(&ca.public(), &signed, "asset-1", "demo").unwrap_err(),
            "expired"
        );
    }

    #[test]
    fn a_revocation_list_counts_only_from_the_ca_and_grows_with_a_new_serial() {
        let dir = tempfile::tempdir().unwrap();
        ensure(dir.path(), "demo", &[]).unwrap();
        let first = revoke(dir.path(), "demo", &["ops-2".into()]).unwrap();
        let second = revoke(dir.path(), "demo", &["asset-1".into()]).unwrap();
        let ca = VerifyingKey::from_bytes(
            &bytes32(&std::fs::read(dir.path().join("ca.pub")).unwrap()).unwrap(),
        )
        .unwrap();
        let list = verify_revocations(&ca, &second, "demo").unwrap();
        assert_eq!(list.revoked, ["ops-2", "asset-1"]);
        assert!(serial(&second) > serial(&first));
        assert!(verify_revocations(&ca, &second, "other").is_err());
        let other = Ca::new(generate()).revocations("demo", u64::MAX, vec![]);
        assert!(verify_revocations(&ca, &other, "demo").is_err());
    }

    /// CRITICAL_DATA_PLAN.md step 2: a right asked for is issued, kept while asked for, and taken away when not.
    #[test]
    fn a_right_asked_for_is_issued_and_a_certificate_without_it_issued_again() {
        let dir = tempfile::tempdir().unwrap();
        let cert = |dir: &Path| NodeCertificate::decode(&Identity::load(dir, "gw-1", "demo").unwrap().certificate.certificate[..]).unwrap();
        ensure(dir.path(), "demo", &[("gw-1".into(), "gateway".into())]).unwrap();
        assert!(!has_right(&cert(dir.path()), DATA));
        // Asked for now: issued again, as the same role.
        let with = [("gw-1".to_string(), "gateway:data".to_string())];
        assert_eq!(ensure(dir.path(), "demo", &with).unwrap(), ["gw-1.cert", "gw-1.tls.pem"]);
        assert!(has_right(&cert(dir.path()), DATA));
        assert_eq!(cert(dir.path()).role, "gateway");
        assert!(ensure(dir.path(), "demo", &with).unwrap().is_empty());
        // No longer asked for: taken away.
        ensure(dir.path(), "demo", &[("gw-1".into(), "gateway".into())]).unwrap();
        assert!(!has_right(&cert(dir.path()), DATA));
        assert_eq!(split_rights("gateway:data,data"), ("gateway".to_string(), vec!["data".to_string()]));
    }

    #[test]
    fn ensure_makes_what_is_missing_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let nodes = vec![
            ("asset-1".to_string(), "asset".to_string()),
            ("ops-1".to_string(), "operator".to_string()),
        ];
        let wrote = ensure(dir.path(), "demo", &nodes).unwrap();
        // The CA, its link CA, and a key and two certificates per node.
        assert_eq!(wrote.len(), 8);
        assert!(ensure(dir.path(), "demo", &nodes).unwrap().is_empty());
        let id = Identity::load(dir.path(), "ops-1", "demo").unwrap();
        assert_eq!(id.role(), "operator");
        assert!(id.tls.is_some());
        assert!(Identity::load(dir.path(), "ops-1", "other").is_err());

        // A new role means a new certificate for the same key.
        let nodes = vec![("ops-1".to_string(), "asset".to_string())];
        assert_eq!(
            ensure(dir.path(), "demo", &nodes).unwrap(),
            ["ops-1.cert", "ops-1.tls.pem"]
        );
        assert_eq!(
            Identity::load(dir.path(), "ops-1", "demo")
                .unwrap()
                .key
                .to_bytes(),
            id.key.to_bytes()
        );
    }

    #[test]
    fn data_covers_every_source_and_data_slash_one_source_only() {
        let r = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(may_publish(&r(&["data"]), "terrain") && may_publish(&r(&["data"]), "wx-gfs"));
        assert!(may_publish(&r(&["data/terrain"]), "terrain") && !may_publish(&r(&["data/terrain"]), "wx-gfs"));
        assert!(!may_publish(&r(&[]), "terrain") && !may_publish(&r(&["data/"]), ""));
        assert!(known_right("data") && known_right("data/wx-gfs") && known_right("data/terrain"));
        assert!(!known_right("data/") && !known_right("root") && !known_right("data/a b"));
        assert_eq!(split_rights("gateway:data/terrain,data/wx-gfs").1, r(&["data/terrain", "data/wx-gfs"]));
    }
}
