use c2_node::mesh::{Mesh, MeshConfig};
use c2_node::node::{self, Node};
use c2_node::pb::SignedRevocations;
use c2_node::pki::{self, Identity};
use c2_node::server;
use clap::Parser;
use prost::Message as _;

/// The C2 node core.
/// The version and which role's build it is (MESH_DATA_PLAN.md step 7): `0.1.0 (edge)`, `0.1.0 (gateway)`.
fn build() -> &'static str {
    let role = if cfg!(feature = "gateway") {
        "gateway"
    } else if cfg!(feature = "store") {
        "store"
    } else if cfg!(feature = "operator") {
        "operator"
    } else {
        "edge"
    };
    Box::leak(format!("{} ({role})", env!("CARGO_PKG_VERSION")).into_boxed_str())
}

#[derive(Parser)]
#[command(version = build(), about, args_conflicts_with_subcommands = true)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,

    /// The directory holding this node's key and certificate and the CA's public key.
    #[arg(long, default_value = "pki")]
    pki: std::path::PathBuf,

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

    /// Zenoh endpoint to listen on for peers, such as tcp/127.0.0.1:7447. Repeatable.
    #[arg(long)]
    listen: Vec<String>,

    /// A peer's Zenoh endpoint to connect to. Repeatable.
    #[arg(long)]
    connect: Vec<String>,

    /// Keep positions from other nodes only within this many km of this node's own assets (or of
    /// --scope-center). Unset: keep everything.
    #[arg(long)]
    scope_km: Option<f64>,

    /// The centre of this node's area of interest, as "lat,lon". Needs --scope-km.
    #[arg(long, value_parser = parse_lat_lon)]
    scope_center: Option<(f64, f64)>,

    /// Where a gateway keeps its history, as Parquet files in <dir>/<node-id>. Ignored on other
    /// roles.
    #[arg(long)]
    history: Option<std::path::PathBuf>,

    /// Port to serve the picture to TAK clients as Cursor-on-Target over TCP (TAK's is 8087).
    /// Gateways only.
    #[arg(long)]
    cot_tcp: Option<u16>,

    /// Also send the picture to TAK's multicast group, 239.2.3.1:6969, every 5 s. Gateways only.
    #[arg(long)]
    cot_multicast: bool,

    /// A Lattice environment to mirror the picture to and from, such as
    /// https://<env>.developer.anduril.com, with its bearer token in LATTICE_TOKEN. Gateways only.
    #[arg(long)]
    lattice_url: Option<String>,

    /// A folder of data source files (*.toml, DATA_SOURCES_PLAN.md) to fetch and publish: any node with internet.
    /// Each source is fetched by one node at a time; another with the same file stands by (WEATHER_PLAN.md step 3).
    #[arg(long)]
    sources: Option<std::path::PathBuf>,
    /// Refuse every outside fetch (CRITICAL_DATA_PLAN.md step 5): the internet cut, at will. The node runs on what it
    /// holds, what its peers hold, and what a data file brought.
    #[arg(long)]
    no_internet: bool,
    /// An order whose asset doesn't hold its critical data along the route (MESH_DATA_PLAN.md step 1): `warn`, the
    /// operator may give it anyway; or `refuse`, it is never given.
    #[arg(long, default_value = "warn", value_parser = ["warn", "refuse"])]
    order_gate: String,
    /// One piece of a large object sent between nodes, KiB (MESH_DATA_PLAN.md step 2).
    #[arg(long, default_value_t = 64)]
    piece_kb: usize,
    /// Objects larger than this, KiB, travel in pieces; smaller ones whole.
    #[arg(long, default_value_t = 256)]
    piece_over_kb: usize,
    /// Hold every square of each critical edition in force, not only the reach (MESH_DATA_PLAN.md step 5): a copy for
    /// the mesh, on a store machine or a laptop carried to a site with none.
    #[arg(long)]
    store: bool,
    /// Whole copies of critical data the mesh should hold; fewer raises a Caution alert on the source (step 5).
    #[arg(long, default_value_t = 2)]
    copies: u32,
    /// Where route searches run (PLANNER_PROCESS_PLAN.md): `process`, a planner process the node starts and
    /// supervises, so a search that runs out of memory or crashes never takes the node down; `inline`, in the node's own.
    #[arg(long, default_value = "process", value_parser = ["process", "inline"])]
    planner: String,
    /// The planner process's memory limit, MB; 0 none. By default half the machine's memory.
    #[arg(long)]
    planner_mb: Option<u64>,
    /// An operator node given `--sources` stands by for the perishable sources and fetches them while no store is
    /// heard (MESH_DATA_PLAN.md step 6); this takes it out.
    #[arg(long)]
    no_standby: bool,

    /// Keep a terrain store here (TERRAIN_PLAN.md): Copernicus GLO-30's tiles as published, held regions in full and
    /// the rest as needed. Only a node with one makes terrain from GLO-30; others take it from the mesh.
    #[arg(long, requires = "egm2008")]
    terrain_store: Option<std::path::PathBuf>,

    /// GeographicLib's EGM2008 1′ grid (`egm2008-1.pgm`, fetched as geodesy/README.md says), which GLO-30's heights
    /// are measured from. Needed with --terrain-store.
    #[arg(long)]
    egm2008: Option<std::path::PathBuf>,

    /// A folder of vehicle performance models (`<vehicle>.toml`, ROUTE_PLANNING_PLAN step 2.1), each over its
    /// built-in placeholder; a figure a file leaves out stays the placeholder. Without it, the placeholders.
    #[arg(long)]
    vehicles: Option<std::path::PathBuf>,

    /// The flight controller under this node, as tcp:<host>:<port> (mcu-sitl serves 127.0.0.1:5760) or
    /// serial:<port>:<baud>. Needs --mcu-asset and --mcu-home.
    #[arg(long, requires_all = ["mcu_asset", "mcu_home"])]
    mcu: Option<c2_node::mcu::link::Endpoint>,

    /// The asset the flight controller flies. Its publisher still owns it; the node lays the flight
    /// controller's position, battery and autopilot state over it.
    #[arg(long)]
    mcu_asset: Option<String>,

    /// The flight controller's home, the origin of its frame, as "lat,lon,alt", alt above the WGS-84 ellipsoid (HAE),
    /// as a position's is: its setpoints and reports are measured from it.
    #[arg(long, value_parser = parse_home)]
    mcu_home: Option<c2_node::mcu::Home>,

    /// The vehicle the flight controller's firmware must be built for, its folder in firmware/vehicles
    /// (BRAVO-2 is quadcopter). Other firmware is sent nothing but the heartbeat.
    #[arg(long, requires = "mcu")]
    mcu_vehicle: Option<String>,

    /// A CSV file to append the controller's reports to, ten rows a second (firmware/tools/plot.py draws it).
    #[arg(long, requires = "mcu")]
    mcu_log: Option<std::path::PathBuf>,

    /// Run an agent beside this node, with this model in its slot (`claude:<model>`, `local:<model>`,
    /// `script:<file>`): the node starts `c2-agent` from beside its own executable, starts it again if
    /// it stops, and stops it with the node. Without it, no agent.
    #[arg(long)]
    agent: Option<String>,

    /// Where the agent's qualification cards are. Default: `cards` beside the binary, or the checkout's.
    #[arg(long, requires = "agent")]
    agent_cards: Option<std::path::PathBuf>,

    /// Where the agent keeps its jobs and transcript. Default: `agent/<db name>` beside the database.
    #[arg(long, requires = "agent")]
    agent_dir: Option<std::path::PathBuf>,
}

