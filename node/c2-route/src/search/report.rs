//! A plan's search in words, a line at a time, found or not: every corridor tried, each search on it, how far it got
//! toward B, where its effort went and what refused it, and a reading of why it stopped. The node logs it for every
//! plan, and writes it beside the development mesh viewer's file (`C2_MESH_DUMP`).

use super::{Found, Outcome, Plan, Progress, Try};

fn n(x: usize) -> String {
    let s = x.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            o.push(',');
        }
        o.push(c);
    }
    o
}

fn km(m: f64) -> String {
    if !m.is_finite() {
        "∞".into()
    } else if m < 10_000.0 {
        format!("{:.1} km", m / 1000.0)
    } else {
        format!("{:.0} km", m / 1000.0)
    }
}

fn secs(ms: f64) -> String {
    if ms < 10_000.0 { format!("{:.1} s", ms / 1000.0) } else { format!("{:.0} s", ms / 1000.0) }
}

fn clock(s: f64) -> String {
    let s = s.max(0.0).round() as i64;
    format!("+{}:{:02}", s / 60, s % 60)
}

fn level(alts: &[f64], k: usize) -> String {
    match alts.get(k) {
        Some(a) if a.is_nan() => "floor".into(),
        Some(a) => format!("{a:.0} m"),
        None => format!("level {k}"),
    }
}

/// The last state of a way, as "at 2,250 m, +12:30, 41 km along".
fn end_of(f: &Found) -> String {
    match f.visits.last() {
        Some(v) => format!("at {:.0} m, {}, {} along A→B, {} across", v.alt_m, clock(f.cost.time_s), km(v.sd.s), km(v.sd.d)),
        None => String::new(),
    }
}

/// One search's lines, indented by `pad`.
fn search_lines(out: &mut Vec<String>, o: &Outcome, t: &Try, name: &str, pad: &str) {
    let p: &Progress = &o.progress;
    let st = &o.stats;
    let ended = if o.found.is_some() {
        if o.found.as_ref().is_some_and(|f| f.proven) { "found the route" } else { "found a route, not proven the best" }
    } else if st.budget_hit {
        "stopped by its budget, no route"
    } else {
        "ran out of ways, no route"
    };
    out.push(format!("{pad}{name} (inflation {:.1}, budget {}): {ended} after {}", p.inflation, secs(p.budget_ms), secs(st.ms)));
    let pad2 = format!("{pad}  ");
    // How far toward B.
    if p.start_m.is_finite() && p.start_m > 0.0 {
        let share = 100.0 * (1.0 - p.closest_m / p.start_m);
        let at = p.closest.as_ref().map(end_of).unwrap_or_default();
        out.push(format!(
            "{pad2}Closest to B: {} left along the mesh of {} from A ({share:.0}% of the way), {at}",
            km(p.closest_m),
            km(p.start_m)
        ));
    } else {
        out.push(format!("{pad2}B can't be reached from A on this mesh at all: every way round is closed"));
    }
    // Where the effort went.
    let points = p.at_point.iter().filter(|&&c| c > 0).count();
    out.push(format!(
        "{pad2}Effort: {} expanded at {} of {} points ({:.0}%), {:.2} a state of {}; {} labels made, {} turned away as no better than one there, {} over the cap of {} a state, {} with no way on to B in their fuel",
        n(st.expanded),
        n(points),
        n(t.nodes),
        100.0 * points as f64 / t.nodes.max(1) as f64,
        st.expanded as f64 / p.states.max(1) as f64,
        n(p.states),
        n(st.labels),
        n(st.dominated),
        n(st.capped),
        super::MAX_LABELS,
        n(st.infeasible),
    ));
    let total: u32 = p.at_level.iter().sum();
    if total > 0 {
        let by: Vec<String> = p
            .at_level
            .iter()
            .enumerate()
            .filter(|(_, c)| **c > 0)
            .map(|(k, &c)| format!("{} {:.0}%", level(&t.alts, k), 100.0 * c as f64 / total as f64))
            .collect();
        out.push(format!("{pad2}By level: {}", by.join(" · ")));
    }
    if !p.refused.is_empty() {
        let r: Vec<String> = p.refused.iter().take(6).map(|(why, c)| format!("{} {}", why, n(*c as usize))).collect();
        out.push(format!("{pad2}Refused (joins and level changes): {}", r.join(" · ")));
    }
    if !p.avoided.is_empty() {
        let r: Vec<String> = p.avoided.iter().take(6).map(|(why, c)| format!("{why} {}", n(*c as usize))).collect();
        out.push(format!("{pad2}Avoided (inside a threat's reach): {}", r.join(" · ")));
    }
    // Its course: at most eight samples, evenly.
    if p.samples.len() > 1 {
        let k = p.samples.len();
        let pick: Vec<usize> = if k <= 8 { (0..k).collect() } else { (0..8).map(|i| i * (k - 1) / 7).collect() };
        let c: Vec<String> = pick
            .iter()
            .map(|&i| {
                let s = &p.samples[i];
                format!("{} {} left ({} expanded, {} queued, f {:.2})", secs(s.ms), km(s.closest_m), n(s.expanded), n(s.open), s.f)
            })
            .collect();
        out.push(format!("{pad2}Course: {}", c.join(" → ")));
    }
    if o.found.is_none() {
        out.push(format!("{pad2}Reading: {}", reading(o, t)));
    }
}

