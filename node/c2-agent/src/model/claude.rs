//! A Claude model in the slot, over the Messages API. Rust has no official Anthropic SDK, so this
//! speaks the documented HTTP shape directly (`POST /v1/messages`).
//!
//! - Adaptive thinking, with effort set explicitly (Claude Opus 5.5 defaults to medium), and the
//!   notes it writes between tool calls returned as readable progress (`display: "updates"`).
//! - `fallbacks: "default"`: a request a safety classifier declines by mistake is re-run on the model
//!   Anthropic recommends for it, rather than failing the operator's ask.
//! - The conversation is append-only and every assistant turn goes back exactly as it came, so its
//!   thinking blocks stay valid and the prompt cache keeps hitting.
//! - The model chooses its tools (`tool_choice` auto); forcing one is refused on this model.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1::{self, SendRequest};
use hyper::header::{CONTENT_TYPE, HOST};
use hyper::{Method, Uri};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;

use super::{Block, Reply, Role, Stop, ToolSpec, Turn};

const VERSION: &str = "2026-10-21";
const BETAS: &str = "server-side-fallback-2026-07-01,thinking-display-updates-2026-08-18";
/// Room for the thinking as well as the reply; a turn here is short.
const MAX_TOKENS: u32 = 16_000;
/// A long turn can take minutes; past this something is wrong.
const TIMEOUT: Duration = Duration::from_secs(600);
/// Overloaded or rate-limited: tried again after these waits, then given up.
const BACKOFF_S: [u64; 3] = [2, 5, 15];

pub struct Claude {
    pub model: String,
    effort: String,
    key: String,
    host: String,
    port: u16,
    tls: tokio_rustls::TlsConnector,
}

impl Claude {
    pub fn new(model: &str) -> Result<Claude, String> {
        let key = std::env::var("ANTHROPIC_API_KEY")
            .ok()
            .filter(|k| !k.is_empty())
            .ok_or("ANTHROPIC_API_KEY isn't set")?;
        let base: Uri = std::env::var("ANTHROPIC_BASE_URL")
            .unwrap_or_else(|_| "https://api.anthropic.com".into())
            .parse()
            .map_err(|e| format!("ANTHROPIC_BASE_URL: {e}"))?;
        let host = base
            .host()
            .ok_or("ANTHROPIC_BASE_URL has no host")?
            .to_string();
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.into(),
        };
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring supports the default versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Claude {
            model: model.to_string(),
            effort: std::env::var("C2_AGENT_EFFORT").unwrap_or_else(|_| "medium".into()),
            key,
            port: base.port_u16().unwrap_or(443),
            host,
            tls: tokio_rustls::TlsConnector::from(Arc::new(config)),
        })
    }

    pub async fn turn(
        &self,
        system: &str,
        tools: &[ToolSpec],
        turns: &[Turn],
    ) -> Result<Reply, String> {
        let body = json!({
            "model": self.model,
            "max_tokens": MAX_TOKENS,
            // The system prompt and tools never change within a run: the cached prefix.
            "system": [{"type": "text", "text": system}],
            "tools": tools.iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "input_schema": t.schema,
            })).collect::<Vec<_>>(),
            "messages": turns.iter().map(wire).collect::<Vec<_>>(),
            "thinking": {"type": "adaptive", "display": "updates"},
            "output_config": {"effort": self.effort},
            "fallbacks": "default",
            "cache_control": {"type": "ephemeral"},
        });
        let mut waits = BACKOFF_S.iter();
        loop {
            match self.post(&body).await {
                Ok(v) => return Ok(reply(v)),
                Err(Failure::Retry(why)) => match waits.next() {
                    Some(s) => {
                        tracing::warn!(%why, wait_s = s, "the model is busy; trying again");
                        tokio::time::sleep(Duration::from_secs(*s)).await;
                    }
                    None => return Err(why),
                },
                Err(Failure::Fatal(why)) => return Err(why),
            }
        }
    }

    async fn post(&self, body: &Value) -> Result<Value, Failure> {
        let mut sender = self.connect().await.map_err(Failure::Retry)?;
        let request = hyper::Request::builder()
            .method(Method::POST)
            .uri("/v1/messages")
            .header(HOST, &self.host)
            .header(CONTENT_TYPE, "application/json")
            .header("x-api-key", &self.key)
            .header("anthropic-version", VERSION)
            .header("anthropic-beta", BETAS)
            .body(Full::new(Bytes::from(body.to_string())))
            .map_err(|e| Failure::Fatal(e.to_string()))?;
        let response = tokio::time::timeout(TIMEOUT, sender.send_request(request))
            .await
            .map_err(|_| Failure::Retry("the model took too long".into()))?
            .map_err(|e| Failure::Retry(e.to_string()))?;
        let status = response.status().as_u16();
        let bytes = tokio::time::timeout(TIMEOUT, response.into_body().collect())
            .await
            .map_err(|_| Failure::Retry("the answer was cut off".into()))?
            .map_err(|e| Failure::Retry(e.to_string()))?
            .to_bytes();
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok(v);
        }
        let why = v["error"]["message"].as_str().unwrap_or("no reason given");
        let why = format!("the model's API answered {status}: {why}");
        match status {
            429 | 500 | 502 | 503 | 504 | 529 => Err(Failure::Retry(why)),
            _ => Err(Failure::Fatal(why)),
        }
    }

    async fn connect(&self) -> Result<SendRequest<Full<Bytes>>, String> {
        let tcp = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|e| format!("can't reach the model's API: {e}"))?;
        let _ = tcp.set_nodelay(true);
        let name = rustls::pki_types::ServerName::try_from(self.host.clone())
            .map_err(|e| e.to_string())?;
        let tls = self
            .tls
            .connect(name, tcp)
            .await
            .map_err(|e| e.to_string())?;
        let (sender, conn) = http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|e| e.to_string())?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        Ok(sender)
    }
}

