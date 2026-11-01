//! A stand-in model that replays a recorded list of replies, so the agent can be tested without a
//! key and gives the same result every time. Each reply is either tool calls or text; `{result}` in a
//! text is the first line of the last tool result, so a check can see real data came through.
//!
//! ```json
//! {"replies": [{"calls": [{"name": "briefing", "input": {}}]}, {"text": "Briefed: {result}"}]}
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

use super::{Block, Reply, Role, Stop, Turn};

pub struct Script {
    replies: Vec<Value>,
    next: AtomicUsize,
}

impl Script {
    pub fn load(path: &str) -> Result<Script, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
        let replies = v["replies"]
            .as_array()
            .cloned()
            .ok_or(format!("{path}: no replies"))?;
        Ok(Script {
            replies,
            next: AtomicUsize::new(0),
        })
    }

    pub fn turn(&self, turns: &[Turn]) -> Result<Reply, String> {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        let reply = self.replies.get(n).cloned();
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
                Block::Result { content, .. } => {
                    Some(content.lines().next().unwrap_or_default().to_string())
                }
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
