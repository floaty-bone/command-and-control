//! A local model in the slot (AGENT_PLAN step 6, brought forward): any server that speaks the
//! OpenAI-style chat endpoint, which Ollama, llama.cpp's server and vLLM all do. No key, no internet:
//! the model runs on this machine. `C2_LOCAL_URL` points at the server (default Ollama's,
//! `http://127.0.0.1:11434/v1`); the context it gets is the server's to set (Ollama:
//! `OLLAMA_CONTEXT_LENGTH`).
//!
//! The conversation keeps the same neutral turns as any other model; only this file knows the shape
//! the server wants. A small model's reasoning, when it returns one, isn't sent back: the format has
//! no place for it.

use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::header::{CONTENT_TYPE, HOST};
use hyper::{Method, Uri};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;

use super::{Block, Reply, Role, Stop, ToolSpec, Turn};

/// A turn on a laptop GPU can take a while, more so the first one, which loads the model.
const TIMEOUT: Duration = Duration::from_secs(600);
const MAX_TOKENS: u32 = 4_096;

pub struct Local {
    pub model: String,
    host: String,
    port: u16,
    path: String,
    /// Whether the model reasons before answering, for one that can (`C2_AGENT_THINK`, default on).
    think: bool,
}

impl Local {
    pub fn new(model: &str) -> Result<Local, String> {
        let base: Uri = std::env::var("C2_LOCAL_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:11434/v1".into())
            .parse()
            .map_err(|e| format!("C2_LOCAL_URL: {e}"))?;
        if base.scheme_str() != Some("http") {
            return Err(
                "C2_LOCAL_URL must be http:// (a server on this machine or this network)".into(),
            );
        }
        Ok(Local {
            model: model.to_string(),
            host: base.host().ok_or("C2_LOCAL_URL has no host")?.to_string(),
            port: base.port_u16().unwrap_or(80),
            path: format!("{}/chat/completions", base.path().trim_end_matches('/')),
            think: std::env::var("C2_AGENT_THINK").map_or(true, |v| v != "0" && v != "off"),
        })
    }

    pub async fn turn(
        &self,
        system: &str,
        tools: &[ToolSpec],
        turns: &[Turn],
    ) -> Result<Reply, String> {
        let mut messages = vec![json!({"role": "system", "content": system})];
        for t in turns {
            messages.extend(wire(t));
        }
        let body = json!({
            "model": self.model,
            "messages": messages,
            "tools": tools.iter().map(|t| json!({
                "type": "function",
                "function": {"name": t.name, "description": t.description, "parameters": t.schema},
            })).collect::<Vec<_>>(),
            "max_tokens": MAX_TOKENS,
            "temperature": 0.2,
            "reasoning_effort": if self.think { "medium" } else { "none" },
            "stream": false,
        });
        let v = self.post(&self.path, &body).await?;
        reply(&v)
    }

    /// Whether the model can see pictures: Ollama lists `vision` in its capabilities. Another server,
    /// or no answer, is taken as no.
    pub async fn sees(&self) -> bool {
        let root = self.path.trim_end_matches("/chat/completions");
        let root = root.strip_suffix("/v1").unwrap_or(root);
        let show = format!("{root}/api/show");
        match self.post(&show, &json!({"model": self.model})).await {
            Ok(v) => v["capabilities"]
                .as_array()
                .is_some_and(|c| c.iter().any(|x| x == "vision")),
            Err(_) => false,
        }
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        let tcp = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|e| {
                format!(
                    "can't reach the local model server at {}:{}: {e}",
                    self.host, self.port
                )
            })?;
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tcp))
            .await
            .map_err(|e| e.to_string())?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let request = hyper::Request::builder()
            .method(Method::POST)
            .uri(path)
            .header(HOST, format!("{}:{}", self.host, self.port))
            .header(CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(body.to_string())))
            .map_err(|e| e.to_string())?;
        let response = tokio::time::timeout(TIMEOUT, sender.send_request(request))
            .await
            .map_err(|_| "the local model took too long".to_string())?
            .map_err(|e| e.to_string())?;
        let status = response.status();
        let bytes = tokio::time::timeout(TIMEOUT, response.into_body().collect())
            .await
            .map_err(|_| "the local model's answer was cut off".to_string())?
            .map_err(|e| e.to_string())?
            .to_bytes();
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if !status.is_success() {
            let why = v["error"]["message"]
                .as_str()
                .or(v["error"].as_str())
                .unwrap_or("no reason given");
            return Err(format!("the local model server answered {status}: {why}"));
        }
        Ok(v)
    }
}

