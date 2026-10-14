use c2_node::node::{self, Node};
use c2_node::server;
use clap::Parser;

/// The C2 node core.
#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// This node's id, stamped on everything it writes. Unique in the mesh.
    #[arg(long, default_value = "node-1")]
    node_id: String,

    /// Port for the client API (the browser and workloads).
    #[arg(long, default_value_t = 7070)]
    port: u16,

    /// SQLite file holding zones, corrections, tasks and alerts across restarts.
    #[arg(long, default_value = "c2-node.db")]
    db: std::path::PathBuf,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt().with_target(false).init();
    let args = Args::parse();
    tracing::info!(node_id = %args.node_id, port = args.port, "c2-node starting");

    let node = Node::open(args.node_id, &args.db).map_err(std::io::Error::other)?;
    tracing::info!(db = %args.db.display(), "database open");
    node::spawn_expiry(node.clone());
    node::spawn_link_watch(node.clone(), node::LINK_TIMEOUT);
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", args.port)).await?;
    tracing::info!("serving ws://0.0.0.0:{}/api", args.port);
    server::serve_until(listener, node, async {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("shutting down");
    })
    .await
}
