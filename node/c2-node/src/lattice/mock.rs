//! A stand-in Lattice environment, in memory, for the adapter to be built and tested against: the
//! three REST endpoints it uses, the same bearer-token check, and a few entities of its own that
//! move. `GET /api/v1/entities` lists everything it holds, which real Lattice doesn't offer this
//! way; it is here so a person or a test can see what arrived.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{post, put};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use crate::cot::{iso, parse_iso};
use crate::node::Node;

/// How long a poll is held when nothing has happened. Lattice holds it for minutes; a mock
/// answers sooner so tests don't wait.
const HOLD: Duration = Duration::from_secs(2);
/// Where the mock's own entities move: by the demo.
const CENTER: (f64, f64) = (31.052, -7.912);

#[derive(Default)]
struct Inner {
    token: String,
    /// Live entities by id.
    entities: BTreeMap<String, Value>,
    /// Every change, numbered: (seq, event type, entity).
    log: Vec<(u64, &'static str, Value)>,
    seq: u64,
    /// Changes when the mock starts, so a session token from another run is unknown here.
    epoch: String,
    snapshots: u32,
    refused: u32,
}

/// The mock, shareable with whoever wants to look inside it.
#[derive(Clone)]
pub struct Mock {
    inner: Arc<Mutex<Inner>>,
    changed: Arc<Notify>,
}

impl Mock {
    pub fn new(token: &str) -> Mock {
        let epoch = format!("{:x}", Node::now_ms());
        Mock {
            inner: Arc::new(Mutex::new(Inner {
                token: token.to_string(),
                epoch,
                ..Default::default()
            })),
            changed: Arc::new(Notify::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The entity as held, if it is.
    pub fn entity(&self, id: &str) -> Option<Value> {
        self.lock().entities.get(id).cloned()
    }

    /// Every entity held.
    pub fn entities(&self) -> Vec<Value> {
        self.lock().entities.values().cloned().collect()
    }

    /// How many polls have started from nothing and been sent everything.
    pub fn snapshots(&self) -> u32 {
        self.lock().snapshots
    }

    /// How many requests were refused for their token.
    pub fn refused(&self) -> u32 {
        self.lock().refused
    }

    /// Publishes an entity, as an integration would.
    pub fn publish(&self, mut e: Value) {
        let mut m = self.lock();
        let id = e["entityId"].as_str().unwrap_or("").to_string();
        if e["isLive"] == false {
            if let Some(gone) = m.entities.remove(&id) {
                m.record("EVENT_TYPE_DELETED", gone);
            }
        } else {
            // Overrides belong to Lattice, not to the publisher: they outlive each publish.
            if let Some(held) = m.entities.get(&id) {
                if let Some(o) = held.get("overrides") {
                    if let Some(d) = held["milView"]["disposition"].as_str() {
                        e["milView"]["disposition"] = d.into();
                    }
                    e["overrides"] = o.clone();
                }
            }
            let kind = match m.entities.contains_key(&id) {
                true => "EVENT_TYPE_UPDATE",
                false => "EVENT_TYPE_CREATED",
            };
            m.entities.insert(id, e.clone());
            m.record(kind, e);
        }
        drop(m);
        self.changed.notify_waiters();
    }

    /// Sets an entity's disposition as an override, as a Lattice operator would, with `by` as the
    /// override's integration. False if it isn't held.
    pub fn override_disposition(&self, id: &str, disposition: &str, by: &Value) -> bool {
        let mut m = self.lock();
        let Some(mut e) = m.entities.get(id).cloned() else {
            return false;
        };
        let now = iso(Node::now_ms());
        let mut provenance = by.clone();
        if provenance["sourceUpdateTime"].is_null() {
            provenance["sourceUpdateTime"] = now.clone().into();
        }
        e["milView"]["disposition"] = disposition.into();
        let mut list: Vec<Value> = e["overrides"]["override"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        list.retain(|o| o["fieldPath"] != "mil_view.disposition");
        list.push(json!({
            "requestId": format!("ovr-{}", m.seq + 1),
            "fieldPath": "mil_view.disposition",
            "maskedFieldValue": { "entityId": id, "milView": { "disposition": disposition } },
            "status": "OVERRIDE_STATUS_APPLIED",
            "type": "OVERRIDE_TYPE_LIVE",
            "provenance": provenance,
            "requestTimestamp": now,
        }));
        e["overrides"] = json!({ "override": list });
        m.entities.insert(id.to_string(), e.clone());
        m.record("EVENT_TYPE_UPDATE", e);
        drop(m);
        self.changed.notify_waiters();
        true
    }

    /// Serves the API on `listener` until dropped. With `movers`, three entities of the mock's own
    /// go round the demo area, updated every second.
    pub async fn serve(self, listener: TcpListener, movers: bool) {
        if movers {
            tokio::spawn(self.clone().move_own());
        }
        tokio::spawn(self.clone().expire());
        let app = Router::new()
            .route("/api/v1/entities", put(put_entity).get(list))
            .route("/api/v1/entities/events", post(events))
            .route("/api/v1/entities/{id}/override/{field}", put(put_override))
            .with_state(self);
        if let Err(e) = axum::serve(listener, app).await {
            tracing::error!(error = %e, "Lattice mock stopped");
        }
    }

    /// Drops what has passed its expiry time, as Lattice does, once a second.
    async fn expire(self) {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            let now = Node::now_ms();
            let mut m = self.lock();
            let gone: Vec<String> = m
                .entities
                .iter()
                .filter(|(_, e)| {
                    e["expiryTime"]
                        .as_str()
                        .and_then(parse_iso)
                        .is_some_and(|t| t <= now)
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in &gone {
                if let Some(e) = m.entities.remove(id) {
                    m.record("EVENT_TYPE_DELETED", e);
                }
            }
            drop(m);
            if !gone.is_empty() {
                self.changed.notify_waiters();
            }
        }
    }

    async fn move_own(self) {
        let own = [
            (
                "mock-1",
                "RAVEN-7",
                "UAV",
                "DISPOSITION_SUSPICIOUS",
                "ENVIRONMENT_AIR",
                0.006,
                2400.0,
            ),
            (
                "mock-2",
                "BOXER-2",
                "Vehicle",
                "DISPOSITION_UNKNOWN",
                "ENVIRONMENT_LAND",
                0.009,
                0.0,
            ),
            (
                "mock-3",
                "MULE-4",
                "Car",
                "DISPOSITION_NEUTRAL",
                "ENVIRONMENT_LAND",
                0.012,
                0.0,
            ),
        ];
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        for step in 0u32.. {
            tick.tick().await;
            let now = Node::now_ms();
            for (i, (id, name, platform, disposition, environment, r, alt)) in
                own.iter().enumerate()
            {
                let a = f64::from(step) * 0.02 + i as f64 * 2.1;
                let lat = CENTER.0 + r * a.cos();
                let lon = CENTER.1 + r * 1.17 * a.sin();
                // Tangent to the circle, about 13 m/s per 0.006° of radius.
                let speed = r * 2200.0;
                self.publish(json!({
                    "entityId": id,
                    "isLive": true,
                    "createdTime": iso(now - i64::from(step) * 1000),
                    "expiryTime": iso(now + 60_000),
                    "aliases": { "name": name },
                    "ontology": { "template": "TEMPLATE_TRACK", "platformType": platform },
                    "milView": { "disposition": disposition, "environment": environment },
                    "location": {
                        "position": {
                            "latitudeDegrees": lat,
                            "longitudeDegrees": lon,
                            "altitudeHaeMeters": if *alt > 0.0 { *alt } else { 1500.0 },
                        },
                        "velocityEnu": { "e": speed * a.cos(), "n": -speed * a.sin(), "u": 0.0 },
                    },
                    "tracked": { "trackQualityWrapper": 12, "sensorHits": step, "lastMeasurementTime": iso(now) },
                    "provenance": {
                        "integrationName": "mock-radar",
                        "dataType": "radar",
                        "sourceUpdateTime": iso(now),
                    },
                }));
            }
        }
    }
}

impl Inner {
    fn record(&mut self, kind: &'static str, entity: Value) {
        self.seq += 1;
        let seq = self.seq;
        self.log.push((seq, kind, entity));
        // Enough to resume from; a client further behind starts over, as Lattice's would.
        if self.log.len() > 10_000 {
            self.log.drain(..5_000);
        }
    }

    fn allowed(&mut self, headers: &HeaderMap) -> bool {
        let want = format!("Bearer {}", self.token);
        let ok = headers
            .get("authorization")
            .is_some_and(|v| v.as_bytes() == want.as_bytes());
        self.refused += u32::from(!ok);
        ok
    }
}

type Reply = (StatusCode, Json<Value>);

fn refused() -> Reply {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "message": "unauthorized" })),
    )
}

async fn put_entity(State(mock): State<Mock>, headers: HeaderMap, Json(e): Json<Value>) -> Reply {
    if !mock.lock().allowed(&headers) {
        return refused();
    }
    if e["entityId"].as_str().is_none_or(str::is_empty) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "message": "entityId is required" })),
        );
    }
    mock.publish(e.clone());
    (StatusCode::OK, Json(e))
}

