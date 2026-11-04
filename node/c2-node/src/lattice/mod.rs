//! The Lattice adapter (§11): a gateway mirrors the picture to and from a Lattice environment
//! over its REST API, the way an integrator would. Our assets and tracks go out with
//! `PUT /api/v1/entities`; Lattice's entities come in by long-polling
//! `POST /api/v1/entities/events`, and become tracks the gateway owns. Disposition overrides go
//! both ways, newest first.
//!
//! The poll's session token is kept in the gateway's database, so a restart carries on from where
//! it was. When the token is lost, Lattice sends every live entity again; those are entities we
//! already hold, and the store takes nothing it already has.
//!
//! Loops: what we publish carries `c2/<gateway>` as its integration, what we bring in carries
//! `<gateway>/lattice`, and neither is ever sent back where it came from.

pub mod mock;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1::{self, SendRequest};
use hyper::header::{AUTHORIZATION, CONTENT_TYPE, HOST};
use hyper::{Method, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use prost_types::Timestamp;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::broadcast::error::RecvError;

use crate::cot::{iso, parse_iso};
use crate::node::{Event, Node};
use crate::pb::client_message::Body as Request;
use crate::pb::{
    Aliases, AltIdType, AlternateId, ClientRole, DeleteEntity, Disposition, Entity, Environment,
    Hlc, InterrogationResponse, Location, MilView, Ontology, OverrideEntity, PlatformType,
    Position, Provenance, PublishEntity, Template, Tracked,
};
use crate::store::ChangeKind;

/// The client name the adapter brings Lattice's entities in under: `<gateway>/lattice`.
pub const INTEGRATION: &str = "lattice";
/// What a Lattice entity is called here: `lattice-<its id>`.
pub const PREFIX: &str = "lattice-";
const DISPOSITION: &str = "mil_view.disposition";
/// Where the poll's session token is kept.
const SESSION_KEY: &str = "lattice.session";
/// How often what changed goes out, and how often everything does, to keep it from expiring.
const FLUSH_EVERY: Duration = Duration::from_secs(1);
const REFRESH_EVERY: Duration = Duration::from_secs(30);
/// How long what we publish lives in Lattice without being refreshed.
const EXPIRY_MS: i64 = 120_000;
const BATCH: u32 = 500;
/// Lattice holds a poll for up to five minutes when nothing happens.
const POLL_TIMEOUT: Duration = Duration::from_secs(330);
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// Where the Lattice environment is and the bearer token to reach it with.
#[derive(Debug, Clone)]
pub struct Config {
    pub url: String,
    pub token: String,
}

/// The integration name what this gateway publishes carries.
fn ours(node_id: &str) -> String {
    format!("c2/{node_id}")
}

/// Whether an integration name is one of ours, from any gateway.
fn is_ours(integration: &str) -> bool {
    integration.starts_with("c2/")
}

/// Whether `e` was brought in from Lattice, by this gateway or another.
fn bridged(e: &Entity) -> bool {
    e.provenance
        .as_ref()
        .is_some_and(|p| p.integration_name.rsplit('/').next() == Some(INTEGRATION))
}

fn ms(t: &Timestamp) -> i64 {
    t.seconds * 1_000 + i64::from(t.nanos) / 1_000_000
}

fn timestamp(ms: i64) -> Timestamp {
    Timestamp {
        seconds: ms.div_euclid(1000),
        nanos: (ms.rem_euclid(1000) * 1_000_000) as i32,
    }
}

fn platform_name(p: PlatformType) -> &'static str {
    match p {
        PlatformType::Person => "Person",
        PlatformType::Animal => "Animal",
        PlatformType::Car => "Car",
        PlatformType::Vehicle => "Vehicle",
        PlatformType::Uav => "UAV",
        PlatformType::SurfaceVessel => "Surface_Vessel",
        PlatformType::Aircraft => "Aircraft",
        PlatformType::Unspecified => "",
    }
}

fn platform_of(name: &str) -> PlatformType {
    match name.to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
        "person" | "human" => PlatformType::Person,
        "animal" => PlatformType::Animal,
        "car" => PlatformType::Car,
        "vehicle" | "truck" | "ground_vehicle" => PlatformType::Vehicle,
        "uav" | "drone" | "suas" => PlatformType::Uav,
        "surface_vessel" | "boat" | "vessel" | "ship" => PlatformType::SurfaceVessel,
        "aircraft" | "airplane" | "plane" | "fixed_wing" => PlatformType::Aircraft,
        _ => PlatformType::Unspecified,
    }
}

