//! The node's agent as its child process (NODE_AGENT_PLAN step 1): `c2-node --agent <model>` starts
//! `c2-agent` beside it, starts it again when it stops, and stops it with the node. The agent still
//! connects to the client API and is seated like any agent; this only keeps it running.
//!
//! The agent's stdin is a pipe from the node, which it watches (`c2-agent --supervised`): however the
//! node ends, even killed, the pipe closes and the agent exits. An agent never outlives its node.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;

/// The first wait before starting it again, doubling while it keeps failing, up to the longest.
pub const FIRST_WAIT: Duration = Duration::from_secs(2);
pub const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// An agent that ran this long was working: the next wait starts over.
const SETTLED: Duration = Duration::from_secs(60);

/// What to run, and how soon to run it again.
#[derive(Clone, Debug)]
pub struct Program {
    pub bin: PathBuf,
    pub args: Vec<String>,
    pub first_wait: Duration,
    pub longest_wait: Duration,
}

/// The `c2-agent` built with this node: beside its executable.
pub fn agent_bin() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bin = exe
        .parent()?
        .join(format!("c2-agent{}", std::env::consts::EXE_SUFFIX));
    bin.is_file().then_some(bin)
}

/// The qualification cards: `cards` beside the binary when shipped, or the checkout's
/// `node/c2-agent/cards` above a build's target folder.
pub fn default_cards(bin: &Path) -> Option<PathBuf> {
    let beside = bin.parent()?.join("cards");
    if beside.is_dir() {
        return Some(beside);
    }
    bin.ancestors().find_map(|a| {
        [a.join("c2-agent/cards"), a.join("node/c2-agent/cards")]
            .into_iter()
            .find(|p| p.is_dir())
    })
}

/// Where the agent keeps its jobs and transcript, by default: `agent/<db stem>` beside the database.
pub fn default_dir(db: &Path) -> PathBuf {
    let stem = db
        .file_stem()
        .map_or("node".into(), |s| s.to_string_lossy());
    db.parent()
        .unwrap_or(Path::new("."))
        .join("agent")
        .join(stem.as_ref())
}

/// The agent's flags, for a node in `role` serving its client API on `port`.
pub fn agent_args(
    port: u16,
    role: &str,
    model: &str,
    cards: Option<&Path>,
    dir: &Path,
) -> Vec<String> {
    let mut args = vec![
        "--supervised".to_string(),
        "--role".into(),
        role.into(),
        "--node".into(),
        format!("ws://127.0.0.1:{port}/api"),
        "--model".into(),
        model.into(),
        "--jobs".into(),
        dir.join("jobs").display().to_string(),
        "--transcript".into(),
        dir.join("transcript.jsonl").display().to_string(),
    ];
    if let Some(cards) = cards {
        args.extend(["--cards".into(), cards.display().to_string()]);
    }
    args
}

/// The running supervisor: how many times it has started the program, and the way to stop both.
pub struct Supervisor {
    starts: Arc<AtomicU32>,
    stop: watch::Sender<bool>,
    done: tokio::task::JoinHandle<()>,
}

impl Supervisor {
    /// Starts the program now and keeps it running until `stop`.
    pub fn spawn(program: Program) -> Supervisor {
        let starts = Arc::new(AtomicU32::new(0));
        let (stop, stopped) = watch::channel(false);
        let done = tokio::spawn(run(program, starts.clone(), stopped));
        Supervisor { starts, stop, done }
    }

    /// How many times the program has been started.
    pub fn starts(&self) -> u32 {
        self.starts.load(Ordering::SeqCst)
    }

    /// Stops the program and waits for it to be gone.
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.done.await;
    }
}

async fn run(program: Program, starts: Arc<AtomicU32>, mut stopped: watch::Receiver<bool>) {
    let mut wait = program.first_wait;
    loop {
        let started = Instant::now();
        match start(&program) {
            Ok(mut child) => {
                starts.fetch_add(1, Ordering::SeqCst);
                // Held here: `wait` would close it, and a closed stdin tells the agent its node stopped.
                let _stdin = child.stdin.take();
                tokio::select! {
                    status = child.wait() => {
                        let code = status.ok().and_then(|s| s.code());
                        if started.elapsed() >= SETTLED {
                            wait = program.first_wait;
                        }
                        tracing::warn!(?code, wait_s = wait.as_secs_f32(), "the agent stopped; starting it again");
                    }
                    _ = stopped.changed() => {
                        let _ = child.kill().await;
                        return;
                    }
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, bin = %program.bin.display(), "couldn't start the agent")
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = stopped.changed() => return,
        }
        wait = (wait * 2).min(program.longest_wait);
    }
}

/// One run of the program, its output passed on to the node's log a line at a time.
fn start(program: &Program) -> std::io::Result<Child> {
    let mut child = Command::new(&program.bin)
        .args(&program.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("NO_COLOR", "1")
        .kill_on_drop(true)
        .spawn()?;
    for out in [
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
        child
            .stderr
            .take()
            .map(|e| Box::new(e) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
    ]
    .into_iter()
    .flatten()
    {
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::info!("agent: {}", line.trim_start());
            }
        });
    }
    Ok(child)
}