async fn put_override(
    State(mock): State<Mock>,
    Path((id, field)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Reply {
    if !mock.lock().allowed(&headers) {
        return refused();
    }
    if field != "mil_view.disposition" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "message": "not overridable here" })),
        );
    }
    let Some(d) = body["entity"]["milView"]["disposition"].as_str() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "message": "no disposition" })),
        );
    };
    match mock.override_disposition(&id, d, &body["provenance"]) {
        true => (
            StatusCode::OK,
            Json(json!({ "status": "OVERRIDE_STATUS_APPLIED" })),
        ),
        false => (
            StatusCode::NOT_FOUND,
            Json(json!({ "message": "no such entity" })),
        ),
    }
}

async fn list(State(mock): State<Mock>, headers: HeaderMap) -> Reply {
    if !mock.lock().allowed(&headers) {
        return refused();
    }
    (StatusCode::OK, Json(json!({ "entities": mock.entities() })))
}

/// The long poll: everything since the session token, waiting up to `HOLD` for something; with
/// no token, or one from another run, every live entity as pre-existing.
async fn events(State(mock): State<Mock>, headers: HeaderMap, Json(body): Json<Value>) -> Reply {
    if !mock.lock().allowed(&headers) {
        return refused();
    }
    let batch = body["batchSize"].as_u64().unwrap_or(100).clamp(1, 2000) as usize;
    let token = body["sessionToken"].as_str().unwrap_or("");
    let deadline = tokio::time::Instant::now() + HOLD;
    loop {
        let changed = mock.changed.notified();
        {
            let mut m = mock.lock();
            let after = token
                .split_once(':')
                .filter(|(epoch, _)| *epoch == m.epoch)
                .and_then(|(_, seq)| seq.parse::<u64>().ok())
                // Fallen out of the log: start over.
                .filter(|seq| m.log.first().is_none_or(|(first, _, _)| *first <= seq + 1));
            let Some(after) = after else {
                m.snapshots += 1;
                let now = iso(Node::now_ms());
                let all: Vec<Value> = m
                    .entities
                    .values()
                    .map(|e| json!({ "eventType": "EVENT_TYPE_PREEXISTING", "time": now, "entity": e }))
                    .collect();
                let token = format!("{}:{}", m.epoch, m.seq);
                return (
                    StatusCode::OK,
                    Json(json!({ "sessionToken": token, "entityEvents": all })),
                );
            };
            let next: Vec<&(u64, &str, Value)> = m
                .log
                .iter()
                .filter(|(seq, _, _)| *seq > after)
                .take(batch)
                .collect();
            if !next.is_empty() || tokio::time::Instant::now() >= deadline {
                let last = next.last().map_or(after, |(seq, _, _)| *seq);
                let now = iso(Node::now_ms());
                let events: Vec<Value> = next
                    .iter()
                    .map(|(_, kind, e)| json!({ "eventType": kind, "time": now, "entity": e }))
                    .collect();
                let token = format!("{}:{last}", m.epoch);
                return (
                    StatusCode::OK,
                    Json(json!({ "sessionToken": token, "entityEvents": events })),
                );
            }
        }
        let _ = tokio::time::timeout_at(deadline, changed).await;
    }
}
