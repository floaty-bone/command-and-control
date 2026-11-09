//! The geoid's height at points, for checking the browser's reading of the same grid against the node's:
//! `cargo run -p c2-route --example geoid_at -- 31.5,-7.9 ...`, or `lat,lon` lines on stdin with no arguments.
use std::io::BufRead;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let lines: Vec<String> =
        if args.is_empty() { std::io::stdin().lock().lines().map_while(Result::ok).collect() } else { args };
    for a in lines.iter().filter(|l| !l.trim().is_empty()) {
        let (lat, lon) = a.trim().split_once(',').expect("lat,lon");
        let (lat, lon): (f64, f64) = (lat.parse().unwrap(), lon.parse().unwrap());
        println!("{lat},{lon},{:.6}", c2_route::geoid::undulation(lat, lon));
    }
}