#[derive(clap::Subcommand)]
enum Command {
    /// The route planner, as a node starts it in its own process (PLANNER_PROCESS_PLAN.md): jobs on stdin, answers
    /// on stdout, its log on stderr. Not for running by hand.
    #[command(hide = true)]
    Planner {
        /// The node's database, read only.
        #[arg(long)]
        db: std::path::PathBuf,
        #[arg(long)]
        vehicles: Option<std::path::PathBuf>,
        #[arg(long)]
        node_id: String,
    },
    /// Lists what a gateway's history folder holds: rows and time span per table.
    History {
        #[arg(long)]
        dir: std::path::PathBuf,
    },
    /// Data carried on a file (CRITICAL_DATA_PLAN.md step 5): a node's versioned sources over an area, written out,
    /// or read in with every signature and hash checked.
    Data {
        #[command(subcommand)]
        action: DataAction,
    },
    /// Makes what is missing in a key directory: the group's CA, then a key and certificate for
    /// each node. Keeps existing keys, and renews certificates close to expiry.
    Pki {
        #[arg(long, default_value = "pki")]
        dir: std::path::PathBuf,
        #[arg(long, default_value = "demo")]
        group: String,
        /// A node to issue for, as "<node-id>:<role>" (role "asset", "operator" or "gateway"), with any rights after
        /// it: "gw-1:gateway:data" may sign data editions (CRITICAL_DATA_PLAN.md step 2). Repeatable.
        #[arg(long = "node", value_parser = parse_node)]
        nodes: Vec<(String, String)>,
        /// A node to add to the CA's revocation list, `revoked.bin`. Repeatable.
        #[arg(long)]
        revoke: Vec<String>,
        /// A folder of source files: every operator issued without rights gets the right to publish each perishable
        /// and event source in it, source by source, to stand by for them (MESH_DATA_PLAN.md step 6).
        #[arg(long)]
        standby: Option<std::path::PathBuf>,
    },
}

