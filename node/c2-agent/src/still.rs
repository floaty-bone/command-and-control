//! `look_at_still` (AGENT_PLAN step 6): a track's or asset's still from the node's object store, given
//! to a model that can see as a picture after the tool's answer. Offered only to such a model.

use base64::Engine as _;
use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::Uri;
use hyper::header::HOST;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;

use crate::link::Link;
use crate::model::{Block, ToolSpec};
use crate::picture::{Found, name};

/// Largest picture passed to a model.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const KINDS: [&str; 3] = ["image/jpeg", "image/png", "image/webp"];

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "look_at_still",
        description: "See a still a track or asset has: the latest, or an earlier one. The picture comes after this tool's answer. Use it when what something looks like matters.",
        schema: json!({"type": "object", "properties": {
            "name": {"type": "string", "description": "The track or asset."},
            "back": {"type": "integer", "description": "0 for the latest still (the default), 1 for the one before, and so on."}
        }, "required": ["name"]}),
    }
}

pub fn step_text(input: &Value) -> String {
    format!(
        "Looked at {}'s still",
        input["name"].as_str().unwrap_or_default()
    )
}

/// What the model is told, and the picture.
pub async fn run(link: &Link, input: &Value) -> Result<(String, Block), String> {
    let key = input["name"].as_str().unwrap_or_default();
    let back = input["back"].as_u64().unwrap_or(0) as usize;
    let (who, item, count) = {
        let p = link.picture.lock().expect("picture");
        let Some(Found::Entity(e)) = p.find(key) else {
            return Err(format!("No track or asset is called {key:?}"));
        };
        let mut items = e
            .media
            .as_ref()
            .map(|m| m.items.clone())
            .unwrap_or_default();
        items.sort_by_key(|i| i.captured_time.as_ref().map_or(0, |t| t.seconds));
        let count = items.len();
        let Some(item) = items.into_iter().rev().nth(back) else {
            return Err(match count {
                0 => format!("{} has no stills", name(e)),
                n => format!("{} has {n} stills: back may be 0 to {}", name(e), n - 1),
            });
        };
        (name(e).to_string(), item, count)
    };
    if !KINDS.contains(&item.content_type.as_str()) {
        return Err(format!(
            "{who}'s still is {}, which can't be shown",
            item.content_type
        ));
    }
    let bytes = get(&format!("{}/objects/{}", link.http, item.object_id)).await?;
    if bytes.len() > MAX_BYTES {
        return Err(format!("{who}'s still is too large to show"));
    }
    let caption = match item.caption.trim() {
        "" => String::new(),
        c => format!(" ({})", crate::picture::clean(c)),
    };
    let told = format!(
        "{who}'s still, {} of {count}{caption}: the picture follows.",
        count - back
    );
    let image = Block::Image {
        media_type: item.content_type,
        data: base64::engine::general_purpose::STANDARD.encode(&bytes),
    };
    Ok((told, image))
}

/// An object from the node, over plain HTTP: the node beside the agent.
async fn get(url: &str) -> Result<Vec<u8>, String> {
    let uri: Uri = url.parse().map_err(|e| format!("{url}: {e}"))?;
    if uri.scheme_str() != Some("http") {
        return Err("Stills are fetched only from a node over http://".into());
    }
    let host = uri.host().ok_or("no host")?.to_string();
    let port = uri.port_u16().unwrap_or(80);
    let tcp = TcpStream::connect((host.as_str(), port))
        .await
        .map_err(|e| format!("can't reach the node's object store: {e}"))?;
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tcp))
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let request = hyper::Request::builder()
        .uri(uri.path())
        .header(HOST, format!("{host}:{port}"))
        .body(Empty::<Bytes>::new())
        .map_err(|e| e.to_string())?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "The node couldn't give the still: {}",
            response.status()
        ));
    }
    let bytes = response
        .into_body()
        .collect()
        .await
        .map_err(|e| e.to_string())?
        .to_bytes();
    Ok(bytes.to_vec())
}
