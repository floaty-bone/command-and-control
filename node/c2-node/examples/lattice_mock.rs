//! Runs a stand-in Lattice environment for the gateway's adapter, with three entities of its own
//! going round the demo area, and prints what it holds every 5 s:
//! `cargo run --example lattice_mock -- 127.0.0.1:8100`, token from LATTICE_TOKEN (or "demo").
//! Then start the gateway with `--lattice-url http://127.0.0.1:8100` and the same token.

use std::time::Duration;

use c2_node::lattice::mock::Mock;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let addr = std::env::args().nth(1).unwrap_or("127.0.0.1:8100".into());
    let token = std::env::var("LATTICE_TOKEN").unwrap_or("demo".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    eprintln!("mock Lattice on http://{addr}");
    let mock = Mock::new(&token);
    tokio::spawn(mock.clone().serve(listener, true));
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let all = mock.entities();
        let name = |e: &serde_json::Value| {
            let disposition = e["milView"]["disposition"].as_str().unwrap_or("");
            let d = disposition
                .strip_prefix("DISPOSITION_")
                .unwrap_or(disposition)
                .to_lowercase();
            format!("{} ({d})", e["aliases"]["name"].as_str().unwrap_or("?"))
        };
        let from = |e: &serde_json::Value| {
            e["provenance"]["integrationName"]
                .as_str()
                .unwrap_or("")
                .to_string()
        };
        let ours: Vec<String> = all
            .iter()
            .filter(|e| from(e).starts_with("c2/"))
            .map(name)
            .collect();
        let own: Vec<String> = all
            .iter()
            .filter(|e| !from(e).starts_with("c2/"))
            .map(name)
            .collect();
        println!(
            "from C2: {}",
            if ours.is_empty() {
                "nothing yet".into()
            } else {
                ours.join(", ")
            }
        );
        println!("own:     {}", own.join(", "));
    }
}