/// "<node-id>:<role>", or "<node-id>:<role>:<right>,..." with rights beyond the role ("gw-1:gateway:data").
#[derive(clap::Subcommand)]
enum DataAction {
    /// Writes the versioned sources a node holds, their signed editions, sheets and the parts over an area.
    Export {
        /// The node's database (it may be running).
        #[arg(long)]
        db: std::path::PathBuf,
        /// South, west, north, east, degrees: "30.5,-8.5,31.5,-7.0".
        #[arg(long)]
        area: String,
        #[arg(long)]
        out: std::path::PathBuf,
    },
    /// Checks a file as if it came over the network and, only if all of it checks out, keeps and pins it. The node
    /// must not be running.
    Import {
        file: std::path::PathBuf,
        #[arg(long)]
        db: std::path::PathBuf,
        /// The key directory holding the group's `ca.pub`.
        #[arg(long, default_value = "pki")]
        pki: std::path::PathBuf,
        #[arg(long, default_value = "demo")]
        group: String,
    },
}

fn parse_node(s: &str) -> Result<(String, String), String> {
    let (id, role) = s.split_once(':').ok_or("expected <node-id>:<role>")?;
    let (bare, rights) = pki::split_rights(role);
    if !matches!(bare.as_str(), "asset" | "operator" | "gateway") {
        return Err(format!("unknown role {bare}"));
    }
    if let Some(r) = rights.iter().find(|r| !pki::known_right(r)) {
        return Err(format!("unknown right {r} (known: {}, or data/<source id>)", pki::RIGHTS.join(", ")));
    }
    Ok((id.to_string(), role.to_string()))
}

