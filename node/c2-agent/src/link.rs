//! The agent's connection to its node: the same client API the browser uses (ARCHITECTURE.md §9),
//! as `CLIENT_ROLE_AGENT`. It keeps the picture current, answers requests by id, and hands on the
//! operators' asks. A lost connection ends the agent; its launcher starts it again, as a node's does.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use c2_node::pb::{
    AgentAuthority, AgentDecision, AgentEvent, AgentJobs, AgentReport, AgentRequest, AgentSteer,
    ClientMessage, ClientRole, EventType, Hello, ServerMessage, Subscribe, client_message::Body,
    server_message::Body as Down,
};
use futures_util::{SinkExt, StreamExt};
use prost::Message as _;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

use crate::picture::Picture;

/// How long a request waits for the node's answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(15);
/// How long one that plans a route waits: an order (planned on its asset's node, waiting up to 30 s on the mesh and
/// its own budget), a route asked for, a sweep (up to 30 s a point, on the cores) or a reach. The node answers
/// meanwhile from beside the connection, so nothing else waits on it.
const PLANNED_WITHIN: Duration = Duration::from_secs(240);

fn within(body: &Body) -> Duration {
    use c2_node::pb::query::Body as Q;
    match body {
        Body::CreateTask(_) => PLANNED_WITHIN,
        Body::Query(q) if matches!(q.body, Some(Q::PlanRoute(_) | Q::PlanSweep(_) | Q::Reach(_) | Q::PriceOrder(_))) => PLANNED_WITHIN,
        // Priced: each candidate's node plans its bid (FLEET_PLAN step 1).
        Body::Query(q) if matches!(&q.body, Some(Q::WhoCan(w)) if w.priced) => PLANNED_WITHIN,
        _ => ANSWER_WITHIN,
    }
}

type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<Down>>>>;

/// What operators send the agent through the node: an ask, or steering of their jobs.
pub enum Inbound {
    Ask(AgentRequest),
    Steer(AgentSteer),
}

#[derive(Clone)]
pub struct Link {
    out: mpsc::UnboundedSender<ClientMessage>,
    pending: Pending,
    next: Arc<AtomicU64>,
    pub picture: Arc<Mutex<Picture>>,
    /// The node's own address over HTTP, for its object store: `http://host:port`.
    pub http: String,
    /// The node's role, as it said on welcome.
    pub role: String,
}

