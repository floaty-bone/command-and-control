//! The model slot (AGENT_PLAN.md): one interface whatever sits in it. A turn of messages and tools
//! goes in; text, tool calls and progress notes come out. Prompts and tools are neutral here, and
//! what is particular to one provider stays in its adapter: a Claude model over its API now, a local
//! model server later, and a script that replays recorded calls so tests need no model at all.

pub mod claude;
pub mod local;
pub mod script;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Block {
    Text(String),
    /// The model asks for a tool.
    Call {
        id: String,
        name: String,
        input: Value,
    },
    /// A tool's answer to a call.
    Result {
        id: String,
        content: String,
        is_error: bool,
    },
    /// A picture a tool fetched, after its answer, for a model that can see (`look_at_still`).
    Image {
        /// "image/jpeg", "image/png" or "image/webp".
        media_type: String,
        /// The bytes, in base64.
        data: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Turn {
    pub role: Role,
    pub blocks: Vec<Block>,
    /// The turn exactly as the provider sent it, for an adapter that must send it back unchanged
    /// (its reasoning blocks are only valid in the conversation, byte for byte, that produced them).
    pub raw: Option<Value>,
}

impl Turn {
    pub fn user(blocks: Vec<Block>) -> Turn {
        Turn {
            role: Role::User,
            blocks,
            raw: None,
        }
    }
}

/// A tool the model may call: its name, what it is for, and its input as JSON Schema.
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// It has answered.
    Done,
    /// It wants the tools it called.
    Tools,
    /// It declined, and why.
    Refused(String),
    /// It ran out of room before finishing.
    Cut,
}

pub struct Reply {
    pub turn: Turn,
    pub stop: Stop,
    /// What it said along the way, between tool calls, for the operator to follow.
    pub notes: Vec<String>,
}

pub enum Model {
    Claude(claude::Claude),
    Local(local::Local),
    Script(script::Script),
}

impl Model {
    /// From the slot's setting: `claude:<model>`, `local:<model>` (a model server on this machine), or
    /// `script:<file>`.
    pub fn from_spec(spec: &str) -> Result<Model, String> {
        match spec.split_once(':') {
            Some(("claude", model)) => claude::Claude::new(model).map(Model::Claude),
            Some(("local", model)) => local::Local::new(model).map(Model::Local),
            Some(("script", path)) => script::Script::load(path).map(Model::Script),
            _ => Err(format!(
                "unknown model {spec:?}: use claude:<model>, local:<model> or script:<file>"
            )),
        }
    }

    /// What operators are told sits in the slot.
    pub fn label(&self) -> String {
        match self {
            Model::Claude(c) => c.model.clone(),
            Model::Local(l) => format!("{} (local)", l.model),
            Model::Script(_) => "script".into(),
        }
    }

    /// Whether the model can see pictures, so is offered `look_at_still`.
    pub async fn sees(&self) -> bool {
        match self {
            Model::Claude(_) => true,
            Model::Local(l) => l.sees().await,
            Model::Script(_) => false,
        }
    }

    pub async fn turn(
        &self,
        system: &str,
        tools: &[ToolSpec],
        turns: &[Turn],
    ) -> Result<Reply, String> {
        match self {
            Model::Claude(c) => c.turn(system, tools, turns).await,
            Model::Local(l) => l.turn(system, tools, turns).await,
            Model::Script(s) => s.turn(turns),
        }
    }
}