/// `2026-10-28 14:05:10` for ms since the epoch, in UTC.
fn utc(ms: i64) -> String {
    let t = time::OffsetDateTime::from_unix_timestamp(ms / 1000)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year(),
        t.month() as u8,
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

fn parse_home(s: &str) -> Result<c2_node::mcu::Home, String> {
    let parts: Vec<&str> = s.split(',').collect();
    let [lat, lon, alt] = parts[..] else {
        return Err("expected lat,lon,alt".into());
    };
    let num = |v: &str| v.trim().parse::<f64>().map_err(|e| e.to_string());
    Ok(c2_node::mcu::Home {
        lat: num(lat)?,
        lon: num(lon)?,
        alt: num(alt)?,
    })
}

fn parse_lat_lon(s: &str) -> Result<(f64, f64), String> {
    let (lat, lon) = s.split_once(',').ok_or("expected lat,lon")?;
    let num = |v: &str| v.trim().parse::<f64>().map_err(|e| e.to_string());
    Ok((num(lat)?, num(lon)?))
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    c2_node::crash::install();
    let args = Args::parse();
    // The planner process: its stdout is the node's pipe, so its log goes to stderr, the node's (PLANNER_PROCESS_PLAN.md).
    if let Some(Command::Planner { db, vehicles, node_id }) = &args.command {
        tracing_subscriber::fmt().with_target(false).with_writer(std::io::stderr).init();
        let _span = tracing::info_span!("planner").entered();
        return c2_node::planner::serve(db.clone(), vehicles.clone(), node_id.clone()).await;
    }
    tracing_subscriber::fmt().with_target(false).init();
    if let Some(Command::History { dir }) = &args.command {
        for s in c2_node::history::summarize(dir).map_err(std::io::Error::other)? {
            let span = s.span.map_or(String::new(), |(a, b)| {
                format!("  {} to {}", utc(a), utc(b))
            });
            println!(
                "{:<10}{:>10} rows in {:>4} files{span}",
                s.table, s.rows, s.files
            );
        }
        return Ok(());
    }
    if let Some(Command::Data { action }) = args.command {
        fn fail(e: impl std::fmt::Display) -> std::io::Error {
            std::io::Error::other(e.to_string())
        }
        match action {
            DataAction::Export { db, area, out } => {
                let area = c2_node::data::Area::parse(&area).map_err(fail)?;
                let db = c2_node::db::Db::open(&db).map_err(fail)?;
                let w = c2_node::data::export(&db, area, &out).map_err(fail)?;
                println!("{}: {} sources, {} objects, {:.1} MB", out.display(), w.sources, w.objects, w.bytes as f64 / 1e6);
            }
            DataAction::Import { file, db, pki, group } => {
                let ca = std::fs::read(pki.join("ca.pub")).map_err(fail)?;
                let ca: [u8; 32] = ca[..].try_into().map_err(|_| fail("ca.pub is malformed"))?;
                let ca = ed25519_dalek::VerifyingKey::from_bytes(&ca).map_err(|_| fail("ca.pub is malformed"))?;
                let mut db = c2_node::db::Db::open(&db).map_err(fail)?;
                match c2_node::data::import(&file, &mut db, &ca, &group) {
                    Ok(t) => println!("{}: {} sources, {} objects taken", file.display(), t.sources, t.objects),
                    Err(why) => {
                        eprintln!("{}: refused, nothing kept: {why}", file.display());
                        std::process::exit(1);
                    }
                }
            }
        }
        return Ok(());
    }
    if let Some(Command::Pki {
        dir,
        group,
        nodes,
        revoke,
        standby,
    }) = args.command
    {
        let rights = standby.map(|d| c2_node::sources::standby_rights(&d)).unwrap_or_default();
        let nodes: Vec<(String, String)> = nodes
            .into_iter()
            .map(|(n, role)| match role.as_str() {
                "operator" if !rights.is_empty() => (n, format!("operator:{}", rights.join(","))),
                _ => (n, role),
            })
            .collect();
        for file in pki::ensure(&dir, &group, &nodes).map_err(std::io::Error::other)? {
            tracing::info!(file, "wrote");
        }
        if !revoke.is_empty() {
            let signed = pki::revoke(&dir, &group, &revoke).map_err(std::io::Error::other)?;
            tracing::info!(serial = pki::serial(&signed), ?revoke, "wrote revoked.bin");
        }
        return Ok(());
    }
    c2_node::readiness::set_refuse(args.order_gate == "refuse");
    c2_node::pieces::set_sizes(args.piece_kb, args.piece_over_kb);
    c2_node::copies::set_store(args.store);
    c2_node::copies::set_wanted(args.copies);
    if args.no_internet {
        c2_node::sources::http::set_no_internet(true);
        tracing::info!("no internet: every outside fetch is refused");
    }
    let identity =
        Identity::load(&args.pki, &args.node_id, &args.group).map_err(std::io::Error::other)?;
    tracing::info!(node_id = %args.node_id, port = args.port, "c2-node starting");

    let node = Node::open(args.node_id.clone(), &args.db).map_err(std::io::Error::other)?;
    tracing::info!(db = %args.db.display(), "database open");
    // Every route search in a planner process it supervises (PLANNER_PROCESS_PLAN.md), unless told to plan in place
    // or its database is in memory (the planner reads objects from it).
    if args.planner == "process" && args.db.to_str() != Some(":memory:") {
        match std::env::current_exe() {
            Ok(exe) => c2_node::planner::configure(c2_node::planner::Config {
                exe,
                db: args.db.clone(),
                vehicles: args.vehicles.clone(),
                node_id: args.node_id.clone(),
                memory_mb: args.planner_mb.unwrap_or_else(c2_node::planner::half_the_machine_mb),
            }),
            Err(e) => tracing::error!(error = %e, "no planner process: its own executable can't be found"),
        }
    }
    // Known before the source fetchers start: they fetch only what it may publish (MESH_DATA_PLAN.md step 6).
    let _ = node.identity.set(identity.clone());
    // A store or gateway fetches first; an operator node stands by, fetching only while no store is heard.
    c2_node::sources::lease::set_rank(if args.store || identity.role() == "gateway" { 0 } else { 1 });
    if let Some(km) = args.scope_km {
        node.state.lock().await.scope = Some(node::Scope {
            km,
            center: args.scope_center,
        });
        tracing::info!(km, center = ?args.scope_center, "keeping only what is in scope");
    }
    if let Some(dir) = &args.vehicles {
        let lib = c2_route::perf::Library::load(dir);
        for w in &lib.warnings {
            tracing::warn!(warning = %w, "vehicle model");
        }
        tracing::info!(dir = %dir.display(), vehicles = lib.models.len(), "performance models");
        node.state.lock().await.vehicles = lib;
    }
    {
        // The planner's tables for every vehicle, kept beside the database by each model's hash.
        let lib = node.state.lock().await.vehicles.clone();
        let dir = args.db.parent().map(|p| p.join("tables"));
        let node = node.clone();
        tokio::spawn(async move {
            for (id, m) in lib.models {
                let dir = dir.clone();
                let started = std::time::Instant::now();
                let Ok(t) = tokio::task::spawn_blocking(move || c2_route::perf::tables::Tables::load_or_build(&m, dir.as_deref())).await else {
                    continue;
                };
                tracing::info!(vehicle = %id, ms = started.elapsed().as_millis() as u64, "performance tables");
                node.state.lock().await.tables.insert(id, std::sync::Arc::new(t));
            }
        });
    }
    // Each of its assets' flights, logged beside the database and refitted after each (ROUTE_PLANNING_PLAN step 2.3).
    if args.db.to_str() != Some(":memory:") {
        let dir = args.db.parent().map_or_else(|| "flights".into(), |p| p.join("flights")).join(&node.node_id);
        node.state.lock().await.fits.dir = Some(dir);
    }
    tokio::spawn(c2_node::fits::run(node.clone()));
    // Each of its assets' orders walked ahead in 4D, and what is met published (ROUTE_PLANNING_PLAN step 3.4).
    tokio::spawn(c2_node::checks::run(node.clone()));
    // Each live order looked at again in flight: forced re-plans and proposals (ROUTE_PLANNING_PLAN step 6.1).
    tokio::spawn(c2_node::replan::run(node.clone()));
    if let Some(dir) = &args.history {
        if identity.role() == "gateway" {
            c2_node::history::spawn(node.clone(), dir.join(&node.node_id))
                .map_err(std::io::Error::other)?;
        } else {
            tracing::warn!("only a gateway keeps history; ignoring --history");
        }
    }
    let bridges = args.cot_tcp.is_some() || args.cot_multicast;
    if bridges && identity.role() != "gateway" {
        tracing::warn!("only a gateway bridges to TAK; ignoring --cot-tcp and --cot-multicast");
    } else if bridges {
        // A build without the bridges (MESH_DATA_PLAN.md step 7) says so and goes on.
        #[cfg(not(feature = "bridges"))]
        tracing::warn!("this build has no bridges; ignoring --cot-tcp and --cot-multicast");
        #[cfg(feature = "bridges")]
        if let Some(port) = args.cot_tcp {
            let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
            tracing::info!(port, "serving Cursor-on-Target to TAK clients");
            tokio::spawn(c2_node::cot::serve(listener, node.clone()));
        }
        #[cfg(feature = "bridges")]
        if args.cot_multicast {
            let node = node.clone();
            tokio::spawn(async move {
                if let Err(e) = c2_node::cot::multicast(node).await {
                    tracing::warn!(error = %e, "CoT multicast stopped");
                }
            });
        }
    }
    if let Some(url) = args.lattice_url {
        match std::env::var("LATTICE_TOKEN") {
            _ if identity.role() != "gateway" => {
                tracing::warn!("only a gateway bridges to Lattice; ignoring --lattice-url");
            }
            #[cfg(feature = "bridges")]
            Ok(token) if !token.is_empty() => {
                let cfg = c2_node::lattice::Config { url, token };
                tokio::spawn(c2_node::lattice::run(node.clone(), cfg));
            }
            #[cfg(not(feature = "bridges"))]
            Ok(token) if !token.is_empty() => {
                let _ = (url, token);
                tracing::warn!("this build has no bridges; ignoring --lattice-url");
            }
            _ => tracing::warn!("--lattice-url needs LATTICE_TOKEN; not bridging to Lattice"),
        }
    }
    // A store node keeps GLO-30 itself (TERRAIN_PLAN.md); it needs EGM2008 to turn GLO-30 into our heights.
    #[cfg(not(feature = "fetch"))]
    if args.terrain_store.is_some() {
        tracing::warn!("this build doesn't fetch (MESH_DATA_PLAN.md step 7); ignoring --terrain-store");
    }
    #[cfg(feature = "fetch")]
    if let (Some(dir), Some(grid)) = (&args.terrain_store, &args.egm2008) {
        let grid = grid.clone();
        match tokio::task::spawn_blocking(move || c2_route::geoid2008::load(&grid)).await {
            Ok(Ok(())) => match c2_node::weather::store::Store::open(dir, c2_node::weather::store::AWS) {
                Ok(store) => {
                    tracing::info!(dir = %dir.display(), "terrain store");
                    c2_node::weather::store::set(&node.node_id, std::sync::Arc::new(store));
                }
                Err(why) => tracing::error!(why, "no terrain store"),
            },
            Ok(Err(why)) => tracing::error!(why, "no terrain store: the EGM2008 grid can't be read"),
            Err(e) => tracing::error!(error = %e, "no terrain store"),
        }
    }
    // Any node with internet may fetch (WEATHER_PLAN.md step 3); each source by one node at a time, by lease.
    // An asset's node never fetches; `--no-standby` takes an operator node out (MESH_DATA_PLAN.md step 6).
    let fetches = identity.role() != "asset" && !(args.no_standby && c2_node::sources::lease::rank() > 0);
    #[cfg(feature = "fetch")]
    if let Some(dir) = args.sources.filter(|_| fetches) {
        let node = node.clone();
        tokio::spawn(async move { c2_node::sources::run(node, &dir).await });
    }
    #[cfg(not(feature = "fetch"))]
    if args.sources.is_some() && fetches {
        tracing::warn!("this build doesn't fetch (MESH_DATA_PLAN.md step 7); ignoring --sources");
    }
    // Every node holds on board what its assets decide with, for their whole reach: no cap on what it holds.
    {
        let node = node.clone();
        tokio::spawn(async move { c2_node::onboard::run(node).await });
    }
    // What it holds of versioned sources, checked again now and then (CRITICAL_DATA_PLAN.md step 3).
    tokio::spawn(c2_node::scrub::run(node.clone()));
    // Each terrain square's block maxima, for the planner's coarse looks.
    tokio::spawn(c2_node::maxima::run(node.clone()));
    if let (Some(endpoint), Some(asset), Some(home)) = (args.mcu, args.mcu_asset, args.mcu_home) {
        let (mut mcu, commands) = c2_node::mcu::Mcu::new(asset.clone(), home);
        mcu.expected_vehicle = args.mcu_vehicle;
        if let Some(path) = &args.mcu_log {
            match c2_node::mcu::log::ControllerLog::open(path) {
                Ok(log) => mcu.log = Some(log),
                Err(e) => {
                    tracing::warn!(path = %path.display(), error = %e, "can't open the controller log")
                }
            }
        }
        node.state.lock().await.mcu = Some(mcu);
        tracing::info!(%endpoint, asset, "flying through a flight controller");
        c2_node::mcu::link::spawn(node.clone(), endpoint, commands);
        c2_node::mcu::guard::spawn(node.clone());
    }
    node::spawn_expiry(node.clone());
    node::spawn_delivery(node.clone());
    node::spawn_link_watch(node.clone(), node::LINK_TIMEOUT);
    let mesh = MeshConfig {
        group: args.group,
        identity,
        listen: args.listen,
        connect: args.connect,
    };
    let mesh = Mesh::start(node.clone(), mesh)
        .await
        .map_err(std::io::Error::other)?;
    // A revocation list handed out with the keys is taken up at start, if newer than the one held.
    if let Ok(bytes) = std::fs::read(args.pki.join("revoked.bin")) {
        match SignedRevocations::decode(&bytes[..]).map_err(|e| e.to_string()) {
            Ok(signed) => match mesh.adopt(signed).await {
                Ok(serial) => tracing::info!(serial, "revocation list"),
                Err(why) => tracing::warn!(why, "ignoring revoked.bin"),
            },
            Err(why) => tracing::warn!(why, "ignoring revoked.bin"),
        }
    }
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", args.port)).await?;
    tracing::info!("serving ws://0.0.0.0:{}/api", args.port);
    let agent = args.agent.as_deref().and_then(|model| {
        let Some(bin) = c2_node::agent_proc::agent_bin() else {
            tracing::warn!("no c2-agent beside c2-node, so no agent");
            return None;
        };
        let cards = args
            .agent_cards
            .clone()
            .or_else(|| c2_node::agent_proc::default_cards(&bin));
        let dir = args
            .agent_dir
            .clone()
            .unwrap_or_else(|| c2_node::agent_proc::default_dir(&args.db));
        tracing::info!(model, dir = %dir.display(), "running an agent beside the node");
        let program = c2_node::agent_proc::Program {
            args: c2_node::agent_proc::agent_args(
                args.port,
                node.role.get().map_or("operator", String::as_str),
                model,
                cards.as_deref(),
                &dir,
            ),
            bin,
            first_wait: c2_node::agent_proc::FIRST_WAIT,
            longest_wait: c2_node::agent_proc::LONGEST_WAIT,
        };
        Some(c2_node::agent_proc::Supervisor::spawn(program))
    });
    let served = server::serve_until(listener, node, async {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("shutting down");
    })
    .await;
    if let Some(agent) = agent {
        agent.stop().await;
    }
    served
}