/// Our entity as Lattice's JSON, published by `node_id` at `now_ms`. Only what both sides have:
/// identity, ontology, the military view, place and motion, and track quality.
pub fn to_lattice(e: &Entity, node_id: &str, now_ms: i64) -> Value {
    let ontology = e.ontology.clone().unwrap_or_default();
    let view = e.mil_view.unwrap_or_default();
    let expiry = match &e.expiry_time {
        _ if !e.is_live => now_ms,
        Some(t) if !e.no_expiry => ms(t).min(now_ms + EXPIRY_MS),
        _ => now_ms + EXPIRY_MS,
    };
    let updated = e
        .provenance
        .as_ref()
        .and_then(|p| p.source_update_time.as_ref())
        .map_or(now_ms, |t| t.physical_ms as i64);
    let mut v = json!({
        "entityId": e.entity_id,
        "isLive": e.is_live,
        "expiryTime": iso(expiry),
        "aliases": { "name": e.aliases.as_ref().map_or("", |a| a.name.as_str()) },
        "ontology": {
            "template": ontology.template().as_str_name(),
            "platformType": platform_name(ontology.platform_type()),
        },
        "milView": {
            "disposition": view.disposition().as_str_name(),
            "environment": view.environment().as_str_name(),
        },
        "provenance": {
            "integrationName": ours(node_id),
            "dataType": "c2-node",
            "sourceUpdateTime": iso(updated.min(now_ms)),
        },
    });
    if let Some(t) = &e.created_time {
        v["createdTime"] = iso(ms(t)).into();
    }
    if let Some(l) = &e.location {
        let p = l.position.unwrap_or_default();
        let (sin, cos) = l.heading_deg.to_radians().sin_cos();
        v["location"] = json!({
            "position": {
                "latitudeDegrees": p.lat_deg,
                "longitudeDegrees": p.lon_deg,
                "altitudeHaeMeters": p.alt_hae_m,
            },
            "velocityEnu": { "e": l.speed_mps * sin, "n": l.speed_mps * cos, "u": 0.0 },
        });
    }
    if let Some(t) = &e.tracked {
        v["tracked"] = json!({
            "trackQualityWrapper": t.quality,
            "sensorHits": t.sensor_hits,
        });
        if let Some(last) = &t.last_measurement_time {
            v["tracked"]["lastMeasurementTime"] = iso(ms(last)).into();
        }
    }
    identity(e, &mut v);
    v
}

/// Who it is beyond its name (IDENTITY_PLAN): the other names it goes by that Lattice has a type for, its
/// transponder codes, its flags and its symbol, in Lattice's own fields.
fn identity(e: &Entity, v: &mut Value) {
    let alt: Vec<Value> = e
        .aliases
        .iter()
        .flat_map(|a| &a.alternate_ids)
        .filter_map(|a| {
            let t = match a.r#type() {
                AltIdType::SerialNumber => "ALT_ID_TYPE_SERIAL_NUMBER",
                AltIdType::Link16TrackNumber => "ALT_ID_TYPE_LINK16_TRACK_NUMBER",
                AltIdType::FlightId => "ALT_ID_TYPE_CALLSIGN",
                // Its own id there, and names Lattice has no type for, stay here.
                _ => return None,
            };
            Some(json!({ "id": a.id, "type": t }))
        })
        .collect();
    if !alt.is_empty() {
        v["aliases"]["alternateIds"] = alt.into();
    }
    if let Some(t) = &e.transponder_codes {
        let reply = |r: InterrogationResponse| match r {
            InterrogationResponse::Unspecified => None,
            r => Some(r.as_str_name()),
        };
        let mut codes = json!({ "mode1": t.mode1, "mode2": t.mode2, "mode3": t.mode3 });
        if let Some(r) = reply(t.mode4_interrogation_response()) {
            codes["mode4InterrogationResponse"] = r.into();
        }
        if let Some(m5) = &t.mode5 {
            codes["mode5"] = json!({ "mode5": m5.mode5, "mode5PlatformId": m5.mode5_platform_id });
            if let Some(r) = reply(m5.mode5_interrogation_response()) {
                codes["mode5"]["mode5InterrogationResponse"] = r.into();
            }
        }
        if let Some(s) = &t.mode_s {
            codes["modeS"] = json!({ "id": s.id, "address": s.address });
        }
        v["transponderCodes"] = codes;
    }
    if let Some(i) = &e.indicators {
        v["indicators"] = json!({
            "simulated": i.simulated,
            "exercise": i.exercise,
            "emergency": i.emergency,
            "starred": i.starred,
        });
    }
    if let Some(s) = e.symbology.as_ref().filter(|s| !s.mil_std_2525c.is_empty()) {
        v["symbology"] = json!({ "milStd2525C": s.mil_std_2525c });
    }
}

