//! One operator's conversation with the agent, and the job it is carrying out (AGENT_PLAN steps 2–4):
//! their ask, the model's turns and its tool calls, waits and questions, until it answers. Append-only:
//! nothing said is ever edited or taken back, so a model's reasoning stays valid across the
//! conversation and the prompt cache keeps hitting. Each step is reported to the asker as it happens,
//! kept in the transcript, and the job is kept on disk as it changes, so a restart carries it on.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use c2_node::pb::{
    AgentEvent, AgentEventKind, AgentJob, AgentJobState, AgentJobs, AgentRequest, Template,
    client_message::Body,
};
use tokio::sync::{Mutex as AsyncMutex, oneshot};

use crate::actions;
use crate::jobs::{Job, State, Store};
use crate::link::Link;
use crate::model::{Block, Model, Role, Stop, ToolSpec, Turn};
use crate::picture::{Found, now_ms, spec_text, template};
use crate::prompt::SYSTEM;
use crate::{tools, wait};

/// Model turns a job may take between waking and its next wait, question or answer.
const MAX_TURNS: usize = 16;
/// Longest tool answer passed to the model; past it, the model is told to narrow the question.
const MAX_RESULT: usize = 8_000;
/// How long a proposal waits for the operator before it lapses, unmade.
const DECIDE_WITHIN_MS: i64 = 600_000;
/// How long a question waits for the operator's answer.
const ANSWER_WITHIN_MS: i64 = 24 * 3600 * 1000;
/// How long a change the node made may take to reach the agent's picture before it carries on.
const SEEN_WITHIN_MS: i64 = 5_000;
/// How often a wait looks at the picture. The picture is the agent's own copy: looking costs nothing.
const LOOK_EVERY: Duration = Duration::from_secs(1);

pub struct Agent {
    pub link: Link,
    pub model: Model,
    pub tools: Vec<ToolSpec>,
    /// Each conversation and its job, by conversation id. One ask at a time in a conversation.
    jobs: Mutex<HashMap<String, Arc<AsyncMutex<Job>>>>,
    /// How each open job stands, for the operators' job lists: by conversation, with its asker.
    board: Mutex<HashMap<String, (String, AgentJob)>>,
    /// Questions waiting for the asker's answer, by conversation.
    questions: Mutex<HashMap<String, oneshot::Sender<String>>>,
    store: Store,
    transcript: Option<Mutex<std::fs::File>>,
}

impl Agent {
    pub fn new(link: Link, model: Model, store: Store, transcript: Option<std::fs::File>) -> Agent {
        Agent {
            link,
            model,
            tools: tools::specs()
                .into_iter()
                .chain(actions::specs())
                .chain([wait::spec(), ask_spec()])
                .collect(),
            jobs: Mutex::default(),
            board: Mutex::default(),
            questions: Mutex::default(),
            store,
            transcript: transcript.map(Mutex::new),
        }
    }

    /// Takes back the jobs kept on disk, and carries on every one that was open. The askers hear
    /// their job lists again.
    pub fn resume(self: &Arc<Self>) {
        let mut askers = Vec::new();
        for job in self.store.load(now_ms()) {
            let (id, open) = (job.conversation_id.clone(), job.open);
            askers.push(job.asker.clone());
            if open {
                self.post(&job);
            }
            let job = Arc::new(AsyncMutex::new(job));
            self.jobs.lock().expect("jobs").insert(id, job.clone());
            if open {
                let agent = self.clone();
                tokio::spawn(async move {
                    let mut job = job.lock().await;
                    tracing::info!(conversation = %job.conversation_id, "job resumed");
                    agent.run(&mut job).await;
                });
            }
        }
        askers.sort();
        askers.dedup();
        for asker in askers {
            let agent = self.clone();
            tokio::spawn(async move { agent.publish(&asker).await });
        }
    }

