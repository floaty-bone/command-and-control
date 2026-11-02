//! A long job's context (AGENT_PLAN step 4, REWORK_PLAN 3.5). A job's conversation grows with every
//! wake and every tool's answer, and a model reads only so much: a local one 16K tokens. Before each
//! model turn the agent estimates what it would send; past 70% of the model's budget, everything
//! before the last few turns becomes one summary the agent program writes itself (not the model, so
//! it is exact, costs nothing, and can't drop a limit): the ask, the plan and limits, the orders and
//! how each stands, the operator's words and the questions answered. The old picture data goes with
//! the dropped turns: it is stale, and the model looks again. The transcript keeps everything.

use crate::jobs::Job;
use crate::limits;
use crate::model::{Block, Role, Turn};
use crate::picture::{Picture, is_live, spec_text};

/// What the agent estimates a token is, in characters: on the safe side for English and JSON.
const CHARS_PER_TOKEN: f64 = 3.5;
/// A picture, counted as about 1,600 tokens.
const IMAGE_CHARS: usize = 5_600;
/// Past this share of the budget, a job compacts...
const COMPACT_AT: f64 = 0.7;
/// ...to about this share of it, the prompt and tools included, so it runs a while before the next.
const AFTER: f64 = 0.5;
/// Tokens kept for the summary itself.
const SUMMARY: usize = 600;

/// The opening of a summary turn, and how many of the model's turns since the ask it stands for.
pub const OPEN: &str = "<job-summary model-turns=\"";

/// The model's budget in tokens: `C2_AGENT_CONTEXT`, else what its kind is known to read.
pub fn budget(model: &str) -> usize {
    std::env::var("C2_AGENT_CONTEXT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if model.starts_with("claude") {
            150_000
        } else {
            16_000
        })
}

/// An estimate of a turn's tokens.
fn tokens(t: &Turn) -> usize {
    let chars: usize = t
        .blocks
        .iter()
        .map(|b| match b {
            Block::Text(x) => x.len(),
            Block::Call { name, input, .. } => name.len() + input.to_string().len(),
            Block::Result { content, .. } => content.len(),
            Block::Image { .. } => IMAGE_CHARS,
        })
        .sum();
    (chars as f64 / CHARS_PER_TOKEN).ceil() as usize + 4
}

/// What a conversation costs to send: the fixed part (the prompt and the tools) and its turns.
pub fn size(fixed_chars: usize, turns: &[Turn]) -> usize {
    (fixed_chars as f64 / CHARS_PER_TOKEN).ceil() as usize + turns.iter().map(tokens).sum::<usize>()
}

/// Compacts the job's turns if they no longer fit; returns how many turns the summary replaced.
pub fn fit(job: &mut Job, p: &Picture, fixed_chars: usize, budget: usize) -> Option<usize> {
    if (size(fixed_chars, &job.turns) as f64) < budget as f64 * COMPACT_AT {
        return None;
    }
    // Keep the latest turns that fit, starting at one of the model's turns: its calls' answers follow
    // it, so no answer is left without the call it answers. At least the last of them is kept.
    let room = ((budget as f64 * AFTER) as usize).saturating_sub(size(fixed_chars, &[]) + SUMMARY);
    let assistant: Vec<usize> = (0..job.turns.len())
        .filter(|&i| job.turns[i].role == Role::Assistant)
        .collect();
    let mut from = *assistant.last()?;
    for &i in assistant.iter().rev() {
        if i == 0 || size(0, &job.turns[i..]) > room {
            break;
        }
        from = i;
    }
    if from <= 1 {
        return None;
    }
    let dropped: Vec<Turn> = job.turns.drain(..from).collect();
    let summary = summarise(job, p, &dropped);
    job.turns.insert(0, Turn::user(vec![Block::Text(summary)]));
    Some(dropped.len())
}