/// A Lattice entity as one of ours, keeping its id, or None if it has no id. Whatever Lattice
/// calls it, it comes in as a track: an asset is ours to run, and nothing of Lattice's is.
pub fn from_lattice(v: &Value, now_ms: i64) -> Option<Entity> {
    let id = v["entityId"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 256)?;
    let str_at = |path: &[&str]| {
        path.iter()
            .try_fold(v, |v, k| v.get(k))
            .and_then(Value::as_str)
            .unwrap_or("")
    };
    let num_at = |path: &[&str]| {
        path.iter()
            .try_fold(v, |v, k| v.get(k))
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
    };
    let time_at = |path: &[&str]| parse_iso(str_at(path));
    let updated = time_at(&["provenance", "sourceUpdateTime"]).unwrap_or(now_ms);
    let disposition = Disposition::from_str_name(str_at(&["milView", "disposition"]))
        .unwrap_or(Disposition::Unknown);
    let environment = Environment::from_str_name(str_at(&["milView", "environment"]))
        .unwrap_or(Environment::Unspecified);
    let location = match (
        num_at(&["location", "position", "latitudeDegrees"]),
        num_at(&["location", "position", "longitudeDegrees"]),
    ) {
        (Some(lat), Some(lon)) if lat.abs() <= 90.0 && lon.abs() <= 180.0 => {
            let e = num_at(&["location", "velocityEnu", "e"]).unwrap_or(0.0);
            let n = num_at(&["location", "velocityEnu", "n"]).unwrap_or(0.0);
            Some(Location {
                position: Some(Position {
                    lat_deg: lat,
                    lon_deg: lon,
                    alt_hae_m: num_at(&["location", "position", "altitudeHaeMeters"])
                        .unwrap_or(0.0),
                }),
                heading_deg: e.atan2(n).to_degrees().rem_euclid(360.0),
                speed_mps: e.hypot(n),
            })
        }
        _ => None,
    };
    let quality = num_at(&["tracked", "trackQualityWrapper"]).unwrap_or(15.0);
    Some(Entity {
        entity_id: id.to_string(),
        // JSON leaves out a false; a deletion arrives as its own event.
        is_live: v["isLive"].as_bool().unwrap_or(true),
        expiry_time: Some(timestamp(
            time_at(&["expiryTime"]).unwrap_or(now_ms + EXPIRY_MS),
        )),
        created_time: time_at(&["createdTime"]).map(timestamp),
        provenance: Some(Provenance {
            source_update_time: Some(Hlc {
                physical_ms: updated.max(0) as u64,
                ..Default::default()
            }),
            ..Default::default()
        }),
        ontology: Some(Ontology {
            template: Template::Track as i32,
            platform_type: platform_of(str_at(&["ontology", "platformType"])) as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: str_at(&["aliases", "name"]).chars().take(64).collect(),
            // Its id in Lattice, as another name it goes by (IDENTITY_PLAN step 1).
            alternate_ids: vec![AlternateId {
                id: id.chars().take(128).collect(),
                r#type: AltIdType::LatticeId as i32,
            }],
        }),
        // Its symbol, when Lattice has one (IDENTITY_PLAN step 5).
        symbology: Some(crate::pb::Symbology {
            mil_std_2525c: str_at(&["symbology", "milStd2525C"])
                .chars()
                .take(15)
                .collect(),
        })
        .filter(|s| s.mil_std_2525c.len() == 15),
        mil_view: Some(MilView {
            disposition: disposition as i32,
            environment: environment as i32,
        }),
        location,
        tracked: Some(Tracked {
            quality: quality.clamp(0.0, 15.0) as u32,
            sensor_hits: num_at(&["tracked", "sensorHits"]).unwrap_or(0.0).max(0.0) as u32,
            first_seen_time: time_at(&["createdTime"]).map(timestamp),
            last_measurement_time: Some(timestamp(
                time_at(&["tracked", "lastMeasurementTime"]).unwrap_or(updated),
            )),
            ..Default::default()
        }),
        ..Default::default()
    })
}

/// The newest disposition override on a Lattice entity that someone other than us made: what
/// they set it to, when, and who.
pub fn their_override(v: &Value) -> Option<(Disposition, i64, String)> {
    let list = v["overrides"]["override"].as_array()?;
    list.iter()
        .filter(|o| o["fieldPath"] == DISPOSITION)
        .filter(|o| {
            o["status"]
                .as_str()
                .is_none_or(|s| s == "OVERRIDE_STATUS_APPLIED")
        })
        .filter_map(|o| {
            let by = o["provenance"]["integrationName"].as_str().unwrap_or("");
            if is_ours(by) {
                return None;
            }
            let at = o["provenance"]["sourceUpdateTime"]
                .as_str()
                .or(o["requestTimestamp"].as_str())
                .and_then(parse_iso)?;
            let value = o["maskedFieldValue"]["milView"]["disposition"]
                .as_str()
                .or(v["milView"]["disposition"].as_str())
                .and_then(Disposition::from_str_name)?;
            Some((
                value,
                at,
                if by.is_empty() {
                    "Lattice".into()
                } else {
                    by.into()
                },
            ))
        })
        .max_by_key(|(_, at, _)| *at)
}

