//! `c2-agent`: the node's agent (AGENT_PLAN.md, ARCHITECTURE.md §17). A workload beside its node,
//! never inside it: it connects to the node's client API as the node's one agent, keeps the picture,
//! and carries out what operators ask for in plain words, with the model in its slot.

mod actions;
mod compact;
mod conversation;
mod jobs;
mod limits;
mod link;
mod model;
mod picture;
mod prompt;
mod tools;
mod wait;

use std::sync::Arc;

use clap::Parser;

#[derive(Parser)]
#[command(about = "The node's agent: carries out what an operator asks for in plain words")]
struct Args {
    /// The node's client API.
    #[arg(long, default_value = "ws://127.0.0.1:7070/api")]
    node: String,
    /// The model in the slot: `claude:<model>`, `local:<model>` for a model server on this machine, or
    /// `script:<file>` to replay recorded replies.
    #[arg(long, env = "C2_AGENT_MODEL", default_value = "claude:claude-opus-5-5")]
    model: String,
    /// Where to keep the transcript, one JSON line per step.
    #[arg(long)]
    transcript: Option<std::path::PathBuf>,
    /// Where to keep its jobs, one file a conversation, so a restart carries them on. Unset, they
    /// last as long as the process.
    #[arg(long)]
    jobs: Option<std::path::PathBuf>,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_target(false).init();
    let args = Args::parse();
    let model = match model::Model::from_spec(&args.model) {
        Ok(m) => m,
        Err(why) => {
            eprintln!("c2-agent: {why}");
            std::process::exit(2);
        }
    };
    let (link, mut asks) = match link::Link::connect(&args.node, &model.label()).await {
        Ok(l) => l,
        Err(why) => {
            eprintln!("c2-agent: {why}");
            std::process::exit(1);
        }
    };
    let transcript = args.transcript.as_ref().and_then(|p| {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .ok()
    });
    tracing::info!(node = %args.node, model = %model.label(), "agent serving");
    let store = jobs::Store::new(args.jobs);
    let agent = Arc::new(conversation::Agent::new(link, model, store, transcript));
    agent.resume();
    while let Some(inbound) = asks.recv().await {
        let agent = agent.clone();
        match inbound {
            link::Inbound::Ask(ask) => tokio::spawn(async move { agent.handle(ask).await }),
            link::Inbound::Steer(s) => tokio::spawn(async move { agent.steer(s).await }),
        };
    }
    // The node went away: the launcher starts the agent again.
    std::process::exit(1);
}
