//! The node's shared state and its event bus.
//!
//! Every mutation takes the lock, changes the state and sends its events while still holding the
//! lock. A subscriber takes the lock, reads the snapshot and subscribes to the bus before
//! releasing it, so between its snapshot and the live events there is no gap and no duplicate.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{Mutex, broadcast};

use crate::alerts::Alerts;
use crate::hlc::Clock;
use crate::pb::{Alert, ClientRole, Provenance, Template, client_message::Body as Request};
use crate::store::{self, Store};
use crate::tasks::{self, Tasks};

/// How far a client may fall behind before it is cut off and must resubscribe.
pub const EVENT_CAPACITY: usize = 4096;

#[derive(Debug, Clone)]
pub enum Event {
    Entity(store::Change),
    Task(tasks::TaskChange),
    Alert { alert: Alert, created: bool },
}

pub struct State {
    pub clock: Clock,
    pub store: Store,
    pub tasks: Tasks,
    pub alerts: Alerts,
}

pub struct Node {
    pub node_id: String,
    pub state: Mutex<State>,
    pub events: broadcast::Sender<Arc<Event>>,
}

impl Node {
    pub fn new(node_id: impl Into<String>) -> Arc<Node> {
        let node_id = node_id.into();
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        Arc::new(Node {
            state: Mutex::new(State {
                clock: Clock::new(node_id.clone()),
                store: Store::new(),
                tasks: Tasks::new(),
                alerts: Alerts::new(),
            }),
            node_id,
            events,
        })
    }

    /// Applies one request from a client. Returns the id of what it touched, or the reason it
    /// was refused.
    pub async fn apply(
        &self,
        role: ClientRole,
        owner: &str,
        body: Request,
    ) -> Result<String, String> {
        let mut guard = self.state.lock().await;
        let st = &mut *guard;
        let operator = role == ClientRole::Operator;
        let denied = || "not allowed for this role".to_string();
        let send = |event: Event| {
            // No receivers is fine.
            let _ = self.events.send(Arc::new(event));
        };
        match body {
            Request::PublishEntity(p) => {
                let entity = p.entity.ok_or("no entity")?;
                let template = entity.ontology.as_ref().map(|o| o.template());
                if operator && template != Some(Template::Geo) {
                    return Err(denied());
                }
                if let Some(t) = entity
                    .provenance
                    .as_ref()
                    .and_then(|p| p.source_update_time.as_ref())
                {
                    st.clock.observe(t);
                }
                let id = entity.entity_id.clone();
                let now = st.clock.now();
                let change = st
                    .store
                    .publish(owner, entity, now)
                    .map_err(|e| e.to_string())?;
                send(Event::Entity(change));
                Ok(id)
            }
            Request::DeleteEntity(d) => {
                let change = st
                    .store
                    .delete(owner, &d.entity_id)
                    .map_err(|e| e.to_string())?;
                send(Event::Entity(change));
                Ok(d.entity_id)
            }
            Request::OverrideEntity(o) => {
                if !operator {
                    return Err(denied());
                }
                let value = o.value.ok_or("no value")?;
                let by = provenance(&mut st.clock, owner);
                let change = st
                    .store
                    .override_field(&o.entity_id, &o.field_path, value, by)
                    .map_err(|e| e.to_string())?;
                send(Event::Entity(change));
                Ok(o.entity_id)
            }
            Request::CreateTask(c) => {
                if !operator {
                    return Err(denied());
                }
                let spec = c.spec.ok_or("no order")?;
                let by = provenance(&mut st.clock, owner);
                let changes = st
                    .tasks
                    .create(&c.assignee_id, spec, by)
                    .map_err(|e| e.to_string())?;
                let id = changes
                    .last()
                    .map(|c| c.task.task_id.clone())
                    .unwrap_or_default();
                for change in changes {
                    send(Event::Task(change));
                }
                Ok(id)
            }
            Request::CancelTask(c) => {
                if !operator {
                    return Err(denied());
                }
                let change = st.tasks.cancel(&c.task_id).map_err(|e| e.to_string())?;
                send(Event::Task(change));
                Ok(c.task_id)
            }
            Request::UpdateTask(u) => {
                if operator {
                    return Err(denied());
                }
                let task = u.task.ok_or("no task")?;
                let change = st.tasks.update(task).map_err(|e| e.to_string())?;
                let id = change.task.task_id.clone();
                send(Event::Task(change));
                Ok(id)
            }
            Request::PublishAlert(p) => {
                if operator {
                    return Err(denied());
                }
                let alert = p.alert.ok_or("no alert")?;
                let (alert, created) = st.alerts.publish(alert);
                let id = alert.alert_id.clone();
                send(Event::Alert { alert, created });
                Ok(id)
            }
            Request::AcknowledgeAlert(a) => {
                if !operator {
                    return Err(denied());
                }
                let alert = st.alerts.acknowledge(&a.alert_id)?;
                send(Event::Alert {
                    alert,
                    created: false,
                });
                Ok(a.alert_id)
            }
            Request::Hello(_) | Request::Subscribe(_) => Err("not a request".into()),
        }
    }

    /// Wall time in milliseconds, for expiry.
    pub fn now_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}

fn provenance(clock: &mut Clock, owner: &str) -> Provenance {
    Provenance {
        source_node_id: clock.node_id().to_string(),
        integration_name: owner.to_string(),
        source_update_time: Some(clock.now()),
        ..Default::default()
    }
}

/// Removes expired entities once a second and announces each as deleted.
pub fn spawn_expiry(node: Arc<Node>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            let mut st = node.state.lock().await;
            for change in st.store.expire(Node::now_ms()) {
                let _ = node.events.send(Arc::new(Event::Entity(change)));
            }
        }
    });
}
