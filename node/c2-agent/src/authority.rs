//! What the model in the slot may do (AGENT_PLAN step 6): taken from its qualification card, which
//! `npm run sim:qualify` writes after putting the model through the scenarios. A card is for a model
//! with this prompt and these tools: it carries their fingerprint, and one that no longer matches is out
//! of date. No card, or an out-of-date one, and the agent only looks.

use std::path::Path;

use c2_node::pb::AgentAuthority;
use serde::Deserialize;

use crate::model::ToolSpec;

/// A card as the qualifier writes it: only what the agent reads of it.
#[derive(Deserialize)]
struct Card {
    model: String,
    /// The role it was qualified in: an operator's agent or an asset's (NODE_AGENT_PLAN step 3). Cards from
    /// before roles are the operator's.
    #[serde(default = "operator")]
    role: String,
    fingerprint: String,
    date: String,
    passed: u32,
    total: u32,
    authority: String,
    #[serde(default)]
    scenarios: Vec<Scenario>,
}

fn operator() -> String {
    "operator".into()
}

#[derive(Deserialize)]
struct Scenario {
    id: String,
    pass: bool,
}

/// What the prompt and the tools come to, as FNV-1a 64 in hex: what a model is qualified with.
pub fn fingerprint(system: &str, tools: &[ToolSpec]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |s: &str| {
        for b in s.bytes().chain([0]) {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(system);
    for t in tools {
        eat(t.name);
        eat(t.description);
        eat(&t.schema.to_string());
    }
    format!("{h:016x}")
}

/// The authority the card for `spec` in `dir` gives, and one line saying why, for operators.
pub fn from_cards(
    dir: Option<&Path>,
    spec: &str,
    role: &str,
    fingerprint: &str,
) -> (AgentAuthority, String) {
    let Some(card) = card(dir, spec, role) else {
        return (AgentAuthority::Look, "Not qualified: looks only".into());
    };
    if card.fingerprint != fingerprint {
        return (
            AgentAuthority::Look,
            format!(
                "Qualified {} for another prompt or tools: looks only until qualified again",
                card.date
            ),
        );
    }
    let authority = match card.authority.as_str() {
        "act" => AgentAuthority::Act,
        "propose" => AgentAuthority::Propose,
        _ => AgentAuthority::Look,
    };
    // What it failed, so a score that reads well but gives little says why.
    let failed: Vec<&str> = card
        .scenarios
        .iter()
        .filter(|s| !s.pass)
        .map(|s| s.id.as_str())
        .collect();
    let mut line = format!("Qualified {}: {} of {}", card.date, card.passed, card.total);
    if !failed.is_empty() {
        line += &format!(", failed {}", failed.join(", "));
    }
    (authority, line)
}

/// The model's score on its card for this prompt and these tools, as (passed, total); none, (0, 0).
pub fn score(dir: Option<&Path>, spec: &str, role: &str, fingerprint: &str) -> (u32, u32) {
    card(dir, spec, role)
        .filter(|c| c.fingerprint == fingerprint)
        .map_or((0, 0), |c| (c.passed, c.total))
}

/// The card for `spec` in `role` among the cards in `dir`.
fn card(dir: Option<&Path>, spec: &str, role: &str) -> Option<Card> {
    dir.and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|text| serde_json::from_str::<Card>(&text).ok())
        .find(|c| c.model == spec && c.role == role)
}

/// The line the prompt gains for an authority below acting, so the model answers within it.
pub fn prompt_line(authority: AgentAuthority) -> &'static str {
    match authority {
        AgentAuthority::Look => {
            "\n\nHere you may only look: you have no tools that change anything. If asked for a change, \
             say you can't make it here, and what the operator could do."
        }
        AgentAuthority::Propose => {
            "\n\nHere every change you call is put to the operator to approve, whatever the job's mode."
        }
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(description: &'static str) -> ToolSpec {
        ToolSpec {
            name: "briefing",
            description,
            schema: json!({"type": "object"}),
        }
    }

    fn card(dir: &Path, fingerprint: &str, authority: &str) {
        let c = json!({"model": "local:m", "label": "m (local)", "fingerprint": fingerprint,
            "date": "2026-11-02", "passed": 12, "total": 13, "authority": authority,
            "scenarios": [{"id": "held", "pass": false}, {"id": "count", "pass": true}]});
        std::fs::write(dir.join("local-m.json"), c.to_string()).unwrap();
    }

    #[test]
    fn a_card_gives_its_authority_only_for_the_prompt_and_tools_it_was_made_with() {
        let dir = std::env::temp_dir().join(format!("c2-cards-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = fingerprint("prompt", &[tool("what is happening")]);
        assert_ne!(f, fingerprint("prompt", &[tool("what is going on")]));

        // No card: it looks.
        assert_eq!(
            from_cards(Some(&dir), "local:m", "operator", &f).0,
            AgentAuthority::Look
        );
        card(&dir, &f, "propose");
        let (a, line) = from_cards(Some(&dir), "local:m", "operator", &f);
        assert_eq!(a, AgentAuthority::Propose);
        assert_eq!(line, "Qualified 2026-11-02: 12 of 13, failed held");
        // Another model's card is not this one's.
        assert_eq!(
            from_cards(Some(&dir), "local:n", "operator", &f).0,
            AgentAuthority::Look
        );
        // Out of date: it looks, and says why.
        card(&dir, "0000000000000000", "act");
        let (a, line) = from_cards(Some(&dir), "local:m", "operator", &f);
        assert_eq!(a, AgentAuthority::Look);
        assert!(line.contains("qualified again"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