    /// One ask: the answer to a question the job asked, or a new ask carried through to an answer.
    pub async fn handle(self: Arc<Self>, ask: AgentRequest) {
        let answering = self
            .questions
            .lock()
            .expect("questions")
            .remove(&ask.conversation_id);
        if let Some(tx) = answering
            && tx.send(ask.text.clone()).is_ok()
        {
            return;
        }
        let job = self
            .jobs
            .lock()
            .expect("jobs")
            .entry(ask.conversation_id.clone())
            .or_insert_with(|| {
                Arc::new(AsyncMutex::new(Job {
                    conversation_id: ask.conversation_id.clone(),
                    asker: ask.asker.clone(),
                    ..Default::default()
                }))
            })
            .clone();
        // A conversation carrying out a job takes no other ask until it is done.
        let Ok(mut job) = job.try_lock() else {
            let why = "This conversation is carrying out a job. Ask in a new one.";
            return self
                .tell(event(&ask, AgentEventKind::Failed, why.into()))
                .await;
        };
        self.keep(&event(&ask, AgentEventKind::Asked, ask.text.clone()));
        // After a failure the conversation may end on the operator's words: the new ask joins them.
        match job.turns.last_mut() {
            Some(t) if t.role == Role::User => t.blocks.push(Block::Text(ask.text.clone())),
            _ => job
                .turns
                .push(Turn::user(vec![Block::Text(ask.text.clone())])),
        }
        job.ask = ask.text.clone();
        job.open = true;
        job.model_turns = 0;
        job.orders.clear();
        job.stood_down.clear();
        self.set(&mut job, State::Working).await;
        self.run(&mut job).await;
    }

    /// Carries a job on from wherever it is to its answer.
    async fn run(&self, job: &mut Job) {
        loop {
            // The last turn's calls not answered yet: answer them, one at a time, keeping each.
            let calls = pending(job);
            if !calls.is_empty() {
                for (id, name, input) in calls {
                    let (content, is_error) = self.call(job, &id, &name, &input).await;
                    job.results.push(Block::Result {
                        id,
                        content,
                        is_error,
                    });
                    self.save(job);
                }
                let results = std::mem::take(&mut job.results);
                job.turns.push(Turn::user(results));
                self.set(job, State::Working).await;
                continue;
            }
            if job.model_turns >= MAX_TURNS {
                let why = format!("Stopped after {MAX_TURNS} steps without an answer.");
                return self.end(job, AgentEventKind::Failed, why).await;
            }
            job.model_turns += 1;
            let reply = match self.model.turn(SYSTEM, &self.tools, &job.turns).await {
                Ok(r) => r,
                // Nothing from this turn joins the conversation; the ask can simply be made again.
                Err(why) => return self.end(job, AgentEventKind::Failed, why).await,
            };
            for note in &reply.notes {
                self.say(job, AgentEventKind::Note, note.clone(), "").await;
            }
            job.turns.push(reply.turn.clone());
            self.save(job);
            match reply.stop {
                Stop::Tools => {
                    for b in &reply.turn.blocks {
                        if let Block::Text(t) = b
                            && !t.trim().is_empty()
                        {
                            self.say(job, AgentEventKind::Note, t.trim().into(), "")
                                .await;
                        }
                    }
                }
                Stop::Done => {
                    return self
                        .end(job, AgentEventKind::Answer, said(&reply.turn))
                        .await;
                }
                Stop::Refused(why) => {
                    let why = format!("The model declined: {why}");
                    return self.end(job, AgentEventKind::Failed, why).await;
                }
                Stop::Cut => {
                    let text = said(&reply.turn);
                    let why = "The answer ran out of room. Ask a narrower question.";
                    let text = if text.is_empty() {
                        why.to_string()
                    } else {
                        format!("{text}\n\n({why})")
                    };
                    return self.end(job, AgentEventKind::Answer, text).await;
                }
            }
        }
    }

    /// One tool call, answered: what the model is told, and whether it counts as a failure.
    async fn call(
        &self,
        job: &mut Job,
        id: &str,
        name: &str,
        input: &serde_json::Value,
    ) -> (String, bool) {
        match name {
            "wait_for" => self.wait(job, id, input).await,
            "ask_operator" => self.question(job, id, input).await,
            n if actions::is_action(n) => self.propose(job, id, n, input).await,
            n => {
                self.say(job, AgentEventKind::Step, tools::step_text(n, input), n)
                    .await;
                match tools::run(&self.link, n, input).await {
                    Ok(text) => (cap(text), false),
                    Err(why) => (why, true),
                }
            }
        }
    }

