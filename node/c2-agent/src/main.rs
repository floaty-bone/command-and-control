//! `c2-agent`: the node's agent (AGENT_PLAN.md, ARCHITECTURE.md §17). A workload beside its node,
//! never inside it: it connects to the node's client API as the node's one agent, keeps the picture,
//! and carries out what operators ask for in plain words, with the model in its slot.

mod actions;
mod authority;
mod compact;
mod conversation;
mod jobs;
mod limits;
mod link;
mod model;
mod picture;
mod prompt;
mod route;
mod still;
mod tools;
mod wait;
mod weather;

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
    /// Where the qualification cards are: the card for this model says what it may do. No card, and
    /// it only looks.
    #[arg(long)]
    cards: Option<std::path::PathBuf>,
    /// Serve with full authority, to be qualified: for `npm run sim:qualify` on a test mesh, never
    /// for operators. Operators see "qualifying" after the model's name.
    #[arg(long)]
    qualify: bool,
    /// Print the fingerprint of the prompt and tools a card is made for, and exit.
    #[arg(long)]
    fingerprint: bool,
    /// Run as its node's child (`c2-node --agent`): exit when stdin closes, which it does however the
    /// node ends, and log plain lines for the node to pass on under its own time.
    #[arg(long, hide = true)]
    supervised: bool,
    /// Its node's role, which sets its tools and prompt: `operator` (also a gateway's) or `asset`, whose agent
    /// serves its own vehicle only. Its node passes it; a card is for one role.
    #[arg(long, default_value = "operator")]
    role: String,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    if args.supervised {
        tracing_subscriber::fmt()
            .with_target(false)
            .without_time()
            .with_ansi(false)
            .init();
        tokio::spawn(exit_with_node());
    } else {
        tracing_subscriber::fmt().with_target(false).init();
    }
    let fingerprint = authority::fingerprint(
        prompt::system(&args.role),
        &conversation::tools_for(&args.role),
    );
    if args.fingerprint {
        println!("{fingerprint}");
        return;
    }
    let model = match model::Model::from_spec(&args.model) {
        Ok(m) => m,
        Err(why) => {
            eprintln!("c2-agent: {why}");
            std::process::exit(2);
        }
    };
    let (authority, qualification) = if args.qualify {
        (
            c2_node::pb::AgentAuthority::Act,
            "Being qualified: full authority".to_string(),
        )
    } else {
        authority::from_cards(args.cards.as_deref(), &args.model, &args.role, &fingerprint)
    };
    let score = match args.qualify {
        true => (0, 0),
        false => authority::score(args.cards.as_deref(), &args.model, &args.role, &fingerprint),
    };
    let label = match args.qualify {
        true => format!("{} · qualifying", model.label()),
        false => model.label(),
    };
    let (link, mut asks) =
        match link::Link::connect(&args.node, &label, authority, &qualification, score).await {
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
    let sees = model.sees().await;
    tracing::info!(node = %args.node, model = %label, ?authority, %qualification, sees, "agent serving");
    let store = jobs::Store::new(args.jobs);
    if !link.role.is_empty() && (link.role == "asset") != (args.role == "asset") {
        tracing::warn!(node = %link.role, agent = %args.role, "the agent's role isn't its node's");
    }
    let agent = Arc::new(conversation::Agent::new(
        link, model, store, transcript, authority, sees, &args.role,
    ));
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

/// Reads stdin until the node closes it, then exits: the node has stopped, so its agent does too.
async fn exit_with_node() {
    use tokio::io::AsyncReadExt as _;
    let mut stdin = tokio::io::stdin();
    let mut buf = [0u8; 64];
    while matches!(stdin.read(&mut buf).await, Ok(n) if n > 0) {}
    tracing::info!("the node stopped");
    std::process::exit(0);
}
