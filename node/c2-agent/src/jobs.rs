//! Jobs (AGENT_PLAN step 4): a conversation and, while the agent is carrying out an ask in it, how
//! far it has got. Each is kept on disk as it changes, one JSON file a conversation, so an agent that
//! restarts picks up every job where it was: waiting again for what it waited for, listening again for
//! the decision it asked for, with the conversation the model had.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Block, Turn};
use crate::wait::Wait;

/// A conversation finished this long ago is forgotten when the agent starts.
const FORGET_AFTER_MS: i64 = 7 * 24 * 3600 * 1000;

#[derive(Default, Serialize, Deserialize)]
pub struct Job {
    pub conversation_id: String,
    pub asker: String,
    pub turns: Vec<Turn>,
    /// The ask being carried out, while it is.
    pub ask: String,
    /// An ask is being carried out: the job isn't done.
    pub open: bool,
    /// Answers to the last turn's tool calls so far, kept as each comes so none is run twice.
    pub results: Vec<Block>,
    pub state: State,
    /// Since when it has been in this state.
    pub since_ms: i64,
    /// Model turns since the job last woke: a cap on thinking, not on how long a job runs.
    pub model_turns: usize,
    /// The orders it gave, as the node accepted them (a team order's id stands for its shares).
    pub orders: Vec<String>,
    /// Assets it stood down for once a person took them over, with why. It never orders them again
    /// in this job.
    pub stood_down: BTreeMap<String, String>,
    pub updated_ms: i64,
    /// How much it may do without asking (`AgentMode`): the operator's, changed by them at any time.
    #[serde(default)]
    pub mode: i32,
    /// What it means to do, as proposed; `approved` once the operator approved it.
    #[serde(default)]
    pub plan: Option<Plan>,
    /// The bounds the operator approved, which the agent program holds every change to.
    #[serde(default)]
    pub limits: Limits,
    /// What the model is to be told with its next turn: the operator's changes to its limits.
    #[serde(default)]
    pub notices: Vec<String>,
    /// The job order it carries out, when it is one handed to this node's asset (NODE_AGENT_PLAN step 4): its
    /// orders are the job's children.
    #[serde(default)]
    pub job_id: String,
    /// The cut-off from operators the model was last told of, by when it began; none while the link is up
    /// (NODE_AGENT_PLAN step 5).
    #[serde(default)]
    pub told_cut_off: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Plan {
    pub purpose: String,
    pub steps: Vec<String>,
    pub approved: bool,
}

/// A job's limits. Empty, a limit doesn't bound anything.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Limits {
    /// The assets and teams as they were named, by id, for the operator to edit.
    #[serde(default)]
    pub picked: Vec<String>,
    /// The assets it may order, by id: a team named in the plan counts as itself and its members.
    pub assets: Vec<String>,
    /// The names they were given by, for the operator.
    pub names: Vec<String>,
    /// The zone its orders must stay in.
    pub area: String,
    pub area_name: String,
    /// No change after this.
    pub until_ms: i64,
    /// At most this many orders; 0 for no cap.
    pub max_orders: u32,
    /// Orders given so far in the job.
    pub given: u32,
}

/// What a job is doing that has to outlast a restart: each names the tool call it answers.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum State {
    #[default]
    Working,
    Waiting {
        call_id: String,
        wait: Wait,
    },
    Deciding {
        call_id: String,
        proposal_id: String,
        text: String,
        until_ms: i64,
        /// The requests it would send, each an encoded `ClientMessage`, for the operator's map.
        #[serde(default)]
        changes: Vec<Vec<u8>>,
    },
    Asking {
        call_id: String,
        question: String,
    },
}

/// Where the jobs are kept, if anywhere.
pub struct Store {
    dir: Option<PathBuf>,
}

impl Store {
    pub fn new(dir: Option<PathBuf>) -> Store {
        if let Some(d) = &dir {
            let _ = std::fs::create_dir_all(d);
        }
        Store { dir }
    }

    fn path(dir: &Path, conversation_id: &str) -> PathBuf {
        let safe: String = conversation_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        dir.join(format!("{safe}.json"))
    }

    /// Keeps a job as it now stands: written aside, then moved into place, so a crash mid-write
    /// leaves the last good copy.
    pub fn save(&self, job: &Job) {
        let Some(dir) = &self.dir else { return };
        let path = Store::path(dir, &job.conversation_id);
        let aside = path.with_extension("json.new");
        let written = serde_json::to_vec(job)
            .map_err(|e| e.to_string())
            .and_then(|b| std::fs::write(&aside, b).map_err(|e| e.to_string()))
            .and_then(|_| std::fs::rename(&aside, &path).map_err(|e| e.to_string()));
        if let Err(why) = written {
            tracing::warn!(%why, conversation = %job.conversation_id, "a job wasn't kept");
        }
    }

    /// Every job kept, forgetting conversations long finished.
    pub fn load(&self, now: i64) -> Vec<Job> {
        let Some(dir) = &self.dir else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut jobs = Vec::new();
        for path in entries.flatten().map(|e| e.path()) {
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let job = std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Job>(&b).ok());
            match job {
                Some(j) if j.open || now - j.updated_ms < FORGET_AFTER_MS => jobs.push(j),
                Some(_) => {
                    let _ = std::fs::remove_file(&path);
                }
                None => tracing::warn!(path = %path.display(), "a kept job couldn't be read"),
            }
        }
        jobs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Role;
    use serde_json::json;

    #[test]
    fn a_job_kept_is_the_same_job_read_back() {
        let dir = std::env::temp_dir().join(format!("c2-agent-jobs-{}", std::process::id()));
        let store = Store::new(Some(dir.clone()));
        let job = Job {
            conversation_id: "conv-ops-1-1".into(),
            asker: "ops-1/browser".into(),
            turns: vec![
                Turn::user(vec![Block::Text("Hawk searches AO, then home".into())]),
                Turn {
                    role: Role::Assistant,
                    blocks: vec![Block::Call {
                        id: "c1".into(),
                        name: "wait_for".into(),
                        input: json!({"until": "order_ends", "of": "HAWK"}),
                    }],
                    raw: Some(json!({"role": "assistant", "content": []})),
                },
            ],
            open: true,
            state: State::Waiting {
                call_id: "c1".into(),
                wait: crate::wait::Wait {
                    until: "order_ends".into(),
                    deadline_ms: 99,
                    text: "HAWK's order to end".into(),
                    orders: vec!["s1".into()],
                    of: String::new(),
                    hostile: false,
                    zone: String::new(),
                    percent: 0.0,
                    before: Vec::new(),
                },
            },
            stood_down: [("h7".to_string(), "stopped".to_string())].into(),
            updated_ms: 1,
            ..Default::default()
        };
        store.save(&job);
        let back = store.load(2);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back.len(), 1);
        let b = &back[0];
        assert!(b.open);
        assert_eq!(b.turns.len(), 2);
        assert!(
            matches!(&b.state, State::Waiting { call_id, wait } if call_id == "c1" && wait.orders == ["s1"])
        );
        assert_eq!(b.stood_down["h7"], "stopped");
        assert!(b.turns[1].raw.is_some());
    }
}
