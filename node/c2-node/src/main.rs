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
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_target(false).init();
    let args = Args::parse();
    tracing::info!(node_id = %args.node_id, port = args.port, "c2-node starting");
}
