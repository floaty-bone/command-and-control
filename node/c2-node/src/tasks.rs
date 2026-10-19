//! The task manager: orders and where they have got to (ARCHITECTURE.md §6).
//!
//! The node creates an order, replaces an asset's live one when it's given a new one, and routes a
//! stop request. From then on the asset, as the agent, reports each step back with a higher
//! `status_version`; anything older is refused, and an order that has ended never changes again.

use std::collections::HashMap;

use crate::pb::{Provenance, Task, TaskError, TaskErrorCode, TaskSpec, TaskStatus};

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
    StaleVersion { held: u64 },
    NotAssignee,
    NoSpec,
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
        self.order
            .iter()
            .rev()
            .filter_map(|id| self.by_id.get(id))
            .find(|t| t.assignee_id == assignee_id && !is_terminal(t.status()))
    }

    /// A new order for an asset. Its live order, if it has one, is replaced.
    pub fn create(
        &mut self,
        assignee_id: &str,
        spec: TaskSpec,
        by: Provenance,
    ) -> Result<Vec<TaskChange>, TaskRejection> {
        if spec.spec.is_none() {
            return Err(TaskRejection::NoSpec);
        }
        let mut changes: Vec<TaskChange> = self.replace_live(assignee_id).into_iter().collect();
        let task = Task {
            assignee_id: assignee_id.to_string(),
            spec: Some(spec),
            status: TaskStatus::Created as i32,
            status_version: 1,
            provenance: Some(by),
            ..Default::default()
        };
        changes.push(self.number_and_insert(task));
        Ok(changes)
    }

    /// An order an agent brings with it, such as the sim's opening orders. The node names it
    /// like any other and it replaces the assignee's live order, exactly as `create` does, so
    /// ids never collide with tasks restored from before a restart.
    pub fn register(&mut self, task: Task) -> Result<Vec<TaskChange>, TaskRejection> {
        if task.spec.as_ref().and_then(|s| s.spec.as_ref()).is_none() {
            return Err(TaskRejection::NoSpec);
        }
        let mut changes = Vec::new();
        if !is_terminal(task.status()) {
            changes.extend(self.replace_live(&task.assignee_id));
        }
        let mut task = task;
        task.status_version = task.status_version.max(1);
        changes.push(self.number_and_insert(task));
        Ok(changes)
    }

    /// Ends the assignee's live order, if any, as replaced.
    fn replace_live(&mut self, assignee_id: &str) -> Option<TaskChange> {
        let live = self.live_for(assignee_id).map(|t| t.task_id.clone())?;
        let task = self.by_id.get_mut(&live).expect("live task exists");
        task.status = TaskStatus::Replaced as i32;
        task.status_version += 1;
        Some(TaskChange {
            created: false,
            task: task.clone(),
        })
    }

    fn number_and_insert(&mut self, mut task: Task) -> TaskChange {
        self.issued += 1;
        task.task_id = format!("task-{}", self.issued);
        task.name = format!("TASK-{:03}", self.issued);
        self.insert(task, true)
    }

    /// Asks the assignee to stop. An order not yet sent is cancelled on the spot; one the asset
    /// has is flagged, and the asset answers through `update`.
    pub fn cancel(&mut self, id: &str) -> Result<TaskChange, TaskRejection> {
        let task = self.by_id.get_mut(id).ok_or(TaskRejection::UnknownTask)?;
        if is_terminal(task.status()) {
            return Err(TaskRejection::Ended);
        }
        if task.status() == TaskStatus::Created {
            task.status = TaskStatus::DoneNotOk as i32;
            task.error = Some(TaskError {
                code: TaskErrorCode::Cancelled as i32,
                message: "Cancelled before it was sent".into(),
            });
        } else {
            task.cancel_requested = true;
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
    pub fn update(&mut self, task: Task) -> Result<Vec<TaskChange>, TaskRejection> {
        let Some(held) = self.by_id.get(&task.task_id) else {
            return self.register(task);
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
        Ok(vec![self.insert(task, false)])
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
        let id = t.create("a1", hold(), by()).unwrap()[0]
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
            t.update(step(&t, &id, status)).unwrap();
        }
        assert_eq!(t.get(&id).unwrap().status(), TaskStatus::DoneOk);
        assert_eq!(t.get(&id).unwrap().status_version, 5);
    }

    #[test]
    fn a_new_order_replaces_the_live_one() {
        let mut t = Tasks::new();
        let first = t.create("a1", hold(), by()).unwrap()[0]
            .task
            .task_id
            .clone();
        let changes = t.create("a1", rtb(), by()).unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(t.get(&first).unwrap().status(), TaskStatus::Replaced);
        assert_eq!(t.live_for("a1").unwrap().name, "TASK-002");
    }

    #[test]
    fn stale_and_post_terminal_updates_are_refused() {
        let mut t = Tasks::new();
        let id = t.create("a1", hold(), by()).unwrap()[0]
            .task
            .task_id
            .clone();
        let sent = step(&t, &id, TaskStatus::Sent);
        t.update(sent.clone()).unwrap();
        assert_eq!(t.update(sent), Err(TaskRejection::StaleVersion { held: 2 }));

        let mut done = step(&t, &id, TaskStatus::DoneNotOk);
        done.error = Some(TaskError {
            code: TaskErrorCode::Rejected as i32,
            message: "Battery low".into(),
        });
        t.update(done).unwrap();
        assert_eq!(
            t.update(step(&t, &id, TaskStatus::Executing)),
            Err(TaskRejection::Ended)
        );
    }

    #[test]
    fn cancelling_before_sending_ends_it_at_once() {
        let mut t = Tasks::new();
        let id = t.create("a1", hold(), by()).unwrap()[0]
            .task
            .task_id
            .clone();
        let change = t.cancel(&id).unwrap();
        assert_eq!(change.task.status(), TaskStatus::DoneNotOk);
        assert_eq!(change.task.error.unwrap().code(), TaskErrorCode::Cancelled);
    }

    #[test]
    fn cancelling_a_sent_order_asks_the_agent_which_may_refuse() {
        let mut t = Tasks::new();
        let id = t.create("a1", hold(), by()).unwrap()[0]
            .task
            .task_id
            .clone();
        t.update(step(&t, &id, TaskStatus::Executing)).unwrap();
        assert!(t.cancel(&id).unwrap().task.cancel_requested);

        // The agent refuses: still executing, with a note, and the flag cleared.
        let mut refused = step(&t, &id, TaskStatus::Executing);
        refused.cancel_requested = false;
        refused.note = "Refused to stop: committed".into();
        t.update(refused).unwrap();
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
        let changes = t.update(brought).unwrap();
        let named = &changes.last().unwrap().task;
        assert!(changes.last().unwrap().created);
        assert_eq!(
            (named.task_id.as_str(), named.name.as_str()),
            ("task-1", "TASK-001")
        );
        assert_eq!(named.status(), TaskStatus::Executing);
        assert_eq!(named.status_version, 3);
        assert_eq!(
            t.create("a1", hold(), by()).unwrap()[0].task.name,
            "TASK-002"
        );
    }

    #[test]
    fn registering_replaces_the_assignees_live_order() {
        let mut t = Tasks::new();
        let first = t.create("g4", hold(), by()).unwrap()[0]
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
        let changes = t.register(brought).unwrap();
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
            t.create("a1", TaskSpec::default(), by()),
            Err(TaskRejection::NoSpec)
        );
        let id = t.create("a1", hold(), by()).unwrap()[0]
            .task
            .task_id
            .clone();
        let mut moved = step(&t, &id, TaskStatus::Sent);
        moved.assignee_id = "a2".into();
        assert_eq!(t.update(moved), Err(TaskRejection::NotAssignee));
    }
}