    /// Sleeps until what the model waits for happens, or its time is up, looking at the picture
    /// meanwhile and never at the model. Stands down as it goes for any asset a person takes over.
    async fn wait(
        &self,
        job: &mut Job,
        call_id: &str,
        input: &serde_json::Value,
    ) -> (String, bool) {
        let w = match &job.state {
            State::Waiting { call_id: c, wait } if c == call_id => wait.clone(),
            _ => {
                let begun = {
                    let p = self.link.picture.lock().expect("picture");
                    wait::begin(&p, input)
                };
                match begun {
                    Ok(w) => w,
                    Err(why) => return (why, true),
                }
            }
        };
        let minutes = ((w.deadline_ms - now_ms()) as f64 / 60_000.0).max(0.0);
        let left = if minutes >= 1.0 {
            format!(" · up to {}", crate::picture::duration(minutes * 60.0))
        } else {
            String::new()
        };
        if !matches!(&job.state, State::Waiting { call_id: c, .. } if c == call_id) {
            self.say(
                job,
                AgentEventKind::Waiting,
                format!("Waiting for {}{left}", w.text),
                "wait_for",
            )
            .await;
        }
        let state = State::Waiting {
            call_id: call_id.to_string(),
            wait: w.clone(),
        };
        self.set(job, state).await;
        let mut meanwhile = Vec::new();
        let happened = loop {
            meanwhile.extend(self.stand_down(job).await);
            let seen = {
                let p = self.link.picture.lock().expect("picture");
                wait::check(&p, &w, now_ms())
            };
            if let Some(what) = seen {
                break what;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        };
        job.model_turns = 0;
        self.say(
            job,
            AgentEventKind::Step,
            format!("Woke: {happened}"),
            "wait_for",
        )
        .await;
        if meanwhile.is_empty() {
            (happened, false)
        } else {
            (
                format!("{happened}\nMeanwhile: {}", meanwhile.join(" ")),
                false,
            )
        }
    }

    /// Asks the operator something the job wasn't told, and waits for their answer: their next ask
    /// in the conversation.
    async fn question(
        &self,
        job: &mut Job,
        call_id: &str,
        input: &serde_json::Value,
    ) -> (String, bool) {
        let question = match &job.state {
            State::Asking {
                call_id: c,
                question,
            } if c == call_id => question.clone(),
            _ => {
                let q = input["question"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if q.is_empty() {
                    return ("Say what to ask".into(), true);
                }
                self.say(job, AgentEventKind::Question, q.clone(), "ask_operator")
                    .await;
                q
            }
        };
        let asked_at = match &job.state {
            State::Asking { call_id: c, .. } if c == call_id => job.since_ms,
            _ => now_ms(),
        };
        let until = asked_at + ANSWER_WITHIN_MS;
        let (tx, rx) = oneshot::channel();
        self.questions
            .lock()
            .expect("questions")
            .insert(job.conversation_id.clone(), tx);
        self.set(
            job,
            State::Asking {
                call_id: call_id.to_string(),
                question,
            },
        )
        .await;
        let within = Duration::from_millis((until - now_ms()).max(0) as u64);
        let answer = tokio::time::timeout(within, rx).await;
        self.questions
            .lock()
            .expect("questions")
            .remove(&job.conversation_id);
        job.model_turns = 0;
        match answer {
            Ok(Ok(text)) => (format!("The operator answered: {text}"), false),
            _ => ("The operator didn't answer in time.".into(), true),
        }
    }

    /// A change the model wants: prepared, held to what the job has stood down for, put to the
    /// asker, and made only if they approve. What the model is told back: what happened, and
    /// whether it counts as a failure.
    async fn propose(
        &self,
        job: &mut Job,
        call_id: &str,
        tool: &str,
        input: &serde_json::Value,
    ) -> (String, bool) {
        let prepared = {
            let p = self.link.picture.lock().expect("picture");
            actions::prepare(&p, tool, input).and_then(|a| held(&p, job, a))
        };
        let action = match prepared {
            Ok(a) => a,
            Err(why) => return (why, true),
        };
        let (proposal_id, until) = match &job.state {
            State::Deciding {
                call_id: c,
                proposal_id,
                until_ms,
                ..
            } if c == call_id => (proposal_id.clone(), *until_ms),
            _ => {
                static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let id = format!(
                    "p-{}-{}",
                    now_ms(),
                    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                );
                (id, now_ms() + DECIDE_WITHIN_MS)
            }
        };
        // Listen before asking, so a quick decision isn't missed.
        let listening = self.link.expect_decision(&proposal_id);
        let asked_before = matches!(&job.state, State::Deciding { call_id: c, .. } if c == call_id);
        if !asked_before {
            self.tell(self.proposal_event(
                job,
                tool,
                &proposal_id,
                AgentEventKind::Proposal,
                action.summary.clone(),
            ))
            .await;
        }
        let state = State::Deciding {
            call_id: call_id.to_string(),
            proposal_id: proposal_id.clone(),
            text: action.summary.clone(),
            until_ms: until,
        };
        self.set(job, state).await;
        let within = Duration::from_millis((until - now_ms()).max(0) as u64);
        let decision = self.link.decision(&proposal_id, listening, within).await;
        let asker = job.asker.clone();
        let (step, told, failed) = match decision {
            Some(d) if d.approve && d.decider == asker => {
                match actions::carry_out(&self.link, &asker, action).await {
                    Ok((done, made)) => {
                        self.until_seen(&made).await;
                        job.orders.extend(made);
                        (done.clone(), done, false)
                    }
                    Err(why) => (
                        format!("Failed: {why}"),
                        format!("It was approved, but the node refused it: {why}"),
                        true,
                    ),
                }
            }
            Some(d) if d.decider != asker => (
                "Not done: only the asker decides".into(),
                "Nothing was done: only the operator who asked can approve it.".into(),
                true,
            ),
            Some(d) => {
                let why = if d.note.trim().is_empty() {
                    String::new()
                } else {
                    format!(": {}", d.note.trim())
                };
                (
                    format!("Rejected{why}"),
                    format!("The operator rejected it{why}. Nothing was done."),
                    true,
                )
            }
            None => (
                "Not done: no answer".into(),
                "The operator didn't answer in time. Nothing was done.".into(),
                true,
            ),
        };
        self.tell(self.proposal_event(job, tool, &proposal_id, AgentEventKind::Step, step))
            .await;
        self.set(job, State::Working).await;
        (told, failed)
    }

    /// Waits, briefly, until what the node just made is in the agent's own picture: the model's next
    /// look, or a wait on an order it just gave, then sees it.
    async fn until_seen(&self, ids: &[String]) {
        let end = now_ms() + SEEN_WITHIN_MS;
        loop {
            let seen = {
                let p = self.link.picture.lock().expect("picture");
                ids.iter().all(|id| {
                    p.entities.contains_key(id)
                        || p.tasks.contains_key(id)
                        || p.tasks.values().any(|t| &t.parent_task_id == id)
                })
            };
            if seen || now_ms() >= end {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// People win: for each of this job's orders a person has stopped or replaced, the job stands
    /// down for that asset and says so, once. What the model should be told.
    async fn stand_down(&self, job: &mut Job) -> Vec<String> {
        let found: Vec<(String, String, String)> = {
            let p = self.link.picture.lock().expect("picture");
            p.tasks
                .values()
                .filter(|t| {
                    job.orders.contains(&t.task_id) || job.orders.contains(&t.parent_task_id)
                })
                .filter(|t| !job.stood_down.contains_key(&t.assignee_id))
                .filter_map(|t| {
                    let taken = wait::stopped_by(t)
                        .filter(|by| !is_agents(by))
                        .map(|by| format!("stopped by {by}"))
                        .or_else(|| {
                            (t.status() == c2_node::pb::TaskStatus::Replaced)
                                .then(|| wait::replaced_by(&p, t))
                                .flatten()
                                .filter(|by| !is_agents(by))
                                .map(|by| format!("replaced by an order from {by}"))
                        })?;
                    // "Search AO" reads "its search AO": only the order's own word is lowered.
                    let spec = spec_text(&p, t);
                    let mut chars = spec.chars();
                    let what = match chars.next() {
                        Some(c) => c.to_lowercase().chain(chars).collect(),
                        None => spec,
                    };
                    Some((
                        t.assignee_id.clone(),
                        p.name_of(&t.assignee_id),
                        format!("its {what} was {taken}"),
                    ))
                })
                .collect()
        };
        let mut told = Vec::new();
        for (id, name, why) in found {
            if job.stood_down.contains_key(&id) {
                continue;
            }
            job.stood_down.insert(id, why.clone());
            let line = format!("Stood down for {name}: {why}. I won't order it again in this job.");
            self.say(job, AgentEventKind::Step, line.clone(), "").await;
            told.push(format!(
                "You stood down for {name}: {why}; leave it to them."
            ));
        }
        if !told.is_empty() {
            self.save(job);
        }
        told
    }

    /// The job has its answer, or has failed: it is closed, and leaves the asker's list.
    async fn end(&self, job: &mut Job, kind: AgentEventKind, text: String) {
        job.open = false;
        job.ask.clear();
        job.results.clear();
        job.state = State::Working;
        job.updated_ms = now_ms();
        self.save(job);
        self.board
            .lock()
            .expect("board")
            .remove(&job.conversation_id);
        self.say(job, kind, text, "").await;
        self.publish(&job.asker.clone()).await;
    }

    /// Moves a job to a new state, keeps it, and tells its asker how their jobs stand.
    async fn set(&self, job: &mut Job, state: State) {
        let same = std::mem::discriminant(&job.state) == std::mem::discriminant(&state);
        job.state = state;
        if !same || job.since_ms == 0 {
            job.since_ms = now_ms();
        }
        self.save(job);
        self.post(job);
        self.publish(&job.asker.clone()).await;
    }

    /// Puts an open job on the board as it now stands.
    fn post(&self, job: &Job) {
        let (state, text, proposal_id) = match &job.state {
            State::Working => (AgentJobState::Working, String::new(), String::new()),
            State::Waiting { wait, .. } => {
                (AgentJobState::Waiting, wait.text.clone(), String::new())
            }
            State::Deciding {
                proposal_id, text, ..
            } => (AgentJobState::Deciding, text.clone(), proposal_id.clone()),
            State::Asking { question, .. } => {
                (AgentJobState::Asking, question.clone(), String::new())
            }
        };
        let row = AgentJob {
            conversation_id: job.conversation_id.clone(),
            ask: job.ask.clone(),
            state: state as i32,
            text,
            since_ms: job.since_ms,
            proposal_id,
        };
        self.board
            .lock()
            .expect("board")
            .insert(job.conversation_id.clone(), (job.asker.clone(), row));
    }

    /// Tells an asker their open jobs, all of them, oldest first.
    async fn publish(&self, asker: &str) {
        let mut jobs: Vec<AgentJob> = self
            .board
            .lock()
            .expect("board")
            .values()
            .filter(|(a, _)| a == asker)
            .map(|(_, j)| j.clone())
            .collect();
        jobs.sort_by(|a, b| a.conversation_id.cmp(&b.conversation_id));
        self.link
            .report_jobs(AgentJobs {
                asker: asker.to_string(),
                jobs,
            })
            .await;
    }

    fn save(&self, job: &mut Job) {
        job.updated_ms = now_ms();
        self.store.save(job);
    }

    async fn say(&self, job: &Job, kind: AgentEventKind, text: String, tool: &str) {
        let e = AgentEvent {
            conversation_id: job.conversation_id.clone(),
            asker: job.asker.clone(),
            kind: kind as i32,
            text,
            time_ms: now_ms(),
            tool: tool.to_string(),
            proposal_id: String::new(),
        };
        self.tell(e).await;
    }

    fn proposal_event(
        &self,
        job: &Job,
        tool: &str,
        proposal_id: &str,
        kind: AgentEventKind,
        text: String,
    ) -> AgentEvent {
        AgentEvent {
            conversation_id: job.conversation_id.clone(),
            asker: job.asker.clone(),
            kind: kind as i32,
            text,
            time_ms: now_ms(),
            tool: tool.to_string(),
            proposal_id: proposal_id.to_string(),
        }
    }

    async fn tell(&self, event: AgentEvent) {
        self.keep(&event);
        self.link.report(event).await;
    }

    /// One line in the transcript, as JSON.
    fn keep(&self, e: &AgentEvent) {
        let Some(file) = &self.transcript else { return };
        let line = serde_json::json!({
            "time_ms": e.time_ms,
            "conversation": e.conversation_id,
            "asker": e.asker,
            "kind": format!("{:?}", e.kind()).to_lowercase(),
            "text": e.text,
            "tool": e.tool,
        });
        let _ = writeln!(file.lock().expect("transcript"), "{line}");
    }
}

fn ask_spec() -> ToolSpec {
    ToolSpec {
        name: "ask_operator",
        description: "Ask the operator something you need to carry on and weren't told: a choice, a limit, a missing name. Their answer comes back as this tool's result. Ask only what the job needs; for a change, call its tool instead, since every change is put to them anyway.",
        schema: serde_json::json!({"type": "object", "properties": {
            "question": {"type": "string", "description": "One short question."}
        }, "required": ["question"]}),
    }
}

fn event(ask: &AgentRequest, kind: AgentEventKind, text: String) -> AgentEvent {
    AgentEvent {
        conversation_id: ask.conversation_id.clone(),
        asker: ask.asker.clone(),
        kind: kind as i32,
        text,
        time_ms: now_ms(),
        tool: String::new(),
        proposal_id: String::new(),
    }
}

/// Holds a change to what its job has stood down for: no order to, and no stop of, an asset a
/// person took over; a team's order leaves them out.
fn held(
    p: &crate::picture::Picture,
    job: &Job,
    mut a: actions::Action,
) -> Result<actions::Action, String> {
    if job.stood_down.is_empty() {
        return Ok(a);
    }
    let refuse = |id: &str| {
        Err(format!(
            "You stood down for {} ({}): a person has it now. Leave it to them.",
            p.name_of(id),
            job.stood_down[id]
        ))
    };
    let mut without = Vec::new();
    for body in &mut a.requests {
        match body {
            Body::CreateTask(c) if job.stood_down.contains_key(&c.assignee_id) => {
                return refuse(&c.assignee_id);
            }
            Body::CreateTask(c) => {
                if let Some(Found::Entity(team)) = p.find(&c.assignee_id)
                    && template(team) == Template::Team
                {
                    let members = team
                        .team
                        .as_ref()
                        .map(|t| t.member_ids.clone())
                        .unwrap_or_default();
                    for id in members.iter().filter(|m| job.stood_down.contains_key(*m)) {
                        c.leave_out.push(id.clone());
                        without.push(p.name_of(id));
                    }
                }
            }
            Body::CancelTask(c) => {
                if let Some(t) = p.tasks.get(&c.task_id)
                    && job.stood_down.contains_key(&t.assignee_id)
                {
                    return refuse(&t.assignee_id);
                }
            }
            _ => {}
        }
    }
    if !without.is_empty() {
        a.summary = format!("{} (without {})", a.summary, without.join(", "));
    }
    Ok(a)
}

/// Whether a record's author is the agent, "ops-1/agent for ops-1/browser", rather than a person or
/// a rule. The agent says hello as "agent", so its own part ends "/agent".
fn is_agents(by: &str) -> bool {
    by.split(" for ")
        .next()
        .is_some_and(|who| who.ends_with("/agent"))
}

/// The last turn's tool calls that have no answer yet, if the model's turn was the last.
fn pending(job: &Job) -> Vec<(String, String, serde_json::Value)> {
    let Some(last) = job.turns.last().filter(|t| t.role == Role::Assistant) else {
        return Vec::new();
    };
    let answered = |id: &str| {
        job.results
            .iter()
            .any(|r| matches!(r, Block::Result { id: done, .. } if done == id))
    };
    last.blocks
        .iter()
        .filter_map(|b| match b {
            Block::Call { id, name, input } if !answered(id) => {
                Some((id.clone(), name.clone(), input.clone()))
            }
            _ => None,
        })
        .collect()
}

fn said(turn: &Turn) -> String {
    let text: Vec<&str> = turn
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Text(t) => Some(t.trim()),
            _ => None,
        })
        .collect();
    text.join("\n\n")
}

fn cap(text: String) -> String {
    if text.len() <= MAX_RESULT {
        return text;
    }
    let mut cut = MAX_RESULT;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let rest = text[cut..].lines().count();
    format!(
        "{}\n(cut: {rest} more lines; narrow it with a filter)",
        &text[..cut]
    )
}
