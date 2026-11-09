//! A searched corridor as JSON for the development mesh viewer (`frontend/dev/mesh.html`): every mesh point with
//! what closes it at each level, the joins, the outlines, the route and how the search went. In the corridor's own
//! frame (s along A→B, d across it, metres; altitudes m MSL). Written by `examples/mesh_view.rs` for synthetic
//! scenes, and by the node for each order it plans when `C2_MESH_DUMP` is set.

use std::fmt::Write as _;

use crate::compile::What;
use crate::geo::Sd;
use crate::search::{Corridor, Level, Options};
use crate::shape::Shape;

/// A string as a JSON string.
pub fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => write!(o, "\\u{:04x}", c as u32).unwrap(),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn ring(pts: impl Iterator<Item = Sd>) -> String {
    pts.map(|p| format!("[{:.1},{:.1}]", p.s, p.d)).collect::<Vec<_>>().join(",")
}

/// The corridor `k` an order was searched in, with its answer `o`, departing at `depart_ms`. `meta` is a JSON object
/// of the caller's own (the asset, the order, the scene), kept as given.
pub fn mesh_json(k: &Corridor, o: &Options, depart_ms: i64, meta: &str) -> String {
    let (c, mesh) = (&k.c, &k.mesh);
    let mut j = String::with_capacity(16 << 20);
    write!(j, "{{\"meta\":{meta},").unwrap();
    // The frame's ends, for placing it on the globe: s and d are along and across their great circle.
    let f = &c.frame;
    write!(j, "\"frame\":{{\"a\":[{},{}],\"b\":[{},{}]}},", f.a.lat, f.a.lon, f.b.lat, f.b.lon).unwrap();
    write!(
        j,
        "\"spec\":{{\"lateral\":{},\"fine\":{},\"fine_radius\":{},\"width\":{},\"band_step\":{}}},",
        mesh.spec.lateral, mesh.spec.fine, mesh.spec.fine_radius, mesh.spec.width, c.params.band_step
    )
    .unwrap();
    write!(j, "\"length\":{:.1},\"ceiling\":{},\"floor_level\":{},", c.frame.length, c.params.ceiling, c.floor_level).unwrap();
    write!(j, "\"levels\":[{}],", c.levels.iter().map(|l| format!("{l}")).collect::<Vec<_>>().join(",")).unwrap();
    // Each point: s, d, spacing, floor (null where no terrain is held), one letter a level for what closes it at
    // the departure: o open, t terrain, c the ceiling, z anything else (a zone, a hazard, a threat, the weather).
    j.push_str("\"nodes\":[");
    for (i, n) in mesh.nodes.iter().enumerate() {
        if i > 0 {
            j.push(',');
        }
        let states: String = c
            .levels
            .iter()
            .map(|&alt| match c.at(n.at, alt, depart_ms).blocked.map(|b| b.what) {
                None => 'o',
                Some(What::Terrain) => 't',
                Some(What::Ceiling) => 'c',
                Some(_) => 'z',
            })
            .collect();
        let floor = c.floor(n.at).map_or("null".to_string(), |f| format!("{f:.1}"));
        write!(j, "[{:.1},{:.1},{},{floor},\"{states}\"]", n.at.s, n.at.d, n.spacing).unwrap();
    }
    j.push_str("],\"joins\":[");
    let mut first = true;
    for i in 0..mesh.len() as u32 {
        for &n in mesh.neighbours(i) {
            if n > i {
                if !first {
                    j.push(',');
                }
                first = false;
                write!(j, "{i},{n}").unwrap();
            }
        }
    }
    j.push_str("],\"outlines\":[");
    for (v, shape) in c.outlines().iter().enumerate() {
        if v > 0 {
            j.push(',');
        }
        let pts = match shape {
            Shape::Polygon(r) => ring(r.iter().copied().chain(r.first().copied())),
            Shape::Circle { c: o, r } => ring((0..=72).map(|i| {
                let a = (i as f64 * 5.0).to_radians();
                Sd::new(o.s + r * a.cos(), o.d + r * a.sin())
            })),
            Shape::Point(p) => ring((0..=12).map(|i| {
                let a = (i as f64 * 30.0).to_radians();
                Sd::new(p.s + 300.0 * a.cos(), p.d + 300.0 * a.sin())
            })),
        };
        write!(j, "{{\"name\":{},\"pts\":[{pts}]}}", json_str(c.name(v as u32))).unwrap();
    }
    let tr = o.plan.tries.last();
    let found = tr.and_then(|t| t.outcome.found.as_ref());
    j.push_str("],\"route\":[");
    // Each state the search took, in order: s, d, alt, then for the viewer's raw path the mesh point, the level
    // (index into `levels`, -1 the floor), seconds since departure, the airspeed of the join to it (0 a level
    // change), fuel or charge left, the cost so far and the seconds exposed so far.
    if let Some(f) = found {
        let v: Vec<String> = f
            .visits
            .iter()
            .filter(|v| v.level != Level::Start)
            .map(|v| {
                let level = match v.level {
                    Level::Cruise(l) => l as i32,
                    _ => -1,
                };
                format!(
                    "[{:.1},{:.1},{:.1},{},{},{:.1},{:.1},{:.3},{:.3},{:.1}]",
                    v.sd.s,
                    v.sd.d,
                    v.alt_m,
                    v.node,
                    level,
                    (v.t_ms - depart_ms) as f64 / 1000.0,
                    v.airspeed_mps,
                    v.left,
                    v.cost,
                    v.exposed_s
                )
            })
            .collect();
        j.push_str(&v.join(","));
    }
    j.push_str("],\"points\":[");
    if let Some(d) = &o.route {
        let v: Vec<String> = d
            .points
            .iter()
            .map(|p| {
                let sd = c.frame.to_sd(p.at);
                format!("[{:.1},{:.1},{:.1},{}]", sd.s, sd.d, p.alt_m, json_str(&p.why))
            })
            .collect();
        j.push_str(&v.join(","));
    }
    j.push_str("],");
    // How far the search got, found or not: each point's labels expanded (every search on this corridor together),
    // the way to the label that got closest to B (s, d, alt), and the plan's report in lines.
    if let Some(t) = tr {
        let searches: Vec<&crate::search::Outcome> = t.outcome.first.as_deref().into_iter().chain([&t.outcome]).collect();
        let heat: Vec<String> = (0..mesh.len())
            .map(|i| searches.iter().map(|o| o.progress.at_point.get(i).copied().unwrap_or(0)).sum::<u32>().to_string())
            .collect();
        let closest = searches
            .iter()
            .map(|o| &o.progress)
            .filter(|p| p.closest.is_some())
            .min_by(|a, b| a.closest_m.total_cmp(&b.closest_m));
        let way: Vec<String> = closest
            .and_then(|p| p.closest.as_ref())
            .map(|f| {
                f.visits
                    .iter()
                    .filter(|v| v.level != Level::Start)
                    .map(|v| format!("[{:.1},{:.1},{:.1}]", v.sd.s, v.sd.d, v.alt_m))
                    .collect()
            })
            .unwrap_or_default();
        let lines: Vec<String> = crate::search::report(&o.plan, c.frame.length).iter().map(|l| json_str(l)).collect();
        write!(
            j,
            "\"progress\":{{\"expanded_at\":[{}],\"closest\":[{}],\"closest_m\":{},\"report\":[{}]}},",
            heat.join(","),
            way.join(","),
            closest.map_or("null".into(), |p| if p.closest_m.is_finite() { format!("{:.0}", p.closest_m) } else { "null".into() }),
            lines.join(",")
        )
        .unwrap();
    }
    let stats = tr.map(|t| t.outcome.stats).unwrap_or_default();
    write!(
        j,
        "\"result\":{{\"fuel\":{},\"time_s\":{},\"proven\":{},\"why_none\":{},\"expanded\":{},\"labels\":{},\"search_ms\":{:.0},\"heuristic_ms\":{:.0},\"compile_ms\":{:.0},\"mesh_ms\":{:.0},\"tries\":{}}}}}",
        o.route.as_ref().map_or("null".into(), |d| format!("{:.3}", d.cost.fuel_used)),
        o.route.as_ref().map_or("null".into(), |d| format!("{:.0}", d.cost.time_s)),
        o.route.as_ref().is_some_and(|d| d.proven),
        json_str(o.why_none.as_deref().unwrap_or("")),
        stats.expanded,
        stats.labels,
        stats.ms,
        tr.map_or(0.0, |t| t.heuristic_ms),
        tr.map_or(0.0, |t| t.compile_ms),
        tr.map_or(0.0, |t| t.mesh_ms),
        o.plan.tries.len(),
    )
    .unwrap();
    j
}
