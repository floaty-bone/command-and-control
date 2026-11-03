//! The node's agent as its child (NODE_AGENT_PLAN step 1): started again when it stops, stopped with
//! the node, and gone when its stdin closes. Stand-ins for `c2-agent`: `rustc --version` exits at once;
//! `sort` (Windows) or `cat` reads stdin until it closes, as `c2-agent --supervised` does.

use std::time::Duration;

use c2_node::agent_proc::{Program, Supervisor};

fn program(bin: &str, args: &[&str]) -> Program {
    Program {
        bin: bin.into(),
        args: args.iter().map(|a| a.to_string()).collect(),
        first_wait: Duration::from_millis(50),
        longest_wait: Duration::from_millis(200),
    }
}

/// Reads stdin until it closes.
const READER: &str = if cfg!(windows) { "sort" } else { "cat" };

#[tokio::test]
async fn an_agent_that_stops_is_started_again() {
    let s = Supervisor::spawn(program("rustc", &["--version"]));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(s.starts() >= 3, "started {} times", s.starts());
    s.stop().await;
}

#[tokio::test]
async fn a_running_agent_is_started_once_and_stopped_with_the_node() {
    let s = Supervisor::spawn(program(READER, &[]));
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(s.starts(), 1);
    tokio::time::timeout(Duration::from_secs(5), s.stop())
        .await
        .expect("stopped");
}

#[tokio::test]
async fn a_missing_agent_doesnt_stop_the_node() {
    let s = Supervisor::spawn(program("no-such-c2-agent", &[]));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(s.starts(), 0);
    s.stop().await;
}

#[test]
fn the_agent_keeps_its_work_beside_the_database() {
    let dir = c2_node::agent_proc::default_dir(std::path::Path::new("../node/ops-1.db"));
    assert_eq!(dir, std::path::Path::new("../node/agent/ops-1"));
}
