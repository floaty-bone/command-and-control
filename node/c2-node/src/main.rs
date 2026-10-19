use c2_node::mesh::{Mesh, MeshConfig};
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

    /// The mesh group this node belongs to. Nodes only hear their own group.
    #[arg(long, default_value = "demo")]
    group: String,

    /// "asset" or "operator".
    #[arg(long, default_value = "operator")]
    role: String,

    /// Zenoh endpoint to listen on for peers, such as tcp/127.0.0.1:7447. Repeatable.
    #[arg(long)]
    listen: Vec<String>,

    /// A peer's Zenoh endpoint to connect to. Repeatable.
    #[arg(long)]
    connect: Vec<String>,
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
    let mesh = MeshConfig {
        group: args.group,
        role: args.role,
        listen: args.listen,
        connect: args.connect,
    };
    Mesh::start(node.clone(), mesh)
        .await
        .map_err(std::io::Error::other)?;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", args.port)).await?;
    tracing::info!("serving ws://0.0.0.0:{}/api", args.port);
    server::serve_until(listener, node, async {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("shutting down");
    })
    .await
}
