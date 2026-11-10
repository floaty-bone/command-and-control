//! The task manager: orders and where they have got to (ARCHITECTURE.md §6).
//!
//! The node creates an order, replaces an asset's live one when it's given a new one, and routes a
//! stop request. From then on the asset, as the agent, reports each step back with a higher
//! `status_version`; anything older is refused, and an order that has ended never changes again.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use crate::pb::{
    DeliveryState, Hlc, Provenance, Task, TaskError, TaskErrorCode, TaskLogEntry, TaskLogKind,
    TaskSpec, TaskStatus, task_spec,
};

/// How many entries an order's history keeps: the first (who gave it) and the latest.
const HISTORY_KEPT: usize = 32;

/// Who is acting on an order, and when, for its history.
#[derive(Debug, Clone, Default)]
pub struct Stamp {
    /// "<node>/<client>" for an operator or agent, a node id for the node acting itself.
    pub by: String,
    pub at: Hlc,
}

/// Adds an entry to an order's history, keeping the first and the latest.
fn log(task: &mut Task, kind: TaskLogKind, stamp: &Stamp, detail: impl Into<String>) {
    let status = match kind {
        TaskLogKind::Status => task.status,
        _ => TaskStatus::Unspecified as i32,
    };
    task.history.push(TaskLogEntry {
        kind: kind as i32,
        by: stamp.by.clone(),
        time: Some(stamp.at.clone()),
        status,
        detail: detail.into(),
        cut_off: false,
    });
    if task.history.len() > HISTORY_KEPT {
        task.history.remove(1);
    }
}

/// How long a finished order is kept before the node forgets it.
pub const RETENTION: Duration = Duration::from_secs(60 * 60);

/// How far ahead an order may be given for (REWORK_PLAN, decided with the user).
pub const MAX_AHEAD_MS: i64 = 7 * 24 * 3600 * 1000;

/// A time as a history entry says it, in UTC to the minute, "2026-11-02T06:00Z", so any client can
/// read it back and show it in its own zone.
pub fn utc_minute(ms: i64) -> String {
    let secs = ms.div_euclid(1_000);
    let days = secs.div_euclid(86_400);
    let (h, m) = (secs.rem_euclid(86_400) / 3_600, secs.rem_euclid(3_600) / 60);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}Z")
}

/// How long an order stays worth delivering to an asset that can't be reached, by what it asks.
/// A move is still worth making late; an engage against a track that has since moved on is not.
pub fn delivery_window(spec: &TaskSpec) -> Duration {
    match spec.spec {
        Some(task_spec::Spec::Engage(_)) => Duration::from_secs(60),
        Some(task_spec::Spec::Investigate(_)) => Duration::from_secs(120),
        _ => Duration::from_secs(5 * 60),
    }
}

pub fn timestamp(ms: i64) -> prost_types::Timestamp {
    prost_types::Timestamp {
        seconds: ms.div_euclid(1_000),
        nanos: (ms.rem_euclid(1_000) * 1_000_000) as i32,
    }
}

pub fn ms(t: &prost_types::Timestamp) -> i64 {
    t.seconds * 1_000 + i64::from(t.nanos) / 1_000_000
}

/// Whether an order is waiting to reach its asset.
pub fn is_pending(task: &Task) -> bool {
    task.delivery_state() == DeliveryState::Pending && !is_terminal(task.status())
}

/// What a new order says about itself, beyond its asset and spec.
#[derive(Debug, Clone, Default)]
pub struct NewOrder {
    /// The id it was shown under while an operator's node held it; empty to number it here.
    pub id: String,
    pub now_ms: i64,
    pub deliver_before_ms: i64,
    /// Whether the asset is in contact, so it has the order at once.
    pub delivered: bool,
    /// For a member's share of an order to a team: that order, and the team.
    pub parent_task_id: String,
    pub team_id: String,
    /// An order for later: when it starts. It waits as Scheduled until then.
    pub start_ms: Option<i64>,
    /// When it ends if it hasn't by itself.
    pub complete_before_ms: Option<i64>,
    /// Said with its Given entry: why this asset, when it isn't the one asked for.
    pub note: String,
    /// What its route is planned for, and the route (ROUTE_PLANNING_PLAN step 1.2).
    pub plan: Option<crate::pb::PlanRequest>,
    pub route: Option<crate::pb::Route>,
}

/// Something that changed, as subscribers should now see it.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskChange {
    pub created: bool,
    pub task: Task,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskRejection {
    UnknownTask,
    Ended,
    StaleVersion {
        held: u64,
    },
    NotAssignee,
    NoSpec,
    /// It has started, so it can no longer be moved.
    Started,
    /// The times asked for can't be: why.
    Time(&'static str),
}

impl std::fmt::Display for TaskRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TaskRejection::UnknownTask => write!(f, "no such task"),
            TaskRejection::Ended => write!(f, "the task has already ended"),
            TaskRejection::StaleVersion { held } => {
                write!(f, "status version not newer than {held}")
            }
            TaskRejection::NotAssignee => write!(f, "a task's assignee can't change"),
            TaskRejection::NoSpec => write!(f, "the task has no order in it"),
            TaskRejection::Started => write!(f, "It has started: stop it or give a new order"),
            TaskRejection::Time(why) => write!(f, "{why}"),
        }
    }
}

/// Whether a status is one an order never leaves.
pub fn is_terminal(status: TaskStatus) -> bool {
    matches!(
        status,
        TaskStatus::DoneOk | TaskStatus::DoneNotOk | TaskStatus::Replaced
    )
}