/// One neutral turn as chat messages: an assistant turn with its tool calls, or the user's text and
/// each tool result as a message of its own.
fn wire(t: &Turn) -> Vec<Value> {
    if t.role == Role::Assistant {
        let text: Vec<&str> = t
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Text(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        let calls: Vec<Value> = t
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Call { id, name, input } => Some(json!({
                    "id": id,
                    "type": "function",
                    "function": {"name": name, "arguments": input.to_string()},
                })),
                _ => None,
            })
            .collect();
        let mut m = json!({"role": "assistant", "content": text.join("\n")});
        if !calls.is_empty() {
            m["tool_calls"] = Value::Array(calls);
        }
        return vec![m];
    }
    t.blocks
        .iter()
        .map(|b| match b {
            Block::Text(s) => json!({"role": "user", "content": s}),
            Block::Result {
                id,
                content,
                is_error,
            } => {
                let content = if *is_error {
                    format!("Error: {content}")
                } else {
                    content.clone()
                };
                json!({"role": "tool", "tool_call_id": id, "content": content})
            }
            Block::Image { media_type, data } => json!({"role": "user", "content": [{
                "type": "image_url",
                "image_url": {"url": format!("data:{media_type};base64,{data}")},
            }]}),
            Block::Call { .. } => json!({"role": "user", "content": ""}),
        })
        .collect()
}

fn reply(v: &Value) -> Result<Reply, String> {
    let choice = &v["choices"][0];
    let m = &choice["message"];
    if m.is_null() {
        return Err("the local model sent no message".into());
    }
    let mut blocks = Vec::new();
    if let Some(t) = m["content"]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        blocks.push(Block::Text(strip_thinking(t)));
    }
    for (i, c) in m["tool_calls"].as_array().into_iter().flatten().enumerate() {
        let f = &c["function"];
        // Arguments come as a JSON string; some servers send the object itself.
        let input = match &f["arguments"] {
            Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
            Value::Null => json!({}),
            other => other.clone(),
        };
        let id = c["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("call_{i}"), str::to_string);
        blocks.push(Block::Call {
            id,
            name: f["name"].as_str().unwrap_or_default().to_string(),
            input,
        });
    }
    let calls = blocks.iter().any(|b| matches!(b, Block::Call { .. }));
    let stop = match choice["finish_reason"].as_str() {
        _ if calls => Stop::Tools,
        Some("length") => Stop::Cut,
        _ => Stop::Done,
    };
    Ok(Reply {
        turn: Turn {
            role: Role::Assistant,
            blocks,
            raw: None,
        },
        stop,
        notes: Vec::new(),
    })
}

/// A model that writes its reasoning into the answer between think tags: only what follows is said.
fn strip_thinking(t: &str) -> String {
    match t.rfind("</think>") {
        Some(i) => t[i + "</think>".len()..].trim().to_string(),
        None => t.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_calls_and_results_round_trip_through_the_chat_shape() {
        let v = json!({"choices": [{"finish_reason": "tool_calls", "message": {
            "role": "assistant", "content": "",
            "tool_calls": [{"id": "call_a", "type": "function", "function": {"name": "briefing", "arguments": "{}"}}]
        }}]});
        let r = reply(&v).unwrap();
        assert_eq!(r.stop, Stop::Tools);
        let out = wire(&r.turn);
        assert_eq!(out[0]["tool_calls"][0]["function"]["name"], "briefing");
        let results = Turn::user(vec![Block::Result {
            id: "call_a".into(),
            content: "7 assets".into(),
            is_error: false,
        }]);
        assert_eq!(
            wire(&results),
            [json!({"role": "tool", "tool_call_id": "call_a", "content": "7 assets"})]
        );
    }

    #[test]
    fn an_answer_drops_reasoning_left_in_its_text() {
        let v = json!({"choices": [{"finish_reason": "stop", "message": {"content": "<think>hmm</think>\nAll quiet."}}]});
        let r = reply(&v).unwrap();
        assert_eq!(r.stop, Stop::Done);
        assert!(matches!(&r.turn.blocks[..], [Block::Text(t)] if t == "All quiet."));
    }
}
