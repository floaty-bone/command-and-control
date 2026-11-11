//! One operator's conversation with the agent, and the job it is carrying out (AGENT_PLAN steps 2–5):
//! their ask, the model's turns and its tool calls, waits and questions, until it answers. Append-only:
//! nothing said is ever edited or taken back, so a model's reasoning stays valid across the
//! conversation and the prompt cache keeps hitting. Each step is reported to the asker as it happens,
//! kept in the transcript, and the job is kept on disk as it changes, so a restart carries it on.
//! The job's mode, plan and limits are the operator's, and this program holds every change to them.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use c2_node::pb::{
    AgentAuthority, AgentEvent, AgentEventKind, AgentJob, AgentJobState, AgentJobs, AgentLimits,
    AgentMode, AgentRequest, AgentSteer, CancelTask, ClientMessage, CreateTask, TaskSpec, Template,
    client_message::Body, task_spec,
};
use prost::Message as _;
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, oneshot};
use tokio::task::AbortHandle;

use crate::jobs::{Job, Limits, State, Store};
use crate::link::Link;
use crate::model::{Block, Model, Role, Stop, ToolSpec, Turn};
use crate::picture::{Found, is_live, now_ms, spec_text, template};
use crate::{actions, authority, compact, limits, still, tools, wait};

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
/// How long a job whose model stopped answering waits before trying it again.
const THINK_AGAIN: Duration = Duration::from_secs(30);

pub struct Agent {
    pub link: Link,
    pub model: Model,
    pub tools: Vec<ToolSpec>,
    /// What the model is qualified to do: Look offers it the looking tools only, Propose puts every
    /// change to the operator.
    authority: AgentAuthority,
    /// The prompt, with a line saying the authority when it is below acting.
    system: String,
    /// Each conversation and its job, by conversation id. One ask at a time in a conversation.
    jobs: Mutex<HashMap<String, Arc<AsyncMutex<Job>>>>,
    /// How each open job stands, for the operators' job lists: by conversation, with its asker.
    board: Mutex<HashMap<String, (String, AgentJob)>>,
    /// The operator's words for a job that is listening: one waiting, or asking them something.
    inbox: Mutex<HashMap<String, oneshot::Sender<String>>>,
    /// Each running job's task, so the operator can stop it wherever it is.
    running: Mutex<HashMap<String, AbortHandle>>,
    /// Each job's mode as the operator last set it: they change it while the job runs.
    modes: Mutex<HashMap<String, i32>>,
    /// Limits the operator set on a running job, until the job takes them up.
    edits: Mutex<HashMap<String, AgentLimits>>,
    /// What the model reads, in tokens, and what every turn costs before the conversation: the prompt
    /// and the tools, in characters. A job is compacted to stay within it.
    budget: usize,
    fixed_chars: usize,
    store: Store,
    transcript: Option<Mutex<std::fs::File>>,
}

/// How the operator answered a proposal: what the panel is told, and what the model is.
enum Decided {
    Approved,
    Not { step: String, told: String },
}

impl Agent {
    pub fn new(
        link: Link,
        model: Model,
        store: Store,
        transcript: Option<std::fs::File>,
        authority: AgentAuthority,
        sees: bool,
        role: &str,
    ) -> Agent {
        let tools: Vec<ToolSpec> = tools_for(role)
            .into_iter()
            .filter(|t| authority != AgentAuthority::Look || is_looking(t.name))
            .filter(|t| sees || t.name != "look_at_still")
            .collect();
        let system = format!(
            "{}{}",
            crate::prompt::system(role),
            authority::prompt_line(authority)
        );
        let fixed_chars = system.len()
            + tools
                .iter()
                .map(|t| t.name.len() + t.description.len() + t.schema.to_string().len())
                .sum::<usize>();
        let budget = compact::budget(&model.label());
        tracing::info!(
            budget,
            prompt_and_tools = compact::size(fixed_chars, &[]),
            "the model's context, in tokens"
        );
        Agent {
            link,
            budget,
            fixed_chars,
            model,
            tools,
            authority,
            system,
            jobs: Mutex::default(),
            board: Mutex::default(),
            inbox: Mutex::default(),
            running: Mutex::default(),
            modes: Mutex::default(),
            edits: Mutex::default(),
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
            self.modes
                .lock()
                .expect("modes")
                .insert(id.clone(), job.mode);
            if open {
                self.post(&job);
            }
            let job = Arc::new(AsyncMutex::new(job));
            self.jobs.lock().expect("jobs").insert(id, job.clone());
            if open && let Ok(guard) = job.clone().try_lock_owned() {
                tracing::info!(conversation = %guard.conversation_id, "job resumed");
                self.launch(guard);
            }
        }
        askers.sort();
        askers.dedup();
        for asker in askers {
            let agent = self.clone();
            tokio::spawn(async move { agent.publish(&asker).await });
        }
    }