#[derive(Default)]
pub struct Tasks {
    by_id: HashMap<String, Task>,
    /// Ids in the order they were created, so lists don't reshuffle.
    order: Vec<String>,
    /// Orders created so far, for TASK-001 numbering.
    issued: u64,
    /// Orders waiting to reach their asset, so checking for them costs nothing when there are none.
    pending: HashSet<String>,
    /// When each order ended, as this node saw it, for forgetting it later.
    ended_ms: HashMap<String, i64>,
}

impl Tasks {
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts back tasks read from storage, oldest first, and the counter numbering continues from.
    pub fn restore(tasks: Vec<Task>, issued: u64) -> Self {
        let mut t = Tasks {
            issued,
            ..Default::default()
        };
        for task in tasks {
            if is_pending(&task) {
                t.pending.insert(task.task_id.clone());
            }
            t.order.push(task.task_id.clone());
            t.by_id.insert(task.task_id.clone(), task);
        }
        t
    }

    /// How many task numbers have been handed out.
    pub fn issued(&self) -> u64 {
        self.issued
    }

    pub fn get(&self, id: &str) -> Option<&Task> {
        self.by_id.get(id)
    }

    /// Every task, oldest first.
    pub fn all(&self) -> Vec<Task> {
        self.order
            .iter()
            .filter_map(|id| self.by_id.get(id).cloned())
            .collect()
    }

    /// The order an asset is carrying out now, if any.
    pub fn live_for(&self, assignee_id: &str) -> Option<&Task> {
        self.live(assignee_id, false)
    }

    /// The asset's running job (NODE_AGENT_PLAN step 4). A job sits beside the asset's orders rather than
    /// being one: its own orders replace each other, never the job.
    pub fn live_job_for(&self, assignee_id: &str) -> Option<&Task> {
        self.live(assignee_id, true)
    }

    fn live(&self, assignee_id: &str, job: bool) -> Option<&Task> {
        self.order
            .iter()
            .rev()
            .filter_map(|id| self.by_id.get(id))
            .find(|t| {
                t.assignee_id == assignee_id
                    && crate::jobs::is_job(t) == job
                    && !is_terminal(t.status())
                    && t.status() != TaskStatus::Scheduled
            })
    }

    /// Starts the orders for later whose time has come, as `mine` picks them: each replaces its
    /// asset's live order and goes out as a new one, at once if `in_contact` says the asset is
    /// heard, otherwise waiting for it as any order does.
    pub fn due(
        &mut self,
        now_ms: i64,
        mine: impl Fn(&Task) -> bool,
        in_contact: impl Fn(&str) -> bool,
        stamp: &Stamp,
    ) -> Vec<TaskChange> {
        let mut ids: Vec<String> = self
            .order
            .iter()
            .filter_map(|id| self.by_id.get(id))
            .filter(|t| t.status() == TaskStatus::Scheduled && mine(t))
            .filter(|t| t.start_time.as_ref().is_none_or(|s| ms(s) <= now_ms))
            .map(|t| t.task_id.clone())
            .collect();
        ids.sort();
        let mut changes = Vec::new();
        for id in ids {
            let mut task = self.by_id[&id].clone();
            changes.extend(self.replace(&task.assignee_id, crate::jobs::is_job(&task), stamp));
            task.status = TaskStatus::Created as i32;
            task.status_version += 1;
            let delivery = match in_contact(&task.assignee_id) {
                true => DeliveryState::Delivered,
                false => DeliveryState::Pending,
            };
            task.set_delivery_state(delivery);
            log(&mut task, TaskLogKind::Status, stamp, "Its start time");
            changes.push(self.insert(task, false));
        }
        changes
    }

    /// Ends the orders, as `mine` picks them, still running past the end time they were given:
    /// one that runs until stopped is done, any other has failed for want of time.
    pub fn overrun(
        &mut self,
        now_ms: i64,
        mine: impl Fn(&Task) -> bool,
        stamp: &Stamp,
    ) -> Vec<TaskChange> {
        let ids: Vec<String> = self
            .by_id
            .values()
            .filter(|t| !is_terminal(t.status()) && t.status() != TaskStatus::Scheduled && mine(t))
            .filter(|t| t.complete_before.as_ref().is_some_and(|c| ms(c) <= now_ms))
            .map(|t| t.task_id.clone())
            .collect();
        let mut changes = Vec::new();
        for id in ids {
            let mut task = self.by_id[&id].clone();
            let continuous = matches!(
                task.spec.as_ref().and_then(|s| s.spec.as_ref()),
                Some(
                    task_spec::Spec::Hold(_)
                        | task_spec::Spec::Orbit(_)
                        | task_spec::Spec::Investigate(_)
                        | task_spec::Spec::Engage(_)
                        | task_spec::Spec::Job(_)
                )
            );
            task.status_version += 1;
            task.cancel_requested = false;
            if continuous {
                task.status = TaskStatus::DoneOk as i32;
                log(&mut task, TaskLogKind::Status, stamp, "Its end time");
            } else {
                let why = "Not done by its end time";
                task.status = TaskStatus::DoneNotOk as i32;
                task.error = Some(TaskError {
                    code: TaskErrorCode::Timeout as i32,
                    message: why.into(),
                });
                log(&mut task, TaskLogKind::Status, stamp, why);
            }
            changes.push(self.insert(task, false));
        }
        changes
    }