impl Link {
    /// Connects, says hello as the node's agent and subscribes to everything. Fails if the node
    /// turns it away (another agent already serves it). Asks and steering arrive on the returned
    /// channel; it closes when the connection does.
    pub async fn connect(
        url: &str,
        model: &str,
        authority: AgentAuthority,
        qualification: &str,
        score: (u32, u32),
    ) -> Result<(Link, mpsc::UnboundedReceiver<Inbound>), String> {
        let (ws, _) = connect_async(url)
            .await
            .map_err(|e| format!("can't reach {url}: {e}"))?;
        let (mut sink, mut stream) = ws.split();
        let hello = ClientMessage {
            request_id: String::new(),
            body: Some(Body::Hello(Hello {
                role: ClientRole::Agent as i32,
                name: "agent".into(),
                model: model.into(),
                authority: authority as i32,
                qualification: qualification.into(),
                score: score.0,
                total: score.1,
            })),
            on_behalf_of: String::new(),
        };
        sink.send(Message::Binary(hello.encode_to_vec().into()))
            .await
            .map_err(|e| e.to_string())?;
        let welcome = match next(&mut stream).await {
            Some(Down::Welcome(w)) => w,
            Some(Down::Rejected(r)) => return Err(r.reason),
            _ => return Err("the node didn't welcome the agent".into()),
        };

        let (out, mut outbox) = mpsc::unbounded_channel::<ClientMessage>();
        tokio::spawn(async move {
            while let Some(m) = outbox.recv().await {
                if sink
                    .send(Message::Binary(m.encode_to_vec().into()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });

        let link = Link {
            out,
            pending: Arc::default(),
            next: Arc::default(),
            picture: Arc::new(Mutex::new(Picture {
                home: welcome.node_id.clone(),
                // An asset's node is cut off until it hears an operator's: its peers come with the subscription.
                cut_off_since: (welcome.role == "asset").then(crate::picture::now_ms),
                ..Default::default()
            })),
            role: welcome.role,
            http: url
                .replacen("ws://", "http://", 1)
                .replacen("wss://", "https://", 1)
                .trim_end_matches("/api")
                .to_string(),
        };
        let (asks, asked) = mpsc::unbounded_channel();
        let (picture, pending) = (link.picture.clone(), link.pending.clone());
        let asset_node = link.role == "asset";
        tokio::spawn(async move {
            while let Some(body) = next(&mut stream).await {
                take(body, &picture, &pending, &asks, asset_node);
            }
            tracing::warn!("the node closed the connection");
        });

        let sub = Subscribe {
            tasks: true,
            alerts: true,
            rate_limit_ms: 1000,
            ..Default::default()
        };
        link.request(Body::Subscribe(sub)).await?;
        Ok((link, asked))
    }

    /// Sends a request and waits for its answer: Accepted, a reply, or the reason it was refused.
    pub async fn request(&self, body: Body) -> Result<Down, String> {
        self.request_for(body, "").await
    }

    /// As `request`, for the operator `asker`: how the agent makes a change, which the node takes
    /// only for an operator and records as both.
    pub async fn request_for(&self, body: Body, asker: &str) -> Result<Down, String> {
        let id = format!("a{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        self.pending.lock().expect("pending").insert(id.clone(), tx);
        let wait = within(&body);
        let m = ClientMessage {
            request_id: id.clone(),
            body: Some(body),
            on_behalf_of: asker.to_string(),
        };
        if self.out.send(m).is_err() {
            return Err("not connected to the node".into());
        }
        let answer = tokio::time::timeout(wait, rx).await;
        self.pending.lock().expect("pending").remove(&id);
        match answer {
            Ok(Ok(Down::Rejected(r))) => Err(r.reason),
            Ok(Ok(d)) => Ok(d),
            Ok(Err(_)) => Err("not connected to the node".into()),
            Err(_) => Err("the node didn't answer".into()),
        }
    }

    /// Starts listening for the asker's decision on a proposal: before the proposal goes out, so a
    /// quick decision can't be missed.
    pub fn expect_decision(&self, proposal_id: &str) -> oneshot::Receiver<Down> {
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .expect("pending")
            .insert(format!("decision:{proposal_id}"), tx);
        rx
    }

    /// The decision listened for, or `None` after `within`.
    pub async fn decision(
        &self,
        proposal_id: &str,
        rx: oneshot::Receiver<Down>,
        within: Duration,
    ) -> Option<AgentDecision> {
        let key = format!("decision:{proposal_id}");
        let got = tokio::time::timeout(within, rx).await;
        self.pending.lock().expect("pending").remove(&key);
        match got {
            Ok(Ok(Down::AgentDecision(d))) => Some(d),
            _ => None,
        }
    }

    /// Tells the asker's clients one step of their conversation.
    pub async fn report(&self, event: AgentEvent) {
        let body = Body::AgentReport(AgentReport {
            event: Some(event),
            jobs: None,
        });
        if let Err(why) = self.request(body).await {
            tracing::warn!(%why, "a report didn't reach the node");
        }
    }

    /// Tells an asker's clients how their jobs stand.
    pub async fn report_jobs(&self, jobs: AgentJobs) {
        let body = Body::AgentReport(AgentReport {
            event: None,
            jobs: Some(jobs),
        });
        if let Err(why) = self.request(body).await {
            tracing::warn!(%why, "the jobs didn't reach the node");
        }
    }
}

async fn next<S>(stream: &mut S) -> Option<Down>
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        match stream.next().await? {
            Ok(Message::Binary(b)) => {
                if let Some(body) = ServerMessage::decode(&b[..]).ok().and_then(|m| m.body) {
                    return Some(body);
                }
            }
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

fn take(
    body: Down,
    picture: &Mutex<Picture>,
    pending: &Pending,
    asks: &mpsc::UnboundedSender<Inbound>,
    asset_node: bool,
) {
    let answer = |id: &str, body: Down| {
        if let Some(tx) = pending.lock().expect("pending").remove(id) {
            let _ = tx.send(body);
        }
    };
    match body {
        Down::EntityEvent(e) => {
            let deleted = e.r#type() == EventType::Deleted;
            let Some(entity) = e.entity else { return };
            let mut p = picture.lock().expect("picture");
            if deleted {
                p.entities.remove(&entity.entity_id);
            } else {
                p.entities.insert(entity.entity_id.clone(), entity);
            }
        }
        Down::TaskEvent(e) => {
            if let Some(t) = e.task {
                picture
                    .lock()
                    .expect("picture")
                    .tasks
                    .insert(t.task_id.clone(), t);
            }
        }
        Down::AlertEvent(e) => {
            if let Some(a) = e.alert {
                picture
                    .lock()
                    .expect("picture")
                    .alerts
                    .insert(a.alert_id.clone(), a);
            }
        }
        Down::PeerEvent(e) => {
            picture.lock().expect("picture").peer(
                &e.node_id,
                &e.role,
                e.up && !e.revoked,
                asset_node,
            );
        }
        Down::AgentRequest(r) => {
            let _ = asks.send(Inbound::Ask(r));
        }
        Down::AgentSteer(s) => {
            let _ = asks.send(Inbound::Steer(s));
        }
        Down::Accepted(ref a) => answer(&a.request_id.clone(), body),
        Down::Rejected(ref r) => answer(&r.request_id.clone(), body),
        Down::QueryReply(ref q) => answer(&q.request_id.clone(), body),
        Down::HistoryReply(ref h) => answer(&h.request_id.clone(), body),
        Down::AgentDecision(ref d) => answer(&format!("decision:{}", d.proposal_id), body),
        _ => {}
    }
}