/// The body of a disposition override from us, as `who` made it at `at_ms`.
fn override_body(lattice_id: &str, d: Disposition, node_id: &str, who: &str, at_ms: i64) -> Value {
    json!({
        "entity": { "entityId": lattice_id, "milView": { "disposition": d.as_str_name() } },
        "provenance": {
            "integrationName": ours(node_id),
            "dataType": "c2-node",
            "sourceDescription": who,
            "sourceUpdateTime": iso(at_ms),
        },
    })
}

/// Our newest disposition correction on `e`, if any: when, and who made it.
fn our_override(e: &Entity) -> Option<(i64, String)> {
    let o = e
        .overrides
        .as_ref()?
        .overrides
        .iter()
        .find(|o| o.field_path == DISPOSITION)?;
    let p = o.provenance.as_ref()?;
    let at = p
        .source_update_time
        .as_ref()
        .map_or(0, |t| t.physical_ms as i64);
    Some((at, p.integration_name.clone()))
}

/// Why a call failed: the token was refused, which retrying won't change, or anything else.
#[derive(Debug)]
pub enum Failure {
    Unauthorized,
    Other(String),
}

/// A small HTTP/1.1 client for one Lattice environment, keeping its connection open between
/// calls and opening another when it drops.
struct Http {
    tls: Option<tokio_rustls::TlsConnector>,
    host: String,
    port: u16,
    authority: String,
    prefix: String,
    token: String,
    sender: Option<SendRequest<Full<Bytes>>>,
}

impl Http {
    fn new(cfg: &Config) -> Result<Http, String> {
        let uri: Uri = cfg
            .url
            .parse()
            .map_err(|e| format!("bad --lattice-url: {e}"))?;
        let secure = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err("--lattice-url must start with http:// or https://".into()),
        };
        let host = uri.host().ok_or("--lattice-url has no host")?.to_string();
        let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
        let tls = secure.then(|| {
            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.into(),
            };
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let mut config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("ring supports the default versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            tokio_rustls::TlsConnector::from(Arc::new(config))
        });
        Ok(Http {
            tls,
            authority: uri
                .authority()
                .map(|a| a.to_string())
                .unwrap_or(host.clone()),
            host,
            port,
            prefix: uri.path().trim_end_matches('/').to_string(),
            token: cfg.token.clone(),
            sender: None,
        })
    }

    async fn connect(&self) -> Result<SendRequest<Full<Bytes>>, String> {
        let tcp = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|e| e.to_string())?;
        let _ = tcp.set_nodelay(true);
        match &self.tls {
            None => handshake(tcp).await,
            Some(tls) => {
                let name = rustls::pki_types::ServerName::try_from(self.host.clone())
                    .map_err(|e| e.to_string())?;
                handshake(tls.connect(name, tcp).await.map_err(|e| e.to_string())?).await
            }
        }
    }

    /// Sends one request and reads its JSON answer (Null when empty).
    async fn call(
        &mut self,
        method: Method,
        path: &str,
        body: &Value,
        timeout: Duration,
    ) -> Result<Value, Failure> {
        // A kept connection the server has since closed fails at once; one fresh try follows.
        for attempt in 0..2 {
            if self.sender.as_ref().is_none_or(|s| s.is_closed()) {
                self.sender = Some(self.connect().await.map_err(Failure::Other)?);
            }
            let sender = self.sender.as_mut().expect("just set");
            if sender.ready().await.is_err() {
                self.sender = None;
                continue;
            }
            let request = hyper::Request::builder()
                .method(method.clone())
                .uri(format!("{}{path}", self.prefix))
                .header(HOST, &self.authority)
                .header(AUTHORIZATION, format!("Bearer {}", self.token))
                .header(CONTENT_TYPE, "application/json")
                .body(Full::new(Bytes::from(body.to_string())))
                .map_err(|e| Failure::Other(e.to_string()))?;
            let response = match tokio::time::timeout(timeout, sender.send_request(request)).await {
                Err(_) => {
                    self.sender = None;
                    return Err(Failure::Other("timed out".into()));
                }
                Ok(Err(e)) => {
                    self.sender = None;
                    if attempt == 0 {
                        continue;
                    }
                    return Err(Failure::Other(e.to_string()));
                }
                Ok(Ok(r)) => r,
            };
            let status = response.status();
            let bytes = match tokio::time::timeout(timeout, response.into_body().collect()).await {
                Ok(Ok(b)) => b.to_bytes(),
                _ => {
                    self.sender = None;
                    return Err(Failure::Other("the answer was cut off".into()));
                }
            };
            if status == StatusCode::UNAUTHORIZED {
                return Err(Failure::Unauthorized);
            }
            if !status.is_success() {
                return Err(Failure::Other(format!("{method} {path}: {status}")));
            }
            if bytes.is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_slice(&bytes).map_err(|e| Failure::Other(e.to_string()));
        }
        Err(Failure::Other("the connection keeps closing".into()))
    }
}