    /// A new order for an asset. Its live order, if it has one, is replaced. An order resent under
    /// an id already held is the same order again: nothing changes.
    pub fn create(
        &mut self,
        assignee_id: &str,
        spec: TaskSpec,
        by: Provenance,
        order: NewOrder,
        stamp: &Stamp,
    ) -> Result<Vec<TaskChange>, TaskRejection> {
        if spec.spec.is_none() {
            return Err(TaskRejection::NoSpec);
        }
        if self.by_id.contains_key(&order.id) {
            return Ok(Vec::new());
        }
        // An order for later replaces nothing yet, and doesn't go to the asset until it starts.
        let later = order.start_ms.is_some_and(|s| s > order.now_ms);
        let job = crate::jobs::of_spec(&spec).is_some();
        let mut changes: Vec<TaskChange> = match later {
            true => Vec::new(),
            false => self.replace(assignee_id, job, stamp).into_iter().collect(),
        };
        let (status, delivery) = match (later, order.delivered) {
            (true, _) => (TaskStatus::Scheduled, DeliveryState::Unspecified),
            (false, true) => (TaskStatus::Created, DeliveryState::Delivered),
            (false, false) => (TaskStatus::Created, DeliveryState::Pending),
        };
        let mut task = Task {
            task_id: order.id,
            assignee_id: assignee_id.to_string(),
            spec: Some(spec),
            status: status as i32,
            status_version: 1,
            provenance: Some(by),
            start_time: order.start_ms.map(timestamp),
            complete_before: order.complete_before_ms.map(timestamp),
            create_time: Some(timestamp(order.now_ms)),
            deliver_before: Some(timestamp(order.deliver_before_ms)),
            delivery_state: delivery as i32,
            parent_task_id: order.parent_task_id,
            team_id: order.team_id,
            plan: order.plan,
            route: order.route,
            ..Default::default()
        };
        log(&mut task, TaskLogKind::Created, stamp, &order.note);
        changes.push(self.number_and_insert(task));
        Ok(changes)
    }

    /// An order an operator's node holds for an asset whose node it can't reach. It replaces
    /// nothing: the asset doesn't have it yet. Version 0, so the asset node's copy supersedes it.
    pub fn hold(&mut self, mut task: Task, stamp: &Stamp) -> TaskChange {
        log(&mut task, TaskLogKind::Held, stamp, "");
        self.insert(task, true)
    }

