//! One operator's conversation with the agent: their ask, the model's turns and its tool calls, until
//! it answers. Append-only: nothing said is ever edited or taken back, so a model's reasoning stays
//! valid across the conversation and the prompt cache keeps hitting. Each step is reported to the
//! asker as it happens, and kept in the transcript.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::{Arc, Mutex};

use c2_node::pb::{AgentEvent, AgentEventKind, AgentRequest};
use tokio::sync::Mutex as AsyncMutex;

use crate::actions;
use crate::link::Link;
use crate::model::{Block, Model, Stop, ToolSpec, Turn};
use crate::picture::now_ms;
use crate::prompt::SYSTEM;
use crate::tools;

/// Model turns one ask may take before it is stopped.
const MAX_TURNS: usize = 16;
/// Longest tool answer passed to the model; past it, the model is told to narrow the question.
const MAX_RESULT: usize = 8_000;
/// How long a proposal waits for the operator before it lapses, unmade.
const DECIDE_WITHIN: std::time::Duration = std::time::Duration::from_secs(600);

pub struct Agent {
    pub link: Link,
    pub model: Model,
    pub tools: Vec<ToolSpec>,
    /// Each conversation's turns, by id. One ask at a time in a conversation.
    conversations: Mutex<HashMap<String, Arc<AsyncMutex<Vec<Turn>>>>>,
    transcript: Option<Mutex<std::fs::File>>,
}

impl Agent {
    pub fn new(link: Link, model: Model, transcript: Option<std::fs::File>) -> Agent {
        Agent {
            link,
            model,
            tools: tools::specs().into_iter().chain(actions::specs()).collect(),
            conversations: Mutex::default(),
            transcript: transcript.map(Mutex::new),
        }
    }

    /// Carries one ask through to an answer, reporting every step to the asker.
    pub async fn handle(&self, ask: AgentRequest) {
        let turns = self
            .conversations
            .lock()
            .expect("conversations")
            .entry(ask.conversation_id.clone())
            .or_default()
            .clone();
        let mut turns = turns.lock().await;
        let say = |kind: AgentEventKind, text: String, tool: &str| AgentEvent {
            conversation_id: ask.conversation_id.clone(),
            asker: ask.asker.clone(),
            kind: kind as i32,
            text,
            time_ms: now_ms(),
            tool: tool.to_string(),
            proposal_id: String::new(),
        };
        self.keep(&say(AgentEventKind::Asked, ask.text.clone(), ""));
        turns.push(Turn::user(vec![Block::Text(ask.text.clone())]));
        for _ in 0..MAX_TURNS {
            let reply = match self.model.turn(SYSTEM, &self.tools, &turns).await {
                Ok(r) => r,
                Err(why) => {
                    // Nothing from this turn joins the conversation; the ask can simply be made again.
                    turns.pop();
                    return self.tell(say(AgentEventKind::Failed, why, "")).await;
                }
            };
            for note in &reply.notes {
                self.tell(say(AgentEventKind::Note, note.clone(), "")).await;
            }
            turns.push(reply.turn.clone());
            match reply.stop {
                Stop::Tools => {
                    let mut results = Vec::new();
                    for b in &reply.turn.blocks {
                        match b {
                            Block::Text(t) if !t.trim().is_empty() => {
                                self.tell(say(AgentEventKind::Note, t.trim().to_string(), ""))
                                    .await;
                            }
                            Block::Call { id, name, input } if actions::is_action(name) => {
                                let (content, is_error) = self.propose(&ask, name, input).await;
                                results.push(Block::Result {
                                    id: id.clone(),
                                    content,
                                    is_error,
                                });
                            }
                            Block::Call { id, name, input } => {
                                self.tell(say(
                                    AgentEventKind::Step,
                                    tools::step_text(name, input),
                                    name,
                                ))
                                .await;
                                let (content, is_error) =
                                    match tools::run(&self.link, name, input).await {
                                        Ok(text) => (cap(text), false),
                                        Err(why) => (why, true),
                                    };
                                results.push(Block::Result {
                                    id: id.clone(),
                                    content,
                                    is_error,
                                });
                            }
                            _ => {}
                        }
                    }
                    turns.push(Turn::user(results));
                }
                Stop::Done => {
                    let text = said(&reply.turn);
                    return self.tell(say(AgentEventKind::Answer, text, "")).await;
                }
                Stop::Refused(why) => {
                    return self
                        .tell(say(
                            AgentEventKind::Failed,
                            format!("The model declined: {why}"),
                            "",
                        ))
                        .await;
                }
                Stop::Cut => {
                    let text = said(&reply.turn);
                    let why = "The answer ran out of room. Ask a narrower question.";
                    let text = if text.is_empty() {
                        why.to_string()
                    } else {
                        format!("{text}\n\n({why})")
                    };
                    return self.tell(say(AgentEventKind::Answer, text, "")).await;
                }
            }
        }
        let why = format!("Stopped after {MAX_TURNS} steps without an answer.");
        self.tell(say(AgentEventKind::Failed, why, "")).await;
    }

    /// A change the model wants: prepared, put to the asker, and made only if they approve. What the
    /// model is told back: what happened, and whether it counts as a failure.
    async fn propose(
        &self,
        ask: &AgentRequest,
        tool: &str,
        input: &serde_json::Value,
    ) -> (String, bool) {
        let prepared = {
            let p = self.link.picture.lock().expect("picture");
            actions::prepare(&p, tool, input)
        };
        let action = match prepared {
            Ok(a) => a,
            Err(why) => return (why, true),
        };
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let proposal_id = format!(
            "p-{}-{}",
            now_ms(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let event = |kind: AgentEventKind, text: String| AgentEvent {
            conversation_id: ask.conversation_id.clone(),
            asker: ask.asker.clone(),
            kind: kind as i32,
            text,
            time_ms: now_ms(),
            tool: tool.to_string(),
            proposal_id: proposal_id.clone(),
        };
        // Listen before asking, so a quick decision isn't missed.
        let listening = self.link.expect_decision(&proposal_id);
        self.tell(event(AgentEventKind::Proposal, action.summary.clone()))
            .await;
        let decision = self
            .link
            .decision(&proposal_id, listening, DECIDE_WITHIN)
            .await;
        let (step, told, failed) = match decision {
            Some(d) if d.approve && d.decider == ask.asker => {
                match actions::carry_out(&self.link, &ask.asker, action).await {
                    Ok(done) => (done.clone(), done, false),
                    Err(why) => (
                        format!("Failed: {why}"),
                        format!("It was approved, but the node refused it: {why}"),
                        true,
                    ),
                }
            }
            Some(d) if d.decider != ask.asker => (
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
        self.tell(event(AgentEventKind::Step, step)).await;
        (told, failed)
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