async fn handshake<T>(io: T) -> Result<SendRequest<Full<Bytes>>, String>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (sender, conn) = http1::handshake(TokioIo::new(io))
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    Ok(sender)
}

/// Logs a failure once when a run of them starts, and the recovery when it ends.
#[derive(Default)]
struct Health {
    failing: bool,
}

impl Health {
    fn failed(&mut self, what: &str, why: &str) {
        if !std::mem::replace(&mut self.failing, true) {
            tracing::warn!(why, "Lattice {what} failed; retrying every 5 s");
        }
    }

    fn ok(&mut self, what: &str) {
        if std::mem::take(&mut self.failing) {
            tracing::info!("Lattice {what} working again");
        }
    }
}

/// Mirrors the picture to and from Lattice until Lattice refuses the token, which is logged once
/// and ends it: a token that is wrong now will be wrong on every retry.
pub async fn run(node: Arc<Node>, cfg: Config) {
    let (out, inbound) = match (Http::new(&cfg), Http::new(&cfg)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            tracing::error!(error = %e, "Lattice adapter not started");
            return;
        }
    };
    tracing::info!(url = %cfg.url, "mirroring the picture to Lattice");
    tokio::select! {
        () = publish(node.clone(), out) => {}
        () = poll(node, inbound) => {}
    }
    tracing::error!(
        "Lattice refused the token (401); the adapter has stopped. Check LATTICE_TOKEN"
    );
}

/// What goes out on the next flush.
#[derive(Default)]
struct Outbox {
    /// Entities by id, as they last were.
    entities: HashMap<String, Entity>,
    /// Disposition overrides by Lattice id: the value, when it was made and by whom.
    overrides: HashMap<String, (Disposition, i64, String)>,
}

/// Sends our assets and tracks to Lattice once a second as they change, and all of them every
/// 30 s so they don't expire there, with our operators' disposition overrides. Returns only when
/// the token is refused.
async fn publish(node: Arc<Node>, mut http: Http) {
    let mut events = node.events.subscribe();
    let mut outbox = Outbox::default();
    // The newest override of ours sent for each entity, so each goes out once.
    let mut sent: HashMap<String, i64> = HashMap::new();
    let mut health = Health::default();
    let mut flush = tokio::time::interval(FLUSH_EVERY);
    let mut refresh = tokio::time::interval(REFRESH_EVERY);
    loop {
        tokio::select! {
            _ = refresh.tick() => {
                for e in node.state.lock().await.store.snapshot() {
                    take(&mut outbox, &mut sent, e, false);
                }
            }
            event = events.recv() => match event {
                Ok(event) => {
                    if let Event::Entity(change) = &*event {
                        let mut e = change.entity.clone();
                        e.is_live &= change.kind != ChangeKind::Deleted;
                        take(&mut outbox, &mut sent, e, true);
                    }
                }
                Err(RecvError::Lagged(_)) => refresh.reset_immediately(),
                Err(RecvError::Closed) => return std::future::pending().await,
            },
            _ = flush.tick() => {
                let now = Node::now_ms();
                let mut failed = None;
                for (_, e) in std::mem::take(&mut outbox.entities) {
                    let body = to_lattice(&e, &node.node_id, now);
                    match http.call(Method::PUT, "/api/v1/entities", &body, CALL_TIMEOUT).await {
                        Err(Failure::Unauthorized) => return,
                        Err(Failure::Other(why)) => failed = Some(why),
                        Ok(_) => {}
                    }
                }
                for (id, (d, at, who)) in std::mem::take(&mut outbox.overrides) {
                    let path = format!("/api/v1/entities/{id}/override/{DISPOSITION}");
                    let body = override_body(&id, d, &node.node_id, &who, at);
                    match http.call(Method::PUT, &path, &body, CALL_TIMEOUT).await {
                        Err(Failure::Unauthorized) => return,
                        Err(Failure::Other(why)) => failed = Some(why),
                        Ok(_) => {}
                    }
                }
                match failed {
                    // What failed comes round again with the next refresh.
                    Some(why) => health.failed("publishing", &why),
                    None => health.ok("publishing"),
                }
            }
        }
    }
}