    /// Hands an asset the orders that were waiting for it, now that it has been heard.
    pub fn deliver(&mut self, assignee_id: &str, stamp: &Stamp) -> Vec<TaskChange> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let mut ids: Vec<String> = self
            .pending
            .iter()
            .filter(|id| {
                self.by_id
                    .get(*id)
                    .is_some_and(|t| t.assignee_id == assignee_id)
            })
            .cloned()
            .collect();
        ids.sort();
        let mut changes = Vec::new();
        for id in ids {
            let mut task = self.by_id[&id].clone();
            task.set_delivery_state(DeliveryState::Delivered);
            task.status_version += 1;
            log(&mut task, TaskLogKind::Delivered, stamp, "");
            changes.push(self.insert(task, false));
        }
        changes
    }

    /// Orders waiting to be delivered, oldest first, that `mine` says this node delivers.
    pub fn waiting(&self, mine: impl Fn(&Task) -> bool) -> Vec<Task> {
        self.order
            .iter()
            .filter(|id| self.pending.contains(*id))
            .filter_map(|id| self.by_id.get(id))
            .filter(|t| mine(t))
            .cloned()
            .collect()
    }

    /// Ends an order that never reached its asset: past its deadline, or refused by the asset's
    /// node when it finally got there.
    pub fn undelivered(
        &mut self,
        id: &str,
        code: TaskErrorCode,
        message: String,
        stamp: &Stamp,
    ) -> Option<TaskChange> {
        let mut task = self.by_id.get(id).filter(|t| is_pending(t))?.clone();
        task.status = TaskStatus::DoneNotOk as i32;
        if code == TaskErrorCode::Timeout {
            task.set_delivery_state(DeliveryState::Timeout);
        }
        log(&mut task, TaskLogKind::Status, stamp, message.clone());
        task.error = Some(TaskError {
            code: code as i32,
            message,
        });
        task.status_version += 1;
        Some(self.insert(task, false))
    }

    /// Forgets orders that ended before `cutoff_ms`. Returns their ids.
    pub fn drop_finished(&mut self, now_ms: i64, cutoff_ms: i64) -> Vec<String> {
        // One restored from storage has no end time here: it counts from now.
        for id in &self.order {
            if self.by_id.get(id).is_some_and(|t| is_terminal(t.status())) {
                self.ended_ms.entry(id.clone()).or_insert(now_ms);
            }
        }
        let gone: Vec<String> = self
            .ended_ms
            .iter()
            .filter(|&(_, &at)| at < cutoff_ms)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &gone {
            self.ended_ms.remove(id);
            self.by_id.remove(id);
        }
        if !gone.is_empty() {
            self.order.retain(|id| self.by_id.contains_key(id));
        }
        gone
    }

    /// An order an agent brings with it, such as the sim's opening orders. The node names it
    /// like any other and it replaces the assignee's live order, exactly as `create` does, so
    /// ids never collide with tasks restored from before a restart.
    pub fn register(
        &mut self,
        task: Task,
        stamp: &Stamp,
    ) -> Result<Vec<TaskChange>, TaskRejection> {
        if task.spec.as_ref().and_then(|s| s.spec.as_ref()).is_none() {
            return Err(TaskRejection::NoSpec);
        }
        let mut changes = Vec::new();
        if !is_terminal(task.status()) {
            changes.extend(self.replace_live(&task.assignee_id, stamp));
        }
        let mut task = task;
        task.status_version = task.status_version.max(1);
        // The agent's own id is replaced by one of the node's, which says the node: two asset nodes each
        // register their workloads' orders, and their numbers must not meet in the mesh (NODE_AGENT_PLAN step 3).
        task.task_id = match stamp.at.node_id.is_empty() {
            true => String::new(),
            false => format!("{}-task-{}", stamp.at.node_id, self.issued + 1),
        };
        task.history.clear();
        log(&mut task, TaskLogKind::Created, stamp, "");
        changes.push(self.number_and_insert(task));
        Ok(changes)
    }

    /// Ends the assignee's live order, if any, as replaced.
    fn replace_live(&mut self, assignee_id: &str, stamp: &Stamp) -> Option<TaskChange> {
        self.replace(assignee_id, false, stamp)
    }

    /// Ends the assignee's live order, or with `job` its running job, if any, as replaced.
    fn replace(&mut self, assignee_id: &str, job: bool, stamp: &Stamp) -> Option<TaskChange> {
        let live = self.live(assignee_id, job).map(|t| t.task_id.clone())?;
        let task = self.by_id.get_mut(&live).expect("live task exists");
        task.status = TaskStatus::Replaced as i32;
        task.status_version += 1;
        log(task, TaskLogKind::Status, stamp, "A newer order");
        Some(TaskChange {
            created: false,
            task: task.clone(),
        })
    }

    fn number_and_insert(&mut self, mut task: Task) -> TaskChange {
        self.issued += 1;
        if task.task_id.is_empty() {
            task.task_id = format!("task-{}", self.issued);
        }
        task.name = format!("TASK-{:03}", self.issued);
        self.insert(task, true)
    }

    /// Moves an order that hasn't started to new times, keeping its number: a start at or before
    /// `now_ms` makes it due at once (the caller starts it), `end_ms` of `None` runs it until done.
    /// `held` is an order this node keeps for an asset node out of reach, which is not yet started
    /// while its start is ahead. Its delivery deadline moves with its start.
    pub fn reschedule(
        &mut self,
        id: &str,
        start_ms: i64,
        end_ms: Option<i64>,
        now_ms: i64,
        held: bool,
        stamp: &Stamp,
    ) -> Result<TaskChange, TaskRejection> {
        let task = self.by_id.get_mut(id).ok_or(TaskRejection::UnknownTask)?;
        if is_terminal(task.status()) {
            return Err(TaskRejection::Ended);
        }
        let old_start = task.start_time.as_ref().map(ms);
        let not_started = match task.status() {
            TaskStatus::Scheduled => true,
            TaskStatus::Created => held && old_start.is_some_and(|s| s > now_ms),
            _ => false,
        };
        if !not_started {
            return Err(TaskRejection::Started);
        }
        if start_ms > now_ms + MAX_AHEAD_MS {
            return Err(TaskRejection::Time("More than 7 days ahead"));
        }
        let start = start_ms.max(now_ms);
        if end_ms.is_some_and(|e| e <= start) {
            return Err(TaskRejection::Time("Ends before it starts"));
        }
        // The times it already has: nothing to change, and nothing to record.
        let old_end = task.complete_before.as_ref().map(ms);
        if old_start == Some(start) && old_end == end_ms {
            return Ok(TaskChange {
                created: false,
                task: task.clone(),
            });
        }
        let window = task
            .spec
            .as_ref()
            .map_or(Duration::from_secs(5 * 60), delivery_window);
        let said = |start: Option<i64>, end: Option<i64>| {
            let start = start.map_or("now".to_string(), utc_minute);
            match end {
                Some(e) => format!("{start} to {}", utc_minute(e)),
                None => start,
            }
        };
        let detail = format!(
            "From {}, to {}",
            said(old_start, task.complete_before.as_ref().map(ms)),
            said((start > now_ms).then_some(start), end_ms)
        );
        task.start_time = Some(timestamp(start));
        task.complete_before = end_ms.map(timestamp);
        task.deliver_before = Some(timestamp(start + window.as_millis() as i64));
        task.status_version += 1;
        log(task, TaskLogKind::Rescheduled, stamp, detail);
        Ok(TaskChange {
            created: false,
            task: task.clone(),
        })
    }

    /// Asks the assignee to stop. An order not yet sent is cancelled on the spot; one the asset
    /// has is flagged, and the asset answers through `update`.
    pub fn cancel(&mut self, id: &str, stamp: &Stamp) -> Result<TaskChange, TaskRejection> {
        let task = self.by_id.get_mut(id).ok_or(TaskRejection::UnknownTask)?;
        if is_terminal(task.status()) {
            return Err(TaskRejection::Ended);
        }
        if matches!(task.status(), TaskStatus::Created | TaskStatus::Scheduled) {
            let why = match task.status() {
                TaskStatus::Scheduled => "Cancelled before it started",
                _ => "Cancelled before it was sent",
            };
            task.status = TaskStatus::DoneNotOk as i32;
            task.error = Some(TaskError {
                code: TaskErrorCode::Cancelled as i32,
                message: why.into(),
            });
            log(task, TaskLogKind::Status, stamp, why);
        } else {
            task.cancel_requested = true;
            log(task, TaskLogKind::CancelRequested, stamp, "");
        }
        task.status_version += 1;
        Ok(TaskChange {
            created: false,
            task: task.clone(),
        })
    }

    /// The agent's report. Also how an agent registers an order it was already carrying out when
    /// it connected: an unknown id is taken as new.
    /// An agent's report. An id the node doesn't know is an order the agent brought: it is
    /// registered (see `register`), so this returns the changes it caused, the new task last.
    pub fn update(&mut self, task: Task, stamp: &Stamp) -> Result<Vec<TaskChange>, TaskRejection> {
        let Some(held) = self.by_id.get(&task.task_id) else {
            return self.register(task, stamp);
        };
        if is_terminal(held.status()) {
            return Err(TaskRejection::Ended);
        }
        if task.status_version <= held.status_version {
            return Err(TaskRejection::StaleVersion {
                held: held.status_version,
            });
        }
        if task.assignee_id != held.assignee_id {
            return Err(TaskRejection::NotAssignee);
        }
        // What the node knows of the order and the agent doesn't report: who gave it, when, and
        // how it got there.
        let mut task = task;
        task.provenance = task.provenance.or_else(|| held.provenance.clone());
        task.create_time = task.create_time.or(held.create_time);
        task.deliver_before = task.deliver_before.or(held.deliver_before);
        // Which team order it is part of is the node's, like who gave it.
        task.parent_task_id = held.parent_task_id.clone();
        task.team_id = held.team_id.clone();
        // So are its plan and route: planned by the node, flown by the agent.
        task.plan = held.plan.clone();
        task.route = held.route.clone();
        task.proposal = held.proposal.clone();
        if task.delivery_state() == DeliveryState::Unspecified {
            task.delivery_state = held.delivery_state;
        }
        // The history is the node's to write: the agent's report adds to it only by what changed.
        task.history = held.history.clone();
        // What the asset says it did along the way (a strike, a turnaround), once each time it says something new.
        let reported = !task.note.is_empty() && task.note != held.note;
        if task.status != held.status {
            if reported && task.error.is_none() {
                let note = task.note.clone();
                log(&mut task, TaskLogKind::Report, stamp, note);
            }
            let why = task
                .error
                .as_ref()
                .map(|e| e.message.clone())
                .unwrap_or_default();
            log(&mut task, TaskLogKind::Status, stamp, why);
        } else if held.cancel_requested && !task.cancel_requested && !task.note.is_empty() {
            // The agent refused to stop, and says why in its note.
            let why = task.note.clone();
            log(&mut task, TaskLogKind::Status, stamp, why);
        } else if reported {
            let note = task.note.clone();
            log(&mut task, TaskLogKind::Report, stamp, note);
        }
        Ok(vec![self.insert(task, false)])
    }

    /// Changes a live order's route or its proposal (ROUTE_PLANNING_PLAN step 6.1), as its asset's node does: `change`
    /// is given the order and says what it did, for its history (empty for nothing to log); `cut_off` marks that
    /// entry as written with no operator heard. The order as it now stands.
    pub fn route_change(
        &mut self,
        id: &str,
        stamp: &Stamp,
        cut_off: bool,
        change: impl FnOnce(&mut Task) -> Result<String, String>,
    ) -> Result<TaskChange, String> {
        let held = self.by_id.get(id).ok_or("No such order")?;
        if is_terminal(held.status()) {
            return Err("The order has ended".into());
        }
        let mut task = held.clone();
        let detail = change(&mut task)?;
        if !detail.is_empty() {
            log(&mut task, TaskLogKind::Route, stamp, detail);
            if let Some(e) = task.history.last_mut() {
                e.cut_off = cut_off;
            }
        }
        task.status_version += 1;
        Ok(self.insert(task, false))
    }

    /// Marks the reports `stamp` wrote on the order as written while its node heard no operator node
    /// (NODE_AGENT_PLAN step 5). The order as it now stands, if one was marked.
    pub fn mark_cut_off(&mut self, id: &str, stamp: &Stamp) -> Option<Task> {
        let task = self.by_id.get_mut(id)?;
        let mut marked = false;
        for e in task
            .history
            .iter_mut()
            .filter(|e| e.kind() == TaskLogKind::Report && e.time.as_ref() == Some(&stamp.at))
        {
            e.cut_off = true;
            marked = true;
        }
        marked.then(|| task.clone())
    }

    /// A task as the node that owns it reports it. Taken if it is new or its version is
    /// higher than the copy held; `None` otherwise.
    pub fn mirror(&mut self, task: Task) -> Option<TaskChange> {
        let created = match self.by_id.get(&task.task_id) {
            Some(held) if task.status_version <= held.status_version => return None,
            Some(_) => false,
            None => true,
        };
        Some(self.insert(task, created))
    }

    fn insert(&mut self, task: Task, created: bool) -> TaskChange {
        if !self.by_id.contains_key(&task.task_id) {
            self.order.push(task.task_id.clone());
        }
        if is_pending(&task) {
            self.pending.insert(task.task_id.clone());
        } else {
            self.pending.remove(&task.task_id);
        }
        self.by_id.insert(task.task_id.clone(), task.clone());
        TaskChange { created, task }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Hold, ReturnToBase, task_spec};

    fn hold() -> TaskSpec {
        TaskSpec {
            spec: Some(task_spec::Spec::Hold(Hold {})),
        }
    }

    fn rtb() -> TaskSpec {
        TaskSpec {
            spec: Some(task_spec::Spec::ReturnToBase(ReturnToBase {})),
        }
    }

    fn by() -> Provenance {
        Provenance {
            integration_name: "browser".into(),
            ..Default::default()
        }
    }

    /// Someone acting on an order, for its history.
    fn at() -> Stamp {
        stamp("ops-1/browser")
    }

    fn stamp(by: &str) -> Stamp {
        Stamp {
            by: by.into(),
            at: Hlc::default(),
        }
    }

    #[test]
    fn the_history_says_who_did_what() {
        let mut t = Tasks::new();
        let id = t
            .create("a1", hold(), by(), waiting(1_000), &stamp("ops-2/browser"))
            .unwrap()[0]
            .task
            .task_id
            .clone();
        t.deliver("a1", &stamp("asset-1"));
        t.update(step(&t, &id, TaskStatus::Executing), &stamp("asset-1/sim"))
            .unwrap();
        // A progress report with no change of status adds nothing.
        t.update(step(&t, &id, TaskStatus::Executing), &stamp("asset-1/sim"))
            .unwrap();
        t.cancel(&id, &stamp("ops-1/browser")).unwrap();
        let mut done = step(&t, &id, TaskStatus::DoneNotOk);
        done.error = Some(TaskError {
            code: TaskErrorCode::Cancelled as i32,
            message: "Stopped by the operator".into(),
        });
        // Whatever history the agent sends is ignored.
        done.history.clear();
        t.update(done, &stamp("asset-1/sim")).unwrap();

        let history = &t.get(&id).unwrap().history;
        let read: Vec<(TaskLogKind, &str, &str)> = history
            .iter()
            .map(|e| (e.kind(), e.by.as_str(), e.detail.as_str()))
            .collect();
        assert_eq!(
            read,
            vec![
                (TaskLogKind::Created, "ops-2/browser", ""),
                (TaskLogKind::Delivered, "asset-1", ""),
                (TaskLogKind::Status, "asset-1/sim", ""),
                (TaskLogKind::CancelRequested, "ops-1/browser", ""),
                (
                    TaskLogKind::Status,
                    "asset-1/sim",
                    "Stopped by the operator"
                ),
            ]
        );
        assert_eq!(history[2].status(), TaskStatus::Executing);
        assert_eq!(history[4].status(), TaskStatus::DoneNotOk);
    }

    #[test]
    fn a_replaced_order_says_by_whom() {
        let mut t = Tasks::new();
        let first = t.create("a1", hold(), by(), sent(), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        t.create("a1", rtb(), by(), sent(), &stamp("ops-2/browser"))
            .unwrap();
        let last = t.get(&first).unwrap().history.last().unwrap().clone();
        assert_eq!(last.status(), TaskStatus::Replaced);
        assert_eq!(last.by, "ops-2/browser");
    }

    /// An order for an asset in contact.
    fn sent() -> NewOrder {
        NewOrder {
            delivered: true,
            ..Default::default()
        }
    }

    /// An order for an asset out of contact, due by `deliver_before_ms`.
    fn waiting(deliver_before_ms: i64) -> NewOrder {
        NewOrder {
            deliver_before_ms,
            ..Default::default()
        }
    }

    #[test]
    fn an_order_for_a_silent_asset_waits_and_is_delivered_when_it_is_heard() {
        let mut t = Tasks::new();
        let id = t.create("a1", hold(), by(), waiting(1_000), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        assert!(is_pending(t.get(&id).unwrap()));
        assert!(t.deliver("a2", &at()).is_empty());
        let delivered = t.deliver("a1", &at());
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].task.delivery_state(), DeliveryState::Delivered);
        assert_eq!(delivered[0].task.status_version, 2);
        assert!(t.deliver("a1", &at()).is_empty());
    }

    #[test]
    fn an_order_past_its_deadline_ends_not_delivered() {
        let mut t = Tasks::new();
        let id = t.create("a1", hold(), by(), waiting(1_000), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        let ended = t
            .undelivered(&id, TaskErrorCode::Timeout, "Not delivered".into(), &at())
            .unwrap();
        assert_eq!(ended.task.status(), TaskStatus::DoneNotOk);
        assert_eq!(ended.task.delivery_state(), DeliveryState::Timeout);
        assert!(t.deliver("a1", &at()).is_empty());
        assert!(
            t.undelivered(&id, TaskErrorCode::Timeout, String::new(), &at())
                .is_none()
        );
    }

    #[test]
    fn a_resent_order_is_the_same_order() {
        let mut t = Tasks::new();
        let order = NewOrder {
            id: "ops-1~1".into(),
            ..sent()
        };
        let made = t.create("a1", hold(), by(), order.clone(), &at()).unwrap();
        assert_eq!(made[0].task.task_id, "ops-1~1");
        assert_eq!(made[0].task.name, "TASK-001");
        assert!(
            t.create("a1", hold(), by(), order, &at())
                .unwrap()
                .is_empty()
        );
        assert_eq!(t.all().len(), 1);
    }

    #[test]
    fn finished_orders_are_forgotten_after_the_retention() {
        let mut t = Tasks::new();
        let first = t.create("a1", hold(), by(), sent(), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        t.create("a1", rtb(), by(), sent(), &at()).unwrap();
        // The first is replaced, so ended; the second is live.
        assert!(t.drop_finished(0, 0).is_empty());
        assert_eq!(t.drop_finished(10, 5), vec![first]);
        assert_eq!(t.all().len(), 1);
    }

    /// The agent's next report: the held task with a new status and the version bumped.
    fn step(t: &Tasks, id: &str, status: TaskStatus) -> Task {
        let mut next = t.get(id).unwrap().clone();
        next.status = status as i32;
        next.status_version += 1;
        next
    }

    #[test]
    fn walks_the_handshake_to_done() {
        let mut t = Tasks::new();
        let id = t.create("a1", hold(), by(), sent(), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        assert_eq!(t.get(&id).unwrap().name, "TASK-001");
        for status in [
            TaskStatus::Sent,
            TaskStatus::Wilco,
            TaskStatus::Executing,
            TaskStatus::DoneOk,
        ] {
            t.update(step(&t, &id, status), &at()).unwrap();
        }
        assert_eq!(t.get(&id).unwrap().status(), TaskStatus::DoneOk);
        assert_eq!(t.get(&id).unwrap().status_version, 5);
    }

    #[test]
    fn a_new_order_replaces_the_live_one() {
        let mut t = Tasks::new();
        let first = t.create("a1", hold(), by(), sent(), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        let changes = t.create("a1", rtb(), by(), sent(), &at()).unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(t.get(&first).unwrap().status(), TaskStatus::Replaced);
        assert_eq!(t.live_for("a1").unwrap().name, "TASK-002");
    }

    #[test]
    fn stale_and_post_terminal_updates_are_refused() {
        let mut t = Tasks::new();
        let id = t.create("a1", hold(), by(), sent(), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        let sent = step(&t, &id, TaskStatus::Sent);
        t.update(sent.clone(), &at()).unwrap();
        assert_eq!(
            t.update(sent, &at()),
            Err(TaskRejection::StaleVersion { held: 2 })
        );

        let mut done = step(&t, &id, TaskStatus::DoneNotOk);
        done.error = Some(TaskError {
            code: TaskErrorCode::Rejected as i32,
            message: "Battery low".into(),
        });
        t.update(done, &at()).unwrap();
        assert_eq!(
            t.update(step(&t, &id, TaskStatus::Executing), &at()),
            Err(TaskRejection::Ended)
        );
    }

    #[test]
    fn cancelling_before_sending_ends_it_at_once() {
        let mut t = Tasks::new();
        let id = t.create("a1", hold(), by(), sent(), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        let change = t.cancel(&id, &at()).unwrap();
        assert_eq!(change.task.status(), TaskStatus::DoneNotOk);
        assert_eq!(change.task.error.unwrap().code(), TaskErrorCode::Cancelled);
    }

    #[test]
    fn cancelling_a_sent_order_asks_the_agent_which_may_refuse() {
        let mut t = Tasks::new();
        let id = t.create("a1", hold(), by(), sent(), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        t.update(step(&t, &id, TaskStatus::Executing), &at())
            .unwrap();
        assert!(t.cancel(&id, &at()).unwrap().task.cancel_requested);

        // The agent refuses: still executing, with a note, and the flag cleared.
        let mut refused = step(&t, &id, TaskStatus::Executing);
        refused.cancel_requested = false;
        refused.note = "Refused to stop: committed".into();
        t.update(refused, &at()).unwrap();
        assert_eq!(t.get(&id).unwrap().status(), TaskStatus::Executing);
    }

    #[test]
    fn an_agent_can_register_an_order_it_already_had() {
        let mut t = Tasks::new();
        let brought = Task {
            task_id: "task-7".into(),
            name: "TASK-007".into(),
            assignee_id: "g4".into(),
            spec: Some(hold()),
            status: TaskStatus::Executing as i32,
            status_version: 3,
            ..Default::default()
        };
        // The node names it itself, so it can't collide with what it already holds.
        let changes = t.update(brought, &at()).unwrap();
        let named = &changes.last().unwrap().task;
        assert!(changes.last().unwrap().created);
        assert_eq!(
            (named.task_id.as_str(), named.name.as_str()),
            ("task-1", "TASK-001")
        );
        assert_eq!(named.status(), TaskStatus::Executing);
        assert_eq!(named.status_version, 3);
        assert_eq!(
            t.create("a1", hold(), by(), sent(), &at()).unwrap()[0]
                .task
                .name,
            "TASK-002"
        );
    }

    #[test]
    fn registering_replaces_the_assignees_live_order() {
        let mut t = Tasks::new();
        let first = t.create("g4", hold(), by(), sent(), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        let brought = Task {
            task_id: "sim-opening-1".into(),
            assignee_id: "g4".into(),
            spec: Some(rtb()),
            status: TaskStatus::Created as i32,
            ..Default::default()
        };
        let changes = t.register(brought, &at()).unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(t.get(&first).unwrap().status(), TaskStatus::Replaced);
        assert_eq!(changes[1].task.task_id, "task-2");
        assert_eq!(changes[1].task.status_version, 1);
        assert_eq!(t.live_for("g4").unwrap().name, "TASK-002");
    }

    #[test]
    fn an_order_needs_a_spec_and_keeps_its_assignee() {
        let mut t = Tasks::new();
        assert_eq!(
            t.create("a1", TaskSpec::default(), by(), sent(), &at()),
            Err(TaskRejection::NoSpec)
        );
        let id = t.create("a1", hold(), by(), sent(), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        let mut moved = step(&t, &id, TaskStatus::Sent);
        moved.assignee_id = "a2".into();
        assert_eq!(t.update(moved, &at()), Err(TaskRejection::NotAssignee));
    }

    #[test]
    fn a_member_share_keeps_its_team_order_whatever_the_agent_reports() {
        let mut t = Tasks::new();
        let order = NewOrder {
            parent_task_id: "team-1".into(),
            team_id: "t-hawk".into(),
            ..sent()
        };
        let made = t.create("a1", hold(), by(), order, &at()).unwrap();
        let id = made[0].task.task_id.clone();
        assert_eq!(made[0].task.parent_task_id, "team-1");
        let mut report = step(&t, &id, TaskStatus::Executing);
        report.parent_task_id.clear();
        report.team_id = "other".into();
        t.update(report, &stamp("asset-1/sim")).unwrap();
        let held = t.get(&id).unwrap();
        assert_eq!(held.parent_task_id, "team-1");
        assert_eq!(held.team_id, "t-hawk");
    }

    #[test]
    fn an_order_for_later_waits_then_replaces_the_live_one_when_it_starts() {
        let mut t = Tasks::new();
        t.create("a1", hold(), by(), sent(), &at()).unwrap();
        let later = NewOrder {
            now_ms: 1_000,
            start_ms: Some(61_000),
            ..sent()
        };
        let made = t.create("a1", rtb(), by(), later, &at()).unwrap();
        // Nothing replaced yet, and it isn't the asset's live order.
        assert_eq!(made.len(), 1);
        let id = made[0].task.task_id.clone();
        assert_eq!(made[0].task.status(), TaskStatus::Scheduled);
        assert_eq!(t.live_for("a1").unwrap().name, "TASK-001");
        assert!(t.due(60_000, |_| true, |_| true, &at()).is_empty());

        let started = t.due(61_000, |_| true, |_| true, &at());
        assert_eq!(started.len(), 2, "the hold replaced, the return started");
        assert_eq!(started[0].task.status(), TaskStatus::Replaced);
        let now = t.get(&id).unwrap();
        assert_eq!(now.status(), TaskStatus::Created);
        assert_eq!(now.delivery_state(), DeliveryState::Delivered);
        assert_eq!(t.live_for("a1").unwrap().task_id, id);
    }

    #[test]
    fn an_order_for_later_out_of_contact_waits_for_the_asset_and_can_be_stopped_before() {
        let mut t = Tasks::new();
        let later = |start| NewOrder {
            start_ms: Some(start),
            ..sent()
        };
        let a = t.create("a1", hold(), by(), later(10_000), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        let b = t.create("a2", hold(), by(), later(10_000), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        let stopped = t.cancel(&b, &at()).unwrap();
        assert_eq!(
            stopped.task.error.unwrap().message,
            "Cancelled before it started"
        );
        t.due(10_000, |_| true, |_| false, &at());
        assert!(is_pending(t.get(&a).unwrap()));
    }

    #[test]
    fn an_order_for_later_moves_in_place_keeping_its_number_and_saying_who_and_when() {
        let mut t = Tasks::new();
        let later = NewOrder {
            now_ms: 0,
            start_ms: Some(3_600_000),
            ..sent()
        };
        let made = t.create("a1", rtb(), by(), later, &at()).unwrap();
        let (id, name) = (made[0].task.task_id.clone(), made[0].task.name.clone());
        let moved = t
            .reschedule(
                &id,
                7_200_000,
                Some(9_000_000),
                1_000,
                false,
                &stamp("ops-2/browser"),
            )
            .unwrap()
            .task;
        assert_eq!(
            (moved.task_id.as_str(), moved.name.as_str()),
            (id.as_str(), name.as_str())
        );
        assert_eq!(moved.status(), TaskStatus::Scheduled);
        assert_eq!(moved.status_version, 2);
        assert_eq!(ms(moved.start_time.as_ref().unwrap()), 7_200_000);
        assert_eq!(ms(moved.complete_before.as_ref().unwrap()), 9_000_000);
        assert_eq!(
            ms(moved.deliver_before.as_ref().unwrap()),
            7_200_000 + 300_000
        );
        let entry = moved.history.last().unwrap();
        assert_eq!(entry.kind(), TaskLogKind::Rescheduled);
        assert_eq!(entry.by, "ops-2/browser");
        assert_eq!(
            entry.detail,
            "From 1970-01-01T01:00Z, to 1970-01-01T02:00Z to 1970-01-01T02:30Z"
        );

        // The same times again change nothing and add nothing to its history.
        let same = t
            .reschedule(&id, 7_200_000, Some(9_000_000), 1_000, false, &at())
            .unwrap()
            .task;
        assert_eq!(
            (same.status_version, same.history.len()),
            (2, moved.history.len())
        );

        // Nothing it can't be: too far ahead, ending before it starts.
        let far = t.reschedule(&id, 8 * 24 * 3_600_000, None, 1_000, false, &at());
        assert_eq!(
            far.unwrap_err(),
            TaskRejection::Time("More than 7 days ahead")
        );
        let back = t.reschedule(&id, 7_200_000, Some(7_000_000), 1_000, false, &at());
        assert_eq!(
            back.unwrap_err(),
            TaskRejection::Time("Ends before it starts")
        );

        // Started, it can't be moved.
        t.due(7_200_000, |_| true, |_| true, &at());
        let late = t.reschedule(&id, 9_000_000, None, 7_300_000, false, &at());
        assert_eq!(late.unwrap_err(), TaskRejection::Started);
        assert_eq!(
            TaskRejection::Started.to_string(),
            "It has started: stop it or give a new order"
        );
    }

    #[test]
    fn a_time_in_a_history_entry_is_utc_to_the_minute() {
        assert_eq!(utc_minute(0), "1970-01-01T00:00Z");
        // 2026-11-02 06:00 UTC, and the last minute of a leap day.
        assert_eq!(utc_minute(1_793_599_200_000), "2026-11-02T06:00Z");
        assert_eq!(utc_minute(1_709_251_140_000), "2024-02-29T23:59Z");
    }

    #[test]
    fn past_its_end_time_a_continuous_order_is_done_and_any_other_failed() {
        let mut t = Tasks::new();
        let until = |end| NewOrder {
            complete_before_ms: Some(end),
            ..sent()
        };
        let orbit = t.create("a1", hold(), by(), until(5_000), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        let rtb_id = t.create("a2", rtb(), by(), until(5_000), &at()).unwrap()[0]
            .task
            .task_id
            .clone();
        assert!(t.overrun(4_999, |_| true, &at()).is_empty());
        t.overrun(5_000, |_| true, &at());
        assert_eq!(t.get(&orbit).unwrap().status(), TaskStatus::DoneOk);
        let failed = t.get(&rtb_id).unwrap();
        assert_eq!(failed.status(), TaskStatus::DoneNotOk);
        assert_eq!(
            failed.error.as_ref().unwrap().message,
            "Not done by its end time"
        );
    }
}