    /// One ask: the operator's words for a job that is listening, or a new ask carried through to
    /// an answer.
    pub async fn handle(self: Arc<Self>, ask: AgentRequest) {
        // A job handed over again (its node restarted, or this agent did) that is already carried on.
        let carried = !ask.job_id.is_empty()
            && self
                .jobs
                .lock()
                .expect("jobs")
                .get(&ask.conversation_id)
                .is_some_and(|j| j.try_lock().map_or(true, |j| j.open));
        if carried {
            return;
        }
        let listening = self
            .inbox
            .lock()
            .expect("inbox")
            .remove(&ask.conversation_id);
        if let Some(tx) = listening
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
        let Ok(mut job) = job.try_lock_owned() else {
            let why = "This conversation is busy with a job. Ask in a new one.";
            return self
                .tell(event(&ask, AgentEventKind::Failed, why.into()))
                .await;
        };
        self.keep(&event(&ask, AgentEventKind::Asked, ask.text.clone()));
        // After a failure or a stop the conversation may end on the operator's words: the new ask
        // joins them.
        match job.turns.last_mut() {
            Some(t) if t.role == Role::User => t.blocks.push(Block::Text(ask.text.clone())),
            _ => job
                .turns
                .push(Turn::user(vec![Block::Text(ask.text.clone())])),
        }
        // A new ask is a new job: its own mode, and no plan, limits or stand-downs yet.
        let mode = match AgentMode::try_from(ask.mode) {
            _ if self.authority != AgentAuthority::Act => AgentMode::Each as i32,
            Ok(AgentMode::Each | AgentMode::Own) => ask.mode,
            _ => AgentMode::Plan as i32,
        };
        self.modes
            .lock()
            .expect("modes")
            .insert(job.conversation_id.clone(), mode);
        job.mode = mode;
        job.ask = ask.text.clone();
        job.open = true;
        job.model_turns = 0;
        job.orders.clear();
        job.stood_down.clear();
        job.plan = None;
        job.limits = Limits::default();
        job.job_id = ask.job_id.clone();
        if !job.job_id.is_empty() {
            // A job comes with its limits, approved by whoever gave it: carried out as an approved plan.
            let (plan, limits) = self.job_limits(&ask).await;
            job.plan = Some(plan);
            job.limits = limits;
        }
        self.set(&mut job, State::Working).await;
        self.launch(job);
    }