/// Queues `e` for Lattice: the entity itself unless it came from Lattice, and our operators'
/// newest disposition override on it. Only `changed` entities can carry a new override.
fn take(outbox: &mut Outbox, sent: &mut HashMap<String, i64>, e: Entity, changed: bool) {
    let template = e.ontology.as_ref().map(|o| o.template());
    if !matches!(template, Some(Template::Asset | Template::Track)) {
        return;
    }
    let from_lattice = bridged(&e);
    let lattice_id = match from_lattice {
        true => e
            .entity_id
            .strip_prefix(PREFIX)
            .unwrap_or(&e.entity_id)
            .to_string(),
        false => e.entity_id.clone(),
    };
    if let Some((at, who)) = our_override(&e)
        && changed
        && e.is_live
        // One brought in from Lattice goes no further.
        && who.rsplit('/').next().is_none_or(|c| !c.starts_with(INTEGRATION))
        && sent.get(&lattice_id).is_none_or(|last| at > *last)
    {
        sent.insert(lattice_id.clone(), at);
        let d = e.mil_view.unwrap_or_default().disposition();
        outbox.overrides.insert(lattice_id, (d, at, who));
    }
    if !from_lattice && e.location.is_some() {
        outbox.entities.insert(e.entity_id.clone(), e);
    }
}

