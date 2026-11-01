//! A stand-in model that replays a recorded list of replies, so the agent can be tested without a
//! key and gives the same result every time. Each reply is either tool calls or text; `{result}` in a
//! text is the first line of the last tool result, so a check can see real data came through.
//!
//! ```json
//! {"replies": [{"calls": [{"name": "briefing", "input": {}}]}, {"text": "Briefed: {result}"}]}
//! ```
//!
//! A job's replies can instead be tied to an ask, by words in it: the reply is then chosen by how
//! many the model has given since the latest such ask in the conversation, which a restart keeps, so
//! a job carried on after a restart picks up its script where it was.
//!
//! ```json
//! {"replies": [], "jobs": [{"ask": "then bring them home", "replies": [...]}]}
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

use super::{Block, Reply, Role, Stop, Turn};

pub struct Script {
    replies: Vec<Value>,
    next: AtomicUsize,
    /// Replies for a conversation whose first ask has these words.
    jobs: Vec<(String, Vec<Value>)>,
}

impl Script {
    pub fn load(path: &str) -> Result<Script, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
        let replies = v["replies"]
            .as_array()
            .cloned()
            .ok_or(format!("{path}: no replies"))?;
        let jobs = v["jobs"]
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|j| {
                        let ask = j["ask"].as_str().unwrap_or_default().to_string();
                        (ask, j["replies"].as_array().cloned().unwrap_or_default())
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Script {
            replies,
            next: AtomicUsize::new(0),
            jobs,
        })
    }

    pub fn turn(&self, turns: &[Turn]) -> Result<Reply, String> {
        // The latest ask with a job's words, and how far into it the conversation is.
        let job = turns.iter().enumerate().rev().find_map(|(i, t)| {
            let said = t.blocks.iter().find_map(|b| match b {
                Block::Text(x) if t.role == Role::User => Some(x.as_str()),
                _ => None,
            })?;
            let (_, replies) = self
                .jobs
                .iter()
                .find(|(words, _)| said.contains(words.as_str()))?;
            Some((i, replies))
        });
        let (n, reply) = match job {
            Some((i, replies)) => {
                // A job compacted to fit the model's context says how many replies its summary stands for.
                let summarised = turns[i].blocks.iter().find_map(|b| match b {
                    Block::Text(x) => x
                        .strip_prefix(crate::compact::OPEN)
                        .and_then(|n| n.split('"').next())
                        .and_then(|n| n.parse::<usize>().ok()),
                    _ => None,
                });
                let n = summarised.unwrap_or(0)
                    + turns[i..]
                        .iter()
                        .filter(|t| t.role == Role::Assistant)
                        .count();
                (n, replies.get(n).cloned())
            }
            None => {
                let n = self.next.fetch_add(1, Ordering::Relaxed);
                (n, self.replies.get(n).cloned())
            }
        };
        let Some(reply) = reply else {
            return Ok(text("The script has ended.".into()));
        };
        if let Some(calls) = reply["calls"].as_array() {
            let blocks = calls
                .iter()
                .enumerate()
                .map(|(i, c)| Block::Call {
                    id: format!("call-{n}-{i}"),
                    name: c["name"].as_str().unwrap_or_default().to_string(),
                    input: c["input"].clone(),
                })
                .collect();
            let notes = reply["note"]
                .as_str()
                .map(|n| vec![n.to_string()])
                .unwrap_or_default();
            return Ok(Reply {
                turn: Turn {
                    role: Role::Assistant,
                    blocks,
                    raw: None,
                },
                stop: Stop::Tools,
                notes,
            });
        }
        let last = turns
            .iter()
            .rev()
            .flat_map(|t| &t.blocks)
            .find_map(|b| match b {
                // The first line of what it says, inside the fence a looking tool's answer comes in.
                Block::Result { content, .. } => Some(
                    content
                        .lines()
                        .find(|l| {
                            !l.starts_with("<picture-data") && !l.starts_with("</picture-data")
                        })
                        .unwrap_or_default()
                        .to_string(),
                ),
                _ => None,
            });
        let said = reply["text"].as_str().unwrap_or_default();
        Ok(text(said.replace("{result}", &last.unwrap_or_default())))
    }
}

fn text(t: String) -> Reply {
    Reply {
        turn: Turn {
            role: Role::Assistant,
            blocks: vec![Block::Text(t)],
            raw: None,
        },
        stop: Stop::Done,
        notes: Vec::new(),
    }
}