enum Failure {
    Retry(String),
    Fatal(String),
}

/// A turn as the API takes it: an assistant turn exactly as it came back.
fn wire(t: &Turn) -> Value {
    if let Some(raw) = &t.raw {
        return raw.clone();
    }
    let content: Vec<Value> = t
        .blocks
        .iter()
        .map(|b| match b {
            Block::Text(text) => json!({"type": "text", "text": text}),
            Block::Call { id, name, input } => json!({"type": "tool_use", "id": id, "name": name, "input": input}),
            Block::Result { id, content, is_error } => {
                json!({"type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error})
            }
            Block::Image { media_type, data } => json!({
                "type": "image",
                "source": {"type": "base64", "media_type": media_type, "data": data},
            }),
        })
        .collect();
    let role = if t.role == Role::User {
        "user"
    } else {
        "assistant"
    };
    json!({"role": role, "content": content})
}

fn reply(v: Value) -> Reply {
    let content = v["content"].as_array().cloned().unwrap_or_default();
    let mut blocks = Vec::new();
    let mut notes = Vec::new();
    for b in &content {
        match b["type"].as_str() {
            Some("text") => blocks.push(Block::Text(
                b["text"].as_str().unwrap_or_default().to_string(),
            )),
            Some("tool_use") => blocks.push(Block::Call {
                id: b["id"].as_str().unwrap_or_default().to_string(),
                name: b["name"].as_str().unwrap_or_default().to_string(),
                input: b["input"].clone(),
            }),
            // Its progress notes between tool calls, as `display: "updates"` returns them.
            Some("thinking") => {
                if let Some(t) = b["thinking"]
                    .as_str()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                {
                    notes.push(t.to_string());
                }
            }
            _ => {}
        }
    }
    let stop = match v["stop_reason"].as_str() {
        Some("tool_use") => Stop::Tools,
        Some("max_tokens") => Stop::Cut,
        Some("refusal") => {
            let d = &v["stop_details"];
            let why = d["explanation"]
                .as_str()
                .or(d["category"].as_str())
                .unwrap_or("declined");
            Stop::Refused(why.to_string())
        }
        _ => Stop::Done,
    };
    Reply {
        turn: Turn {
            role: Role::Assistant,
            blocks,
            raw: Some(json!({"role": "assistant", "content": content})),
        },
        stop,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_keeps_its_turn_exactly_and_reads_notes_calls_and_stops() {
        let v = json!({
            "stop_reason": "tool_use",
            "content": [
                {"type": "thinking", "thinking": "", "signature": "sig-1"},
                {"type": "thinking", "thinking": "Checking who can reach it.", "signature": "sig-2"},
                {"type": "tool_use", "id": "toolu_1", "name": "who_can", "input": {"order": "investigate", "target": "TRK-003"}}
            ]
        });
        let r = reply(v.clone());
        assert_eq!(r.stop, Stop::Tools);
        assert_eq!(r.notes, ["Checking who can reach it."]);
        assert!(matches!(&r.turn.blocks[..], [Block::Call { name, .. }] if name == "who_can"));
        // Back to the API exactly as it came, thinking blocks and their signatures included.
        assert_eq!(
            wire(&r.turn),
            json!({"role": "assistant", "content": v["content"]})
        );

        let refused = reply(
            json!({"stop_reason": "refusal", "stop_details": {"category": "cyber"}, "content": []}),
        );
        assert_eq!(refused.stop, Stop::Refused("cyber".into()));
    }

    #[test]
    fn our_turns_go_out_as_text_and_tool_results() {
        let t = Turn::user(vec![
            Block::Text("hi".into()),
            Block::Result {
                id: "toolu_1".into(),
                content: "3 assets".into(),
                is_error: false,
            },
        ]);
        assert_eq!(
            wire(&t),
            json!({"role": "user", "content": [
                {"type": "text", "text": "hi"},
                {"type": "tool_result", "tool_use_id": "toolu_1", "content": "3 assets", "is_error": false}
            ]})
        );
    }
}
