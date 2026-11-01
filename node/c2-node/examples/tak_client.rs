//! Plays a TAK user against a gateway's Cursor-on-Target port: reports a position walking a
//! circle every 2 s as VIPER, and after 6 s marks a track hostile, the one named or else the
//! first one it hears of that is neither friendly nor hostile yet:
//! `cargo run --example tak_client -- 127.0.0.1:8087 [track-uid]`.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Where the demo plays out.
const CENTER: (f64, f64) = (31.052, -7.912);

fn attr<'a>(event: &'a str, name: &str) -> &'a str {
    let key = format!(" {name}=\"");
    event
        .find(&key)
        .map(|at| &event[at + key.len()..])
        .and_then(|rest| rest.split('"').next())
        .unwrap_or("")
}

/// Now plus `secs`, as CoT writes times.
fn iso(secs: u64) -> String {
    let t = SystemTime::now() + Duration::from_secs(secs);
    let s = t.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
    let (days, rem) = (s / 86_400, s % 86_400);
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

fn event(uid: &str, kind: &str, lat: f64, lon: f64, callsign: &str, course: f64) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <event version=\"2.0\" uid=\"{uid}\" type=\"{kind}\" how=\"h-e\" time=\"{now}\" \
         start=\"{now}\" stale=\"{stale}\"><point lat=\"{lat:.7}\" lon=\"{lon:.7}\" hae=\"1500.0\" \
         ce=\"9999999.0\" le=\"9999999.0\"/><detail><contact callsign=\"{callsign}\"/>\
         <track course=\"{course:.1}\" speed=\"1.4\"/></detail></event>",
        now = iso(0),
        stale = iso(30),
    )
}

fn main() -> std::io::Result<()> {
    let addr = std::env::args().nth(1).unwrap_or("127.0.0.1:8087".into());
    let named = std::env::args().nth(2);
    let mut socket = TcpStream::connect(&addr)?;
    eprintln!("connected to {addr} as VIPER");

    // The picture as the gateway sends it: the last event heard for each uid.
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let reader = BufReader::new(socket.try_clone()?);
    let sink = heard.clone();
    std::thread::spawn(move || {
        let mut reader = reader;
        let mut event = Vec::new();
        loop {
            event.clear();
            loop {
                if reader.read_until(b'>', &mut event).unwrap_or(0) == 0 {
                    return;
                }
                if event.ends_with(b"</event>") {
                    break;
                }
            }
            let e = String::from_utf8_lossy(&event).into_owned();
            let mut heard = sink.lock().unwrap();
            heard.retain(|h| attr(h, "uid") != attr(&e, "uid"));
            heard.push(e);
        }
    });

    let started = Instant::now();
    let mut marked = false;
    for step in 0u32.. {
        let a = f64::from(step) * 0.05;
        let (lat, lon) = (CENTER.0 + 0.004 * a.cos(), CENTER.1 + 0.005 * a.sin());
        let course = (90.0 - a.to_degrees()).rem_euclid(360.0);
        socket
            .write_all(event("ANDROID-viper", "a-f-G-U-C", lat, lon, "VIPER", course).as_bytes())?;
        println!("VIPER at {lat:.5}, {lon:.5}");

        if !marked && started.elapsed() >= Duration::from_secs(6) {
            let heard = heard.lock().unwrap();
            let target = heard.iter().find(|e| match &named {
                Some(uid) => attr(e, "uid") == uid,
                None => !["a-f-", "a-h-"]
                    .iter()
                    .any(|p| attr(e, "type").starts_with(p)),
            });
            if let Some(e) = target {
                let (uid, kind) = (attr(e, "uid"), attr(e, "type"));
                let hostile = format!("a-h-{}", kind.splitn(3, '-').nth(2).unwrap_or("G"));
                let (lat, lon) = (
                    attr(e, "lat").parse().unwrap_or(0.0),
                    attr(e, "lon").parse().unwrap_or(0.0),
                );
                socket.write_all(
                    event(uid, &hostile, lat, lon, attr(e, "callsign"), 0.0).as_bytes(),
                )?;
                println!("marked {uid} ({}) {hostile}", attr(e, "callsign"));
                marked = true;
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}