/// The job so far, as the program can say it exactly.
fn summarise(job: &Job, p: &Picture, dropped: &[Turn]) -> String {
    // The model's turns since the ask, counting any summary already among them.
    let mut since = 0;
    for t in dropped {
        match t.role {
            Role::Assistant => since += 1,
            Role::User => {
                for b in &t.blocks {
                    if let Block::Text(x) = b {
                        if let Some(n) = x.strip_prefix(OPEN) {
                            since = n
                                .split('"')
                                .next()
                                .and_then(|n| n.parse().ok())
                                .unwrap_or(0);
                        } else if !job.ask.is_empty() && x.contains(&job.ask) {
                            since = 0;
                        }
                    }
                }
            }
        }
    }
    let mut out = vec![
        format!("{OPEN}{since}\">"),
        "Written by the agent program: the job so far, in place of its earlier turns, to keep within \
         the model's context. Look at the picture again for anything you need now."
            .to_string(),
        format!("The operator asked: {}", job.ask),
    ];
    if let Some(plan) = &job.plan {
        let mut line = format!(
            "Plan{}: {}",
            if plan.approved { " (approved)" } else { "" },
            if plan.purpose.is_empty() {
                &job.ask
            } else {
                &plan.purpose
            }
        );
        for (i, s) in plan.steps.iter().enumerate() {
            line.push_str(&format!(" / {}. {s}", i + 1));
        }
        out.push(line);
    }
    out.push(format!("Limits: {}", limits::told(&job.limits)));
    if job.limits.max_orders > 0 {
        out.push(format!(
            "Orders given against the limit: {} of {}",
            job.limits.given, job.limits.max_orders
        ));
    }
    let orders: Vec<String> = job
        .orders
        .iter()
        .map(|id| {
            let shares: Vec<_> = p
                .tasks
                .values()
                .filter(|t| &t.task_id == id || &t.parent_task_id == id)
                .collect();
            match shares.first() {
                Some(t) => {
                    let who = if shares.len() > 1 {
                        p.name_of(&t.team_id)
                    } else {
                        p.name_of(&t.assignee_id)
                    };
                    let what = spec_text(p, t);
                    let state = if shares.iter().any(|t| is_live(t)) {
                        "running or to start"
                    } else {
                        "ended"
                    };
                    format!("{who}: {what} ({state})")
                }
                None => format!("{id} (no longer in the picture)"),
            }
        })
        .collect();
    if !orders.is_empty() {
        out.push(format!("Orders it gave: {}", orders.join("; ")));
    }
    if !job.stood_down.is_empty() {
        let names: Vec<String> = job
            .stood_down
            .iter()
            .map(|(id, why)| format!("{} ({why})", p.name_of(id)))
            .collect();
        out.push(format!(
            "Stood down for, never to order again in this job: {}",
            names.join("; ")
        ));
    }
    // The operator's own words, and its questions with their answers, in order.
    let mut asked: Vec<String> = Vec::new();
    let mut questions = std::collections::HashMap::new();
    for t in dropped {
        for b in &t.blocks {
            match b {
                Block::Text(x) if t.role == Role::User && !x.starts_with(OPEN) && x != &job.ask => {
                    asked.push(format!("Said: {}", one_line(x)))
                }
                Block::Call { id, name, input } if name == "ask_operator" => {
                    questions.insert(
                        id.clone(),
                        input["question"].as_str().unwrap_or_default().to_string(),
                    );
                }
                Block::Result { id, content, .. } => {
                    if let Some(q) = questions.get(id) {
                        asked.push(format!("Asked \"{}\": {}", one_line(q), one_line(content)));
                    } else if content.starts_with("The operator says") {
                        asked.push(one_line(content));
                    }
                }
                _ => {}
            }
        }
    }
    out.extend(asked);
    out.push("</job-summary>".into());
    out.join("\n")
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{Limits, Plan};
    use crate::model::{Model, ToolSpec};
    use serde_json::json;

    /// A job that has woken 100 times, each wake a look at a large picture.
    fn long_job() -> Job {
        let mut job = Job {
            ask: "Keep HAWK over AO until I say".into(),
            plan: Some(Plan {
                purpose: "HAWK over AO".into(),
                steps: vec!["Orbit AO".into(), "Hold until told".into()],
                approved: true,
            }),
            limits: Limits {
                names: vec!["HAWK".into()],
                area_name: "AO".into(),
                max_orders: 3,
                given: 1,
                ..Limits::default()
            },
            orders: vec!["t-1".into()],
            ..Job::default()
        };
        job.turns
            .push(Turn::user(vec![Block::Text(job.ask.clone())]));
        let picture = "<picture-data>\n".to_string()
            + &"BRAVO-2 at 31.0, -7.9, holding. ".repeat(40)
            + "\n</picture-data>";
        for i in 0..100 {
            let call = |name: &str, input| Block::Call {
                id: format!("c{i}"),
                name: name.into(),
                input,
            };
            let (asked, answer) = if i == 10 {
                (
                    call("ask_operator", json!({"question": "Orbit closer?"})),
                    "Yes, 400 m".to_string(),
                )
            } else {
                (
                    call("wait_for", json!({"until": "order_ends", "of": "HAWK"})),
                    picture.clone(),
                )
            };
            job.turns.push(Turn {
                role: Role::Assistant,
                blocks: vec![asked],
                raw: None,
            });
            job.turns.push(Turn::user(vec![Block::Result {
                id: format!("c{i}"),
                content: answer,
                is_error: false,
            }]));
        }
        job
    }

    #[test]
    fn a_long_job_stays_within_its_budget_and_keeps_its_plan_limits_and_orders() {
        let mut job = long_job();
        let budget = 16_000;
        let fixed = 20_000; // the prompt and the tools, in characters
        assert!(size(fixed, &job.turns) > budget, "it would not fit");
        let replaced = fit(&mut job, &Picture::default(), fixed, budget).expect("compacted");
        assert!(replaced > 150);
        assert!(size(fixed, &job.turns) < (budget as f64 * COMPACT_AT) as usize);
        // A valid conversation: the summary, then one of the model's turns with its answers after it.
        assert_eq!(job.turns[0].role, Role::User);
        assert_eq!(job.turns[1].role, Role::Assistant);
        let Block::Text(summary) = &job.turns[0].blocks[0] else {
            panic!("no summary")
        };
        assert!(summary.starts_with(OPEN));
        assert!(summary.contains("The operator asked: Keep HAWK over AO until I say"));
        assert!(
            summary.contains("Plan (approved): HAWK over AO / 1. Orbit AO / 2. Hold until told")
        );
        assert!(summary.contains("Limits: Only HAWK · in AO · at most 3 orders"));
        assert!(summary.contains("Orders given against the limit: 1 of 3"));
        assert!(summary.contains("Orders it gave: t-1"));
        assert!(summary.contains("Asked \"Orbit closer?\": Yes, 400 m"));
        assert!(
            !summary.contains("picture-data>\n"),
            "old picture data is dropped"
        );
        // It counts the model's turns since the ask that it replaced.
        let n: usize = summary[OPEN.len()..]
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(n, replaced / 2);
        // Under budget, nothing changes.
        assert_eq!(fit(&mut job, &Picture::default(), fixed, budget), None);
    }

    #[tokio::test]
    async fn a_compacted_job_kept_on_disk_carries_on_under_another_model() {
        let mut job = long_job();
        fit(&mut job, &Picture::default(), 20_000, 16_000).expect("compacted");
        // As the job store keeps it, then read back by an agent with a different model in its slot.
        let kept = serde_json::to_string(&job).unwrap();
        let back: Job = serde_json::from_str(&kept).unwrap();
        let script = std::env::temp_dir().join(format!("c2-compact-{}.json", std::process::id()));
        std::fs::write(&script, r#"{"replies": [], "jobs": [{"ask": "Keep HAWK over AO", "replies": [{"text": "a"}]}]}"#).unwrap();
        let model = Model::from_spec(&format!("script:{}", script.display())).unwrap();
        let tools: Vec<ToolSpec> = Vec::new();
        let reply = model.turn("", &tools, &back.turns).await.unwrap();
        // The script reads how far into the job it is from the summary: well past its one reply.
        let Block::Text(said) = &reply.turn.blocks[0] else {
            panic!("no text")
        };
        assert_eq!(said, "The script has ended.");
    }
}