/// Follows Lattice's entity events, resuming from the stored session token. Returns only when
/// the token is refused.
async fn poll(node: Arc<Node>, mut http: Http) {
    let mut session = {
        let st = node.state.lock().await;
        st.db
            .meta(SESSION_KEY)
            .ok()
            .flatten()
            .and_then(|b| String::from_utf8(b).ok())
    }
    .unwrap_or_default();
    let mut health = Health::default();
    loop {
        let body = json!({ "sessionToken": session, "batchSize": BATCH });
        let reply = match http
            .call(Method::POST, "/api/v1/entities/events", &body, POLL_TIMEOUT)
            .await
        {
            Ok(reply) => reply,
            Err(Failure::Unauthorized) => return,
            Err(Failure::Other(why)) => {
                health.failed("polling", &why);
                tokio::time::sleep(RETRY_AFTER).await;
                continue;
            }
        };
        health.ok("polling");
        let events = reply["entityEvents"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for event in &events {
            receive(&node, event).await;
        }
        if let Some(next) = reply["sessionToken"].as_str()
            && next != session
        {
            session = next.to_string();
            let st = node.state.lock().await;
            if let Err(e) = st.db.set_meta(SESSION_KEY, session.as_bytes()) {
                tracing::error!(error = %e, "could not keep the Lattice session token");
            }
        }
        // A server that answers at once with nothing isn't holding the poll: don't spin on it.
        if events.is_empty() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

/// Takes one entity event from Lattice. Ours coming back only bring overrides others made on
/// them; Lattice's own become tracks the gateway owns.
async fn receive(node: &Node, event: &Value) {
    let now = Node::now_ms();
    let Some(entity) = from_lattice(&event["entity"], now) else {
        return;
    };
    let integration = event["entity"]["provenance"]["integrationName"]
        .as_str()
        .unwrap_or("");
    let id = match is_ours(integration) {
        true => entity.entity_id.clone(),
        false => format!("{PREFIX}{}", entity.entity_id),
    };
    if !is_ours(integration) {
        let owner = format!("{}/{INTEGRATION}", node.node_id);
        let gone = event["eventType"] == "EVENT_TYPE_DELETED" || !entity.is_live;
        let body = match gone {
            true => Request::DeleteEntity(DeleteEntity {
                entity_id: id.clone(),
            }),
            false => Request::PublishEntity(PublishEntity {
                entity: Some(Entity {
                    entity_id: id.clone(),
                    ..entity
                }),
            }),
        };
        // Refused as stale when it is what we already hold: a snapshot sent again after a lost
        // session token, which is how duplicates are kept out.
        if let Err(why) = node.apply_here(ClientRole::Workload, &owner, body).await {
            tracing::debug!(id, why, "Lattice entity not taken");
        }
        if gone {
            return;
        }
    }
    // Someone in Lattice reclassified it: taken if newer than our own last say on it.
    let Some((to, at, who)) = their_override(&event["entity"]) else {
        return;
    };
    let Some(held) = node.state.lock().await.store.get(&id) else {
        return;
    };
    let mine = our_override(&held).map_or(0, |(at, _)| at);
    if at <= mine || held.mil_view.unwrap_or_default().disposition() == to {
        return;
    }
    let by = format!("{}/{INTEGRATION}:{}", node.node_id, who.replace('/', "-"));
    let correct = Request::OverrideEntity(OverrideEntity {
        entity_id: id.clone(),
        field_path: DISPOSITION.into(),
        value: Some(Entity {
            mil_view: Some(MilView {
                disposition: to as i32,
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    });
    // Applied as the gateway's, which its certificate lets it share, as CoT edits are.
    if let Err(why) = node.apply_here(ClientRole::Operator, &by, correct).await {
        tracing::debug!(id, why, "Lattice override not taken");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Override, Overrides};

    const NOW: i64 = 1_793_196_310_123; // 2026-10-28T14:05:10.123Z

    fn track() -> Entity {
        Entity {
            entity_id: "trk-1".into(),
            is_live: true,
            ontology: Some(Ontology {
                template: Template::Track as i32,
                platform_type: PlatformType::Car as i32,
                ..Default::default()
            }),
            aliases: Some(Aliases {
                name: "TRK-001".into(),
                ..Default::default()
            }),
            mil_view: Some(MilView {
                disposition: Disposition::Hostile as i32,
                environment: Environment::Land as i32,
            }),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: 31.05,
                    lon_deg: -7.92,
                    alt_hae_m: 1200.0,
                }),
                heading_deg: 90.0,
                speed_mps: 10.0,
            }),
            tracked: Some(Tracked {
                quality: 12,
                sensor_hits: 40,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn who_it_is_goes_out_in_lattices_fields() {
        use crate::pb::{Indicators, Mode5, ModeS, TransponderCodes};
        let mut e = track();
        e.aliases.as_mut().unwrap().alternate_ids = vec![
            AlternateId {
                id: "C2-HELI-007".into(),
                r#type: AltIdType::SerialNumber as i32,
            },
            AlternateId {
                id: "uid-1".into(),
                r#type: AltIdType::TakUid as i32,
            },
        ];
        e.transponder_codes = Some(TransponderCodes {
            mode3: 4521,
            mode5: Some(Mode5 {
                mode5_interrogation_response: InterrogationResponse::Correct as i32,
                mode5_platform_id: 712,
                ..Default::default()
            }),
            mode_s: Some(ModeS {
                id: "CNM482".into(),
                address: 0xA1B2C3,
            }),
            ..Default::default()
        });
        e.indicators = Some(Indicators {
            simulated: true,
            ..Default::default()
        });
        let v = to_lattice(&e, "gw-1", NOW);
        assert_eq!(
            v["aliases"]["alternateIds"],
            json!([{ "id": "C2-HELI-007", "type": "ALT_ID_TYPE_SERIAL_NUMBER" }]),
            "a TAK uid has no Lattice type and stays here"
        );
        assert_eq!(v["transponderCodes"]["mode3"], 4521);
        assert_eq!(
            v["transponderCodes"]["mode5"]["mode5InterrogationResponse"],
            "INTERROGATION_RESPONSE_CORRECT"
        );
        assert_eq!(v["transponderCodes"]["modeS"]["address"], 0xA1B2C3);
        assert_eq!(
            v["transponderCodes"].get("mode4InterrogationResponse"),
            None,
            "not asked is left out"
        );
        assert_eq!(v["indicators"]["simulated"], true);
        assert_eq!(v.get("symbology"), None);
        assert_eq!(
            from_lattice(&v, NOW)
                .unwrap()
                .aliases
                .unwrap()
                .alternate_ids[0]
                .r#type(),
            AltIdType::LatticeId,
            "coming in, its Lattice id is kept"
        );
    }

    #[test]
    fn our_entities_go_out_in_lattice_terms_and_come_back_the_same() {
        let v = to_lattice(&track(), "gw-1", NOW);
        assert_eq!(v["provenance"]["integrationName"], "c2/gw-1");
        assert_eq!(v["ontology"]["template"], "TEMPLATE_TRACK");
        assert_eq!(v["ontology"]["platformType"], "Car");
        assert_eq!(v["milView"]["disposition"], "DISPOSITION_HOSTILE");
        assert_eq!(v["location"]["position"]["latitudeDegrees"], 31.05);
        assert_eq!(
            v["expiryTime"], "2026-10-28T14:07:10.123Z",
            "two minutes, refreshed"
        );
        assert!((v["location"]["velocityEnu"]["e"].as_f64().unwrap() - 10.0).abs() < 1e-9);

        let back = from_lattice(&v, NOW).unwrap();
        assert_eq!(back.entity_id, "trk-1");
        assert_eq!(back.ontology.unwrap().platform_type(), PlatformType::Car);
        assert_eq!(back.mil_view.unwrap().disposition(), Disposition::Hostile);
        let l = back.location.unwrap();
        assert!((l.heading_deg - 90.0).abs() < 1e-9 && (l.speed_mps - 10.0).abs() < 1e-9);
        assert_eq!(back.tracked.unwrap().quality, 12);

        let mut gone = track();
        gone.is_live = false;
        let v = to_lattice(&gone, "gw-1", NOW);
        assert_eq!(
            (v["isLive"].as_bool(), v["expiryTime"].as_str()),
            (Some(false), Some("2026-10-28T14:05:10.123Z"))
        );
    }

    #[test]
    fn anything_lattice_calls_an_entity_comes_in_as_a_track() {
        let v = json!({
            "entityId": "abc",
            "ontology": { "template": "TEMPLATE_ASSET", "platformType": "drone" },
            "milView": { "disposition": "DISPOSITION_FRIENDLY" },
            "location": { "position": { "latitudeDegrees": 95.0, "longitudeDegrees": 0.0 } },
        });
        let e = from_lattice(&v, NOW).unwrap();
        let o = e.ontology.unwrap();
        assert_eq!(
            (o.template(), o.platform_type()),
            (Template::Track, PlatformType::Uav)
        );
        assert!(e.location.is_none(), "not a place on Earth");
        assert!(
            e.is_live,
            "JSON leaves out isLive only when false, which a deletion says itself"
        );
        assert_eq!(from_lattice(&json!({ "entityId": "" }), NOW), None);
    }

    #[test]
    fn only_others_overrides_are_taken_and_the_newest_wins() {
        let o = |by: &str, at: &str, d: &str| {
            json!({
                "fieldPath": "mil_view.disposition",
                "status": "OVERRIDE_STATUS_APPLIED",
                "maskedFieldValue": { "milView": { "disposition": d } },
                "provenance": { "integrationName": by, "sourceUpdateTime": at },
            })
        };
        let v = json!({ "overrides": { "override": [
            o("lattice-ui", "2026-10-28T14:00:00Z", "DISPOSITION_NEUTRAL"),
            o("c2/gw-1", "2026-10-28T14:09:00Z", "DISPOSITION_FRIENDLY"),
            o("lattice-ui", "2026-10-28T14:05:00Z", "DISPOSITION_HOSTILE"),
        ] } });
        let (d, at, who) = their_override(&v).unwrap();
        assert_eq!((d, who.as_str()), (Disposition::Hostile, "lattice-ui"));
        assert_eq!(at, parse_iso("2026-10-28T14:05:00Z").unwrap());
        assert_eq!(their_override(&json!({})), None);
    }

    #[test]
    fn what_came_from_lattice_doesnt_go_back() {
        let corrected = |by: &str, at: u64| Overrides {
            overrides: vec![Override {
                field_path: DISPOSITION.into(),
                provenance: Some(Provenance {
                    integration_name: by.into(),
                    source_update_time: Some(Hlc {
                        physical_ms: at,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
            }],
        };
        let mut outbox = Outbox::default();
        let mut sent = HashMap::new();

        // Our track, reclassified here: the entity and the override go out, the override once.
        let mut ours = track();
        ours.overrides = Some(corrected("ops-1/browser", 5));
        take(&mut outbox, &mut sent, ours.clone(), true);
        take(&mut outbox, &mut sent, ours, true);
        assert!(outbox.entities.contains_key("trk-1"));
        assert_eq!(outbox.overrides["trk-1"].0, Disposition::Hostile);
        outbox.overrides.clear();
        let mut ours = track();
        ours.overrides = Some(corrected("ops-1/browser", 5));
        take(&mut outbox, &mut sent, ours, true);
        assert!(outbox.overrides.is_empty(), "already sent");

        // Lattice's track: never the entity; our operator's override goes out under its own id.
        let mut theirs = track();
        theirs.entity_id = "lattice-abc".into();
        theirs.provenance = Some(Provenance {
            integration_name: "gw-1/lattice".into(),
            ..Default::default()
        });
        theirs.overrides = Some(corrected("ops-1/browser", 9));
        take(&mut outbox, &mut sent, theirs.clone(), true);
        assert!(!outbox.entities.contains_key("lattice-abc"));
        assert!(outbox.overrides.contains_key("abc"));

        // An override that came from Lattice itself stays here.
        outbox.overrides.clear();
        theirs.overrides = Some(corrected("gw-1/lattice:lattice-ui", 20));
        take(&mut outbox, &mut sent, theirs, true);
        assert!(outbox.overrides.is_empty());
    }
}