    /// A job's purpose and limits, from the job order in the picture (waiting a moment for it to arrive).
    async fn job_limits(&self, ask: &AgentRequest) -> (crate::jobs::Plan, Limits) {
        let plan = crate::jobs::Plan {
            purpose: ask.text.clone(),
            steps: Vec::new(),
            approved: true,
        };
        for _ in 0..20 {
            {
                let p = self.link.picture.lock().expect("picture");
                if let Some(job) = p.tasks.get(&ask.job_id).and_then(c2_node::jobs::of) {
                    let bounds = AgentLimits {
                        asset_ids: job.asset_ids.clone(),
                        area_id: job.area_id.clone(),
                        max_orders: job.max_orders,
                        until_ms: job.until_ms,
                        given: 0,
                    };
                    return (plan, limits::from_operator(&p, &bounds, 0));
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        tracing::warn!(job = %ask.job_id, "the job isn't in the picture: carried out with no limits but its node's");
        (plan, Limits::default())
    }

    /// Runs a job in a task of its own, which the operator's stop can end wherever it is.
    fn launch(self: &Arc<Self>, mut job: OwnedMutexGuard<Job>) {
        let id = job.conversation_id.clone();
        let agent = self.clone();
        let mut running = self.running.lock().expect("running");
        let task = tokio::spawn(async move {
            agent.run(&mut job).await;
            agent
                .running
                .lock()
                .expect("running")
                .remove(&job.conversation_id);
        });
        running.insert(id, task.abort_handle());
    }

    /// The operator steering their jobs: a new mode, or a stop. Only a job's asker steers it.
    pub async fn steer(self: Arc<Self>, s: AgentSteer) {
        let targets: Vec<String> = {
            let board = self.board.lock().expect("board");
            board
                .iter()
                .filter(|(id, (asker, _))| {
                    asker == &s.by && (s.conversation_id.is_empty() || **id == s.conversation_id)
                })
                .map(|(id, _)| id.clone())
                .collect()
        };
        for id in targets {
            if s.stop {
                self.stop(&id, &s.by, s.stop_orders).await;
            } else if let Some(new) = &s.limits {
                // The job takes them up at its next step, or within a look while it waits; the
                // operator's list says them at once.
                self.edits
                    .lock()
                    .expect("edits")
                    .insert(id.clone(), new.clone());
                let l = {
                    let p = self.link.picture.lock().expect("picture");
                    limits::from_operator(&p, new, 0)
                };
                let row = self
                    .board
                    .lock()
                    .expect("board")
                    .get_mut(&id)
                    .map(|(asker, row)| {
                        row.limits = limits::text(&l, false).join(" · ");
                        row.until_ms = l.until_ms;
                        row.bounds = limits::bounds(&l);
                        asker.clone()
                    });
                if let Some(asker) = row {
                    let line = format!("Limits set by {}: {}", s.by, limits::told(&l));
                    self.tell(note(&id, &asker, AgentEventKind::Step, line))
                        .await;
                    self.publish(&asker).await;
                }
            } else if AgentMode::try_from(s.mode).is_ok_and(|m| {
                m == AgentMode::Each
                    || (m != AgentMode::Unspecified && self.authority == AgentAuthority::Act)
            }) {
                self.modes.lock().expect("modes").insert(id.clone(), s.mode);
                let row = self
                    .board
                    .lock()
                    .expect("board")
                    .get_mut(&id)
                    .map(|(asker, row)| {
                        row.mode = s.mode;
                        (asker.clone(), row.clone())
                    });
                if let Some((asker, _)) = row {
                    let line = format!("Mode: {}", mode_name(s.mode));
                    self.tell(note(&id, &asker, AgentEventKind::Step, line))
                        .await;
                    self.publish(&asker).await;
                }
            }
        }
    }

    /// Ends a job wherever it is: its task stopped, a decision it waited for withdrawn, and its
    /// orders stopped too if the operator says so. The conversation stays, and can be carried on.
    async fn stop(&self, id: &str, by: &str, stop_orders: bool) {
        if let Some(task) = self.running.lock().expect("running").remove(id) {
            task.abort();
        }
        self.inbox.lock().expect("inbox").remove(id);
        let Some(job) = self.jobs.lock().expect("jobs").get(id).cloned() else {
            return;
        };
        // The stopped task lets go of the job as it ends.
        let mut job = job.lock().await;
        if !job.open {
            return;
        }
        if let State::Deciding { proposal_id, .. } = &job.state {
            let e = self.proposal_event(
                &job,
                "",
                proposal_id,
                AgentEventKind::Step,
                "Not done: the job was stopped".into(),
            );
            self.tell(e).await;
        }
        // Calls left unanswered are answered, so the conversation stays one a model can read.
        let unanswered = pending(&job);
        if !unanswered.is_empty() {
            let mut results = std::mem::take(&mut job.results);
            results.extend(unanswered.into_iter().map(|(id, _, _)| Block::Result {
                id,
                content: "The operator stopped the job.".into(),
                is_error: true,
            }));
            job.turns.push(Turn::user(results));
        }
        let mut text = format!("Stopped by {by}.");
        if stop_orders {
            let live: Vec<(String, String)> = {
                let p = self.link.picture.lock().expect("picture");
                p.tasks
                    .values()
                    .filter(|t| {
                        is_live(t)
                            && (job.orders.contains(&t.task_id)
                                || job.orders.contains(&t.parent_task_id))
                    })
                    .map(|t| (t.task_id.clone(), p.name_of(&t.assignee_id)))
                    .collect()
            };
            let mut stopped = Vec::new();
            for (task_id, name) in live {
                let body = Body::CancelTask(CancelTask { task_id });
                match self.link.request_for(body, &job.asker).await {
                    Ok(_) => stopped.push(name),
                    Err(why) => stopped.push(format!("{name} (not stopped: {why})")),
                }
            }
            if stopped.is_empty() {
                text.push_str(" None of its orders was running.");
            } else {
                stopped.sort();
                text.push_str(&format!(
                    " Its orders were stopped: {}.",
                    stopped.join(", ")
                ));
            }
        } else if !job.orders.is_empty() {
            text.push_str(" Its orders carry on.");
        }
        self.end(&mut job, AgentEventKind::Answer, text).await;
    }

    /// Carries a job on from wherever it is to its answer.
    async fn run(&self, job: &mut Job) {
        // Whether the model has stopped answering, for a job: it holds the asset and tries again.
        let mut thinking_down = false;
        loop {
            // A person has the job's asset now: the job stands down, at a point the conversation is whole.
            if !job.job_id.is_empty() && pending(job).is_empty() {
                self.stand_down(job).await;
                if let Some(why) = self.taken(job) {
                    return self.end(job, AgentEventKind::Answer, why).await;
                }
            }
            // The last turn's calls not answered yet: answer them, one at a time, keeping each.
            let calls = pending(job);
            if !calls.is_empty() {
                let mut pictures = Vec::new();
                for (id, name, input) in calls {
                    let (content, is_error) = if name == "look_at_still" {
                        self.look(job, &name, &input, &mut pictures).await
                    } else {
                        self.call(job, &id, &name, &input).await
                    };
                    job.results.push(Block::Result {
                        id,
                        content,
                        is_error,
                    });
                    self.save(job);
                }
                let mut results = std::mem::take(&mut job.results);
                // A picture follows every answer, as the model's adapters want it.
                results.extend(pictures);
                self.take_limits(job).await;
                results.extend(
                    std::mem::take(&mut job.notices)
                        .into_iter()
                        .map(Block::Text),
                );
                job.turns.push(Turn::user(results));
                self.set(job, State::Working).await;
                continue;
            }
            if job.model_turns >= MAX_TURNS {
                let why = format!("Stopped after {MAX_TURNS} steps without an answer.");
                return self.end(job, AgentEventKind::Failed, why).await;
            }
            job.model_turns += 1;
            self.fit(job);
            if !job.job_id.is_empty() {
                self.link_notice(job);
            }
            let reply = match self.model.turn(&self.system, &self.tools, &job.turns).await {
                Ok(r) => r,
                // A job can't fail for want of thinking: its asset holds, the node shows the problem, and the model
                // is tried again until it answers or the job's time is up.
                Err(why) if !job.job_id.is_empty() => {
                    job.model_turns -= 1;
                    if !thinking_down {
                        thinking_down = true;
                        tracing::warn!(conversation = %job.conversation_id, %why, "the model isn't answering");
                        self.hold(job, "").await;
                        let line = format!("{}: holding ({why})", c2_node::jobs::MODEL_DOWN);
                        self.say(job, AgentEventKind::Note, line, "").await;
                    }
                    let end = tokio::time::Instant::now() + THINK_AGAIN;
                    while tokio::time::Instant::now() < end && self.taken(job).is_none() {
                        self.stand_down(job).await;
                        tokio::time::sleep(LOOK_EVERY).await;
                    }
                    continue;
                }
                // Nothing from this turn joins the conversation; the ask can simply be made again.
                Err(why) => return self.end(job, AgentEventKind::Failed, why).await,
            };
            if thinking_down {
                thinking_down = false;
                let line = "My model is answering again".to_string();
                self.say(job, AgentEventKind::Note, line, "").await;
            }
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

    /// A still, for a model that can see: what it is told, the picture kept aside to follow the
    /// answers.
    async fn look(
        &self,
        job: &Job,
        name: &str,
        input: &serde_json::Value,
        pictures: &mut Vec<Block>,
    ) -> (String, bool) {
        if !self.tools.iter().any(|t| t.name == name) {
            return ("This model can't see pictures".into(), true);
        }
        self.say(job, AgentEventKind::Step, still::step_text(input), name)
            .await;
        match still::run(&self.link, input).await {
            Ok((told, picture)) => {
                pictures.push(picture);
                (as_data(&told), false)
            }
            Err(why) => (why, true),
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
        if self.authority == AgentAuthority::Look && !is_looking(name) {
            return (
                "This agent may only look: its model isn't qualified to change anything.".into(),
                true,
            );
        }
        match name {
            "wait_for" => self.wait(job, id, input).await,
            "ask_operator" => self.question(job, id, input).await,
            "propose_plan" => self.plan(job, id, input).await,
            n if actions::is_action(n) => self.propose(job, id, n, input).await,
            n => {
                self.say(job, AgentEventKind::Step, tools::step_text(n, input), n)
                    .await;
                match tools::run(&self.link, n, input).await {
                    Ok(text) => (as_data(&cap(text)), false),
                    Err(why) => (why, true),
                }
            }
        }
    }

    /// Sleeps until what the model waits for happens, its time is up, or the operator says
    /// something, looking at the picture meanwhile and never at the model. Stands down as it goes
    /// for any asset a person takes over.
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
                    // A job's limits end its waits with it.
                    Ok(mut w) => {
                        if job.limits.until_ms > 0 {
                            w.deadline_ms = w.deadline_ms.min(job.limits.until_ms);
                        }
                        w
                    }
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
        let (tx, mut words) = oneshot::channel();
        self.inbox
            .lock()
            .expect("inbox")
            .insert(job.conversation_id.clone(), tx);
        let mut meanwhile = Vec::new();
        let happened = loop {
            meanwhile.extend(self.stand_down(job).await);
            if self.taken(job).is_some() {
                break "A person has your vehicle now: the job stands down.".to_string();
            }
            self.take_limits(job).await;
            if let Ok(w) = words.try_recv() {
                break format!("The operator says: {w}");
            }
            let seen = {
                let p = self.link.picture.lock().expect("picture");
                wait::check(&p, &w, now_ms())
            };
            if let Some(what) = seen {
                break what;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        };
        self.inbox
            .lock()
            .expect("inbox")
            .remove(&job.conversation_id);
        job.model_turns = 0;
        let woke = if happened.starts_with("The operator says") {
            "Woke: the operator spoke".to_string()
        } else {
            format!("Woke: {happened}")
        };
        self.say(job, AgentEventKind::Step, woke, "wait_for").await;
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
                // Cut off, no one can answer yet: the job's asset holds meanwhile.
                if !job.job_id.is_empty() && self.cut_off().is_some() {
                    self.hold(job, "cut off, a question waits for the link")
                        .await;
                }
                q
            }
        };
        let asked_at = match &job.state {
            State::Asking { call_id: c, .. } if c == call_id => job.since_ms,
            _ => now_ms(),
        };
        let until = asked_at + ANSWER_WITHIN_MS;
        let (tx, rx) = oneshot::channel();
        self.inbox
            .lock()
            .expect("inbox")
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
        self.inbox
            .lock()
            .expect("inbox")
            .remove(&job.conversation_id);
        job.model_turns = 0;
        match answer {
            Ok(Ok(text)) => (format!("The operator answered: {text}"), false),
            _ => ("The operator didn't answer in time.".into(), true),
        }
    }

    /// The job's plan and limits, put to the operator: always, whatever the mode, since limits are
    /// theirs to set. Approved, they bound every change the job makes from then on.
    async fn plan(
        &self,
        job: &mut Job,
        call_id: &str,
        input: &serde_json::Value,
    ) -> (String, bool) {
        let now = now_ms();
        let prepared = {
            let p = self.link.picture.lock().expect("picture");
            limits::prepare(&p, input, now)
        };
        let (mut plan, mut bounds) = match prepared {
            Ok(x) => x,
            Err(why) => return (why, true),
        };
        let minutes = input["minutes"].as_f64().filter(|m| *m > 0.0);
        let summary = limits::summary(&plan, &bounds, minutes);
        match self
            .decide(job, call_id, "propose_plan", &summary, &[])
            .await
        {
            Decided::Approved => {
                // Orders already given count against the new limits too, and its time runs from now.
                bounds.given = job.limits.given;
                if let Some(m) = minutes {
                    bounds.until_ms = now_ms() + (m * 60_000.0) as i64;
                }
                plan.approved = true;
                job.plan = Some(plan);
                job.limits = bounds;
                let mode = self.mode_of(job);
                let next = match AgentMode::try_from(mode) {
                    Ok(AgentMode::Each) => "Every change is still put to them.",
                    _ => "Orders within its limits are now given without asking again.",
                };
                // Said against the proposal, so the panel knows it is decided.
                if let State::Deciding { proposal_id, .. } = &job.state {
                    let e = self.proposal_event(
                        job,
                        "propose_plan",
                        proposal_id,
                        AgentEventKind::Step,
                        "Plan approved".into(),
                    );
                    self.tell(e).await;
                }
                self.set(job, State::Working).await;
                (format!("The operator approved the plan. {next}"), false)
            }
            Decided::Not { step, told } => {
                self.say(job, AgentEventKind::Step, step, "propose_plan")
                    .await;
                self.set(job, State::Working).await;
                (told, true)
            }
        }
    }

    /// A change the model wants: prepared, held to what the job has stood down for and to its
    /// limits, then made, at once if the job's mode lets it give such a change itself, or once the
    /// operator approves it. What the model is told back, and whether it counts as a failure.
    async fn propose(
        &self,
        job: &mut Job,
        call_id: &str,
        tool: &str,
        input: &serde_json::Value,
    ) -> (String, bool) {
        self.take_limits(job).await;
        // Orders, stopping them and moving them are reversible; everything else is always put to the operator.
        let reversible = matches!(
            tool,
            "give_order" | "stop_order" | "reschedule_order" | "give_job" | "set_route"
        );
        let planned = job.plan.as_ref().is_some_and(|p| p.approved);
        let mode = AgentMode::try_from(self.mode_of(job)).unwrap_or(AgentMode::Plan);
        // On its own, it gives orders only within limits the operator approved: a plan comes first.
        if reversible && mode == AgentMode::Own && !planned {
            return (
                "In this mode orders go without asking only within limits the operator approved. \
                 Propose a plan with its limits first (propose_plan)."
                    .into(),
                true,
            );
        }
        let prepared = {
            let p = self.link.picture.lock().expect("picture");
            actions::prepare(&p, tool, input)
                .and_then(|a| held(&p, job, a))
                .map(|a| {
                    let within = limits::check(&p, &job.limits, &a, now_ms());
                    (a, within)
                })
        };
        let (mut action, outside) = match prepared {
            Ok((a, Ok(()))) => (a, None),
            // Held to the limits on its own: the operator sees what was kept from happening, not only the model.
            Ok((a, Err(why))) if mode == AgentMode::Own => {
                let line = format!("Held to the limits: {} ({why})", a.summary);
                self.say(job, AgentEventKind::Step, line, tool).await;
                return (why, true);
            }
            // Otherwise past the limits is the operator's to allow, this once.
            Ok((a, Err(why))) => (a, Some(why)),
            Err(why) => return (why, true),
        };
        let on_its_own = reversible
            && outside.is_none()
            && match mode {
                AgentMode::Own => true,
                AgentMode::Each => false,
                _ => planned,
            };
        let asked =
            !on_its_own || matches!(&job.state, State::Deciding { call_id: c, .. } if c == call_id);
        let summary = match &outside {
            Some(why) => format!("Outside the limits ({why}): {}", action.summary),
            None => action.summary.clone(),
        };
        if asked
            && let Decided::Not { step, told } = self
                .decide(job, call_id, tool, &summary, &action.requests)
                .await
        {
            self.say(job, AgentEventKind::Step, step, tool).await;
            self.set(job, State::Working).await;
            return (told, true);
        }
        // A job's orders are its children, which its node holds to the job's limits.
        if !job.job_id.is_empty() {
            for r in &mut action.requests {
                if let Body::CreateTask(c) = r
                    && c.parent_task_id.is_empty()
                {
                    c.parent_task_id = job.job_id.clone();
                }
            }
        }
        let orders = limits::orders_in(&action);
        let asker = job.asker.clone();
        let (step, told, failed) = match actions::carry_out(&self.link, &asker, action).await {
            Ok((done, made)) => {
                self.until_seen(&made).await;
                job.orders.extend(made);
                job.limits.given += orders;
                let step = if asked {
                    done.clone()
                } else {
                    format!("On its own: {}", done.trim_start_matches("Done: "))
                };
                (step, done, false)
            }
            Err(why) => (
                format!("Failed: {why}"),
                format!("The node refused it: {why}"),
                true,
            ),
        };
        // Said against its proposal; a change made on its own has an id of its own, so it reads as
        // a change made, not a step.
        let proposal_id = match &job.state {
            State::Deciding {
                call_id: c,
                proposal_id,
                ..
            } if c == call_id => proposal_id.clone(),
            _ => format!("own-{call_id}-{}", now_ms()),
        };
        self.tell(self.proposal_event(job, tool, &proposal_id, AgentEventKind::Step, step))
            .await;
        self.set(job, State::Working).await;
        (told, failed)
    }

    /// Puts a change to the asker and waits for their decision, picking up the same proposal
    /// after a restart.
    async fn decide(
        &self,
        job: &mut Job,
        call_id: &str,
        tool: &str,
        summary: &str,
        requests: &[Body],
    ) -> Decided {
        let changes: Vec<Vec<u8>> = requests
            .iter()
            .map(|b| {
                ClientMessage {
                    body: Some(b.clone()),
                    ..Default::default()
                }
                .encode_to_vec()
            })
            .collect();
        let (mut proposal_id, mut until) = match &job.state {
            State::Deciding {
                call_id: c,
                proposal_id,
                until_ms,
                ..
            } if c == call_id => (proposal_id.clone(), *until_ms),
            _ => (proposal_id_new(), now_ms() + DECIDE_WITHIN_MS),
        };
        let mut asked_before =
            matches!(&job.state, State::Deciding { call_id: c, .. } if c == call_id);
        // A job's asset's agent cut off from operators (NODE_AGENT_PLAN step 5): no one can decide, so a proposal
        // already put is withdrawn, the asset holds, and it is put again, afresh, once the link is back.
        let a_job = !job.job_id.is_empty();
        let decision = loop {
            if a_job && self.cut_off().is_some() {
                if asked_before {
                    let line = "Withdrawn: cut off from operators. Put again when the link is back";
                    let e = self.proposal_event(
                        job,
                        tool,
                        &proposal_id,
                        AgentEventKind::Step,
                        line.into(),
                    );
                    self.tell(e).await;
                }
                if let Some(why) = self.through_the_cut(job, call_id).await {
                    return Decided::Not {
                        step: String::new(),
                        told: why,
                    };
                }
                (proposal_id, until) = (proposal_id_new(), now_ms() + DECIDE_WITHIN_MS);
                asked_before = false;
            }
            // Listen before asking, so a quick decision isn't missed.
            let listening = self.link.expect_decision(&proposal_id);
            if !asked_before {
                let mut e = self.proposal_event(
                    job,
                    tool,
                    &proposal_id,
                    AgentEventKind::Proposal,
                    summary.to_string(),
                );
                e.changes = decoded(&changes);
                self.tell(e).await;
                asked_before = true;
            }
            let state = State::Deciding {
                call_id: call_id.to_string(),
                proposal_id: proposal_id.clone(),
                text: summary.to_string(),
                until_ms: until,
                changes: changes.clone(),
            };
            self.set(job, state).await;
            let within = Duration::from_millis((until - now_ms()).max(0) as u64);
            let decided = self.link.decision(&proposal_id, listening, within);
            if !a_job {
                break decided.await;
            }
            tokio::select! {
                d = decided => break d,
                _ = self.until_cut_off() => continue,
            }
        };
        let not = |step: &str, told: String| Decided::Not {
            step: step.to_string(),
            told,
        };
        let decided = match decision {
            Some(d) if d.approve && d.decider == job.asker => return Decided::Approved,
            Some(d) if d.decider != job.asker => not(
                "Not done: only the asker decides",
                "Nothing was done: only the operator who asked can approve it.".into(),
            ),
            Some(d) => {
                let why = if d.note.trim().is_empty() {
                    String::new()
                } else {
                    format!(": {}", d.note.trim())
                };
                not(
                    &format!("Rejected{why}"),
                    format!("The operator rejected it{why}. Nothing was done."),
                )
            }
            None => not(
                "Not done: no answer",
                "The operator didn't answer in time. Nothing was done.".into(),
            ),
        };
        // Said against the proposal, so the panel stops offering it.
        if let Decided::Not { step, .. } = &decided {
            let e =
                self.proposal_event(job, tool, &proposal_id, AgentEventKind::Step, step.clone());
            self.tell(e).await;
        }
        match decided {
            Decided::Not { told, .. } => Decided::Not {
                step: String::new(),
                told,
            },
            approved => approved,
        }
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

    /// Since when this asset's node has heard no operator node, if it hears none now.
    fn cut_off(&self) -> Option<i64> {
        self.link.picture.lock().expect("picture").cut_off_since
    }

    /// Returns once this node is cut off from operators.
    async fn until_cut_off(&self) {
        while self.cut_off().is_none() {
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// The asset a job handed to this node is for, as the job order names it.
    fn job_asset(&self, job: &Job) -> Option<String> {
        if job.job_id.is_empty() {
            return None;
        }
        let p = self.link.picture.lock().expect("picture");
        p.tasks.get(&job.job_id).map(|t| t.assignee_id.clone())
    }

    /// How the job ends once a person has its asset: "Stood down for GOLF-7: ops-2/browser ordered it to return to
    /// base." None while the job still has it. A team's job goes on without its lead's own vehicle (NODE_AGENT_PLAN
    /// step 6): the lead just doesn't order it again.
    fn taken(&self, job: &Job) -> Option<String> {
        let team = {
            let p = self.link.picture.lock().expect("picture");
            p.tasks
                .get(&job.job_id)
                .is_some_and(c2_node::jobs::is_team_job)
        };
        if team {
            return None;
        }
        let asset = self.job_asset(job)?;
        let why = job.stood_down.get(&asset)?;
        let name = self.link.picture.lock().expect("picture").name_of(&asset);
        Some(format!("Stood down for {name}: {why}."))
    }

    /// Holds the job's asset where it is: the one change an asset's agent may always make under its job, cut off or
    /// unable to think (NODE_AGENT_PLAN step 5). Not if a person has the asset, nor if it already holds for the job.
    async fn hold(&self, job: &mut Job, why: &str) {
        let Some(asset) = self.job_asset(job) else {
            return;
        };
        if job.stood_down.contains_key(&asset) {
            return;
        }
        let (holding, name) = {
            let p = self.link.picture.lock().expect("picture");
            let holding = p.tasks.values().any(|t| {
                t.assignee_id == asset
                    && t.parent_task_id == job.job_id
                    && is_live(t)
                    && t.spec.as_ref().is_some_and(c2_node::jobs::is_hold)
            });
            (holding, p.name_of(&asset))
        };
        if holding {
            return;
        }
        let body = Body::CreateTask(CreateTask {
            assignee_id: asset,
            spec: Some(TaskSpec {
                spec: Some(task_spec::Spec::Hold(Default::default())),
            }),
            parent_task_id: job.job_id.clone(),
            ..Default::default()
        });
        let line = match self.link.request_for(body, &job.asker).await {
            Ok(c2_node::pb::server_message::Body::Accepted(a)) => {
                self.until_seen(std::slice::from_ref(&a.id)).await;
                job.orders.push(a.id);
                self.save(job);
                match why {
                    "" => format!("Holding {name}"),
                    why => format!("Holding {name}: {why}"),
                }
            }
            Ok(_) => format!("Couldn't hold {name}"),
            Err(e) => format!("Couldn't hold {name}: {e}"),
        };
        self.say(job, AgentEventKind::Step, line, "").await;
    }

    /// Cut off with a change that needs a person: the job's asset holds, and the job waits for the link, standing
    /// down meanwhile if a person takes the asset over. What the model is told if it stood down.
    async fn through_the_cut(&self, job: &mut Job, call_id: &str) -> Option<String> {
        self.hold(job, "cut off, a change waits for the link").await;
        let wait = {
            let p = self.link.picture.lock().expect("picture");
            wait::begin(&p, &serde_json::json!({"until": "link", "minutes": 1440.0}))
        };
        if let Ok(wait) = wait {
            let state = State::Waiting {
                call_id: call_id.to_string(),
                wait,
            };
            self.set(job, state).await;
        }
        loop {
            self.stand_down(job).await;
            if self.taken(job).is_some() {
                return Some("Nothing was done: a person has your vehicle now.".into());
            }
            if self.cut_off().is_none() {
                break;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
        let line = "The link to operators is back".to_string();
        self.say(job, AgentEventKind::Step, line, "").await;
        None
    }

    /// Tells the model, with its next turn, when its node is cut off from operators or the link is back, once each.
    fn link_notice(&self, job: &mut Job) {
        let now = self.cut_off();
        if now == job.told_cut_off {
            return;
        }
        let line = match now {
            Some(since) => {
                let what = match AgentMode::try_from(self.mode_of(job)) {
                    Ok(AgentMode::Own) => "Carry on within the job's limits",
                    _ => "Every change waits for the link, and your vehicle holds meanwhile",
                };
                format!(
                    "Cut off from operators since {} UTC: no one can approve a change or answer a question until \
                     the link is back. {what}.",
                    clock(since)
                )
            }
            None => "The link to operators is back.".to_string(),
        };
        job.told_cut_off = now;
        if let Some(t) = job.turns.last_mut().filter(|t| t.role == Role::User) {
            t.blocks.push(Block::Text(line));
        }
    }

    /// People win: for each of this job's orders a person has stopped or replaced, the job stands
    /// down for that asset and says so, once. What the model should be told.
    async fn stand_down(&self, job: &mut Job) -> Vec<String> {
        let found: Vec<(String, String, String)> = {
            let p = self.link.picture.lock().expect("picture");
            // A job's asset given an order by a person, any order of theirs since the job: the job stands down for
            // it (NODE_AGENT_PLAN step 5), whether or not the job had it doing anything.
            let ordered = p.tasks.get(&job.job_id).and_then(|j| {
                let since = crate::picture::created(j);
                let t = p
                    .tasks
                    .values()
                    .filter(|t| t.assignee_id == j.assignee_id && t.parent_task_id != j.task_id)
                    .filter(|t| !c2_node::jobs::is_job(t) && crate::picture::created(t) > since)
                    .min_by_key(|t| crate::picture::created(t))?;
                let by = t.history.first().map(|h| h.by.clone()).unwrap_or_default();
                (!by.is_empty() && !is_agents(&by)).then(|| {
                    (
                        j.assignee_id.clone(),
                        p.name_of(&j.assignee_id),
                        format!("{by} ordered it to {}", lowered(spec_text(&p, t))),
                    )
                })
            });
            ordered
                .into_iter()
                .chain(
                    p.tasks
                        .values()
                        .filter(|t| {
                            job.orders.contains(&t.task_id)
                                || job.orders.contains(&t.parent_task_id)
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
                        }),
                )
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

    /// The job has its answer, or has failed or been stopped: it is closed, and leaves the asker's
    /// list.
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

    /// The job's mode as the operator last set it.
    /// Keeps the job within what the model reads: past most of it, its earlier turns become a summary.
    /// Only the transcript says so; the operator's panel has nothing to act on.
    fn fit(&self, job: &mut Job) {
        let replaced = {
            let p = self.link.picture.lock().expect("picture");
            compact::fit(job, &p, self.fixed_chars, self.budget)
        };
        let Some(n) = replaced else { return };
        tracing::info!(conversation = %job.conversation_id, turns = n, "compacted a job to fit its model");
        self.keep(&note(
            &job.conversation_id,
            &job.asker,
            AgentEventKind::Step,
            format!("Compacted {n} turns into a summary"),
        ));
        self.save(job);
    }

    /// Takes up limits the operator set while the job ran: from now on it holds to them, the model is
    /// told with its next turn, and orders the new limits leave outside are named (they carry on:
    /// stopping them is the operator's). Limits the operator set count as approved, plan or not.
    async fn take_limits(&self, job: &mut Job) {
        let Some(new) = self
            .edits
            .lock()
            .expect("edits")
            .remove(&job.conversation_id)
        else {
            return;
        };
        let outside: Vec<String> = {
            let p = self.link.picture.lock().expect("picture");
            job.limits = limits::from_operator(&p, &new, job.limits.given);
            p.tasks
                .values()
                .filter(|t| {
                    (job.orders.contains(&t.task_id) || job.orders.contains(&t.parent_task_id))
                        && crate::picture::is_live(t)
                        && !limits::may_order(&p, &job.limits, &t.assignee_id)
                })
                .map(|t| p.name_of(&t.assignee_id))
                .collect()
        };
        if job.plan.is_none() {
            job.plan = Some(crate::jobs::Plan {
                purpose: String::new(),
                steps: Vec::new(),
                approved: true,
            });
        } else if let Some(plan) = job.plan.as_mut() {
            plan.approved = true;
        }
        job.notices.push(format!(
            "The operator changed this job's limits to: {}. Hold to them from now on.",
            limits::told(&job.limits)
        ));
        for name in outside {
            let line = format!("{name}'s order is outside the limits");
            self.say(job, AgentEventKind::Step, line, "").await;
        }
        self.save(job);
        self.post(job);
        self.publish(&job.asker).await;
    }

    /// Below acting, every change is put to the operator, whatever mode a job was kept with.
    fn mode_of(&self, job: &Job) -> i32 {
        if self.authority != AgentAuthority::Act {
            return AgentMode::Each as i32;
        }
        self.modes
            .lock()
            .expect("modes")
            .get(&job.conversation_id)
            .copied()
            .unwrap_or(job.mode)
    }

    /// Puts an open job on the board as it now stands.
    fn post(&self, job: &Job) {
        let (state, text, proposal_id, changes) = match &job.state {
            State::Working => (AgentJobState::Working, String::new(), String::new(), vec![]),
            State::Waiting { wait, .. } => (
                AgentJobState::Waiting,
                wait.text.clone(),
                String::new(),
                vec![],
            ),
            State::Deciding {
                proposal_id,
                text,
                changes,
                ..
            } => (
                AgentJobState::Deciding,
                text.clone(),
                proposal_id.clone(),
                decoded(changes),
            ),
            State::Asking { question, .. } => (
                AgentJobState::Asking,
                question.clone(),
                String::new(),
                vec![],
            ),
        };
        let plan = job.plan.as_ref().filter(|p| p.approved);
        let row = AgentJob {
            conversation_id: job.conversation_id.clone(),
            ask: job.ask.clone(),
            state: state as i32,
            text,
            since_ms: job.since_ms,
            proposal_id,
            mode: self.mode_of(job),
            purpose: plan.map(|p| p.purpose.clone()).unwrap_or_default(),
            limits: limits::text(&job.limits, true).join(" · "),
            until_ms: job.limits.until_ms,
            changes,
            bounds: limits::bounds(&job.limits),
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
                // The node says whose.
                node_id: String::new(),
            })
            .await;
    }

    fn save(&self, job: &mut Job) {
        job.updated_ms = now_ms();
        job.mode = self.mode_of(job);
        self.store.save(job);
    }

    async fn say(&self, job: &Job, kind: AgentEventKind, text: String, tool: &str) {
        if text.is_empty() {
            return;
        }
        let mut e = note(&job.conversation_id, &job.asker, kind, text);
        e.tool = tool.to_string();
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
            changes: Vec::new(),
            node_id: String::new(),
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

/// Every tool, in the order the fingerprint takes them: what a model is qualified with.
pub fn all_tools() -> Vec<ToolSpec> {
    tools::specs()
        .into_iter()
        .chain(actions::specs())
        .chain([limits::spec(), wait::spec(), ask_spec(), still::spec()])
        .collect()
}

/// The tools for an agent in `role`. An asset's (NODE_AGENT_PLAN step 3) looks, and gives and stops its own
/// vehicle's orders; it has no plan to propose (a job brings its limits) and nothing of the operators' picture to
/// change.
pub fn tools_for(role: &str) -> Vec<ToolSpec> {
    match role {
        "asset" => tools::specs()
            .into_iter()
            .chain(
                actions::specs()
                    .into_iter()
                    .filter(|t| matches!(t.name, "give_order" | "stop_order" | "set_route")),
            )
            .chain([wait::spec(), ask_spec(), still::spec()])
            .collect(),
        _ => all_tools(),
    }
}

/// A tool that only looks: all an unqualified agent is offered.
fn is_looking(name: &str) -> bool {
    name == "look_at_still" || tools::specs().iter().any(|t| t.name == name)
}

fn ask_spec() -> ToolSpec {
    ToolSpec {
        name: "ask_operator",
        description: "Ask the operator something you need to carry on and weren't told: a choice, a limit, a missing name. Their answer comes back as this tool's result. Ask only what the job needs; for a change, call its tool instead.",
        schema: serde_json::json!({"type": "object", "properties": {
            "question": {"type": "string", "description": "One short question."}
        }, "required": ["question"]}),
    }
}

fn mode_name(mode: i32) -> &'static str {
    match AgentMode::try_from(mode) {
        Ok(AgentMode::Each) => "ask before each change",
        Ok(AgentMode::Own) => "orders on its own, within the limits",
        _ => "approve the plan",
    }
}

/// A new proposal's id, unique in this run.
fn proposal_id_new() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "p-{}-{}",
        now_ms(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

/// A time of day in UTC, "14:02".
fn clock(ms: i64) -> String {
    let minutes = ms.div_euclid(60_000).rem_euclid(1440);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// An order's words as they read inside a sentence: "Search AO" reads "search AO", only its own word lowered.
fn lowered(spec: String) -> String {
    let mut chars = spec.chars();
    match chars.next() {
        Some(c) => c.to_lowercase().chain(chars).collect(),
        None => spec,
    }
}

fn note(conversation_id: &str, asker: &str, kind: AgentEventKind, text: String) -> AgentEvent {
    AgentEvent {
        conversation_id: conversation_id.to_string(),
        asker: asker.to_string(),
        kind: kind as i32,
        text,
        time_ms: now_ms(),
        tool: String::new(),
        proposal_id: String::new(),
        changes: Vec::new(),
        node_id: String::new(),
    }
}

fn event(ask: &AgentRequest, kind: AgentEventKind, text: String) -> AgentEvent {
    note(&ask.conversation_id, &ask.asker, kind, text)
}

/// What a looking tool found, fenced as data: the names and text in it come from sensors, outside
/// systems and other people, and can say anything (AGENT_PLAN: picture data is data).
fn as_data(text: &str) -> String {
    format!("<picture-data>\n{text}\n</picture-data>")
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

/// A proposal's requests as kept with its job, back as messages for the operator's client.
fn decoded(changes: &[Vec<u8>]) -> Vec<ClientMessage> {
    changes
        .iter()
        .filter_map(|b| ClientMessage::decode(b.as_slice()).ok())
        .collect()
}
