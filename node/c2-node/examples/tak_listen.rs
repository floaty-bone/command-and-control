//! Prints what a TAK client would receive from a gateway's Cursor-on-Target port, one line per
//! event: `cargo run --example tak_listen -- 127.0.0.1:8087`.

use std::io::{BufRead, BufReader};
use std::net::TcpStream;

fn attr<'a>(event: &'a str, name: &str) -> &'a str {
    let key = format!(" {name}=\"");
    event
        .find(&key)
        .map(|at| &event[at + key.len()..])
        .and_then(|rest| rest.split('"').next())
        .unwrap_or("")
}

fn main() -> std::io::Result<()> {
    let addr = std::env::args().nth(1).unwrap_or("127.0.0.1:8087".into());
    let socket = TcpStream::connect(&addr)?;
    eprintln!("listening to {addr}");
    let mut reader = BufReader::new(socket);
    let mut event = Vec::new();
    loop {
        event.clear();
        // Every event ends with its closing tag, so read up to its last byte.
        loop {
            if reader.read_until(b'>', &mut event)? == 0 {
                return Ok(());
            }
            if event.ends_with(b"</event>") {
                break;
            }
        }
        let e = String::from_utf8_lossy(&event);
        println!(
            "{:<14} {:<12} {:<12} {:>11} {:>12} {:>7}  stale {}",
            attr(&e, "uid"),
            attr(&e, "callsign"),
            attr(&e, "type"),
            attr(&e, "lat"),
            attr(&e, "lon"),
            attr(&e, "hae"),
            attr(&e, "stale"),
        );
    }
}