/// Why a search found nothing, in a sentence or two.
fn reading(o: &Outcome, t: &Try) -> String {
    let p = &o.progress;
    if !p.start_m.is_finite() {
        return "the corridor holds no way from A to B: a wider corridor, or what closes it, is the answer".into();
    }
    if !o.stats.budget_hit {
        let top = p.refused.first().map(|r| r.0.to_lowercase()).unwrap_or_else(|| "the fuel and reserve".into());
        return format!("every way it could take was closed or ran short of fuel before B; most were refused by {top}");
    }
    // Out of time: was it still moving toward B in its second half?
    // Where it was at half time: the last sample by then (none where it sampled too little to say).
    let half = p.samples.iter().rev().find(|s| s.ms <= p.budget_ms / 2.0).map(|s| s.closest_m);
    let end = p.closest_m;
    let stalled = half.is_some_and(|h| h - end < 2_000.0);
    let covered = o.stats.expanded as f64 / p.states.max(1) as f64;
    let mut s = String::from("out of time, not out of room");
    if stalled {
        s.push_str(&format!(
            "; it got no nearer B in the second half of its budget ({} left at half time, {} at the end)",
            km(half.unwrap_or(end)),
            km(end)
        ));
    }
    if covered > 0.5 {
        s.push_str(&format!(
            "; it expanded {covered:.1} labels a state over {} points × {} levels: the cost estimate isn't steering it, so it fills in every level and every way near its front instead of pushing on",
            n(t.nodes),
            t.levels
        ));
    } else if stalled {
        s.push_str("; it is spending its time on ways that cost about the same, near its front");
    }
    s
}

/// The plan's search in lines: a headline, then each corridor tried and each search on it.
pub fn report(plan: &Plan, length_m: f64) -> Vec<String> {
    let mut out = Vec::new();
    let last = plan.outcome();
    let head = match last {
        Some(o) if o.found.is_some() => "route found".to_string(),
        Some(o) if o.stats.budget_hit => "no route: out of time".to_string(),
        Some(o) => o.why_none.clone().unwrap_or_else(|| "no route".into()),
        None => plan.refused.clone().unwrap_or_else(|| "no corridor".into()),
    };
    out.push(format!("Plan over {} A→B, {} corridor(s) tried: {head}", km(length_m), plan.tries.len()));
    if let Some(e) = &plan.refused {
        out.push(format!("  Refused a corridor: {e}"));
    }
    if let Some(t) = &plan.track {
        let what = match (&t.skipped, &t.outcome) {
            (Some(why), _) => format!("skipped: {why}"),
            (None, Some(o)) if o.found.is_some() => {
                format!("found, {} off the line at most, {} expanded", km(t.off_m), n(o.stats.expanded))
            }
            (None, Some(o)) => o.why_none.clone().unwrap_or_else(|| "no route".into()),
            (None, None) => "no route".into(),
        };
        out.push(format!(
            "  Track · {} wide · {} · {} points × {} levels · air {} · compile {} · estimate {} · {} in all · {what}",
            km(t.width_m),
            km(t.spacing_m),
            n(t.nodes),
            t.levels,
            secs(t.air_ms),
            secs(t.compile_ms),
            secs(t.heuristic_ms),
            secs(t.ms),
        ));
    }
    for (i, t) in plan.tries.iter().enumerate() {
        let name = if t.bent_m > 0.0 { format!("Tube along the track ({} off the line)", km(t.bent_m)) } else { "Corridor".into() };
        out.push(format!(
            "  {name} {} · {} wide · {} in the open, {} near outlines · {} points × {} levels = {} states · compile {} · mesh {} · air {} · estimate {}",
            i + 1,
            km(t.width_m),
            km(t.lateral_m),
            km(t.fine_m),
            n(t.nodes),
            t.levels,
            n(t.nodes * t.levels),
            secs(t.compile_ms),
            secs(t.mesh_ms),
            secs(t.air_ms),
            secs(t.heuristic_ms),
        ));
        if let Some(f) = &t.outcome.first {
            search_lines(&mut out, f, t, "Search as set", "    ");
            search_lines(&mut out, &t.outcome, t, "Greedy retry", "    ");
        } else {
            search_lines(&mut out, &t.outcome, t, "Search", "    ");
        }
    }
    out
}
