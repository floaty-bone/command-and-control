//! Who a thing is beyond its name (IDENTITY_PLAN.md): what its transponder answered an interrogator, and what follows
//! from that. The codes are the publisher's; everything here is derived by whoever reads them, the same in every
//! client (the browser's `data/identity.ts` keeps the same rules).

use crate::pb::{Disposition, Entity, InterrogationResponse, TransponderCodes};

/// How long a reply is fresh, in milliseconds: older, it no longer refuses anything.
pub const FRESH_MS: i64 = 30_000;
/// How long a Mode 5 verdict means anything at all: older, the codes stay but the verdict is unknown.
pub const FORGET_MS: i64 = 300_000;

fn ms(t: &prost_types::Timestamp) -> i64 {
    t.seconds * 1000 + i64::from(t.nanos) / 1_000_000
}

/// A track's transponder codes as last heard, and how old they are, when an interrogator has asked it.
pub fn asked(e: &Entity, now_ms: i64) -> Option<(&TransponderCodes, i64)> {
    let t = e.transponder_codes.as_ref()?;
    let at = t.interrogated_time.as_ref()?;
    Some((t, now_ms - ms(at)))
}

/// The Mode 5 verdict while it still means something.
pub fn mode5(e: &Entity, now_ms: i64) -> Option<InterrogationResponse> {
    let (t, age) = asked(e, now_ms)?;
    let r = t.mode5.as_ref()?.mode5_interrogation_response();
    (age <= FORGET_MS && r != InterrogationResponse::Unspecified).then_some(r)
}

/// Whether it answers a valid Mode 5 that is still fresh: the one reply that says "friend".
pub fn friendly_reply(e: &Entity, now_ms: i64) -> bool {
    asked(e, now_ms).is_some_and(|(_, age)| age <= FRESH_MS)
        && mode5(e, now_ms) == Some(InterrogationResponse::Correct)
}

/// What IFF suggests the track is, when that differs from what it is called: a fresh valid Mode 5 says assumed
/// friendly, a fresh failed one suspicious. A code without Mode 5, or no reply, says nothing about allegiance.
pub fn suggestion(e: &Entity, now_ms: i64) -> Option<Disposition> {
    let (_, age) = asked(e, now_ms)?;
    if age > FRESH_MS {
        return None;
    }
    let now = disposition(e);
    match mode5(e, now_ms)? {
        InterrogationResponse::Correct
            if !matches!(now, Disposition::Friendly | Disposition::AssumedFriendly) =>
        {
            Some(Disposition::AssumedFriendly)
        }
        InterrogationResponse::Incorrect
            if !matches!(now, Disposition::Suspicious | Disposition::Hostile) =>
        {
            Some(Disposition::Suspicious)
        }
        _ => None,
    }
}

fn disposition(e: &Entity) -> Disposition {
    e.mil_view
        .as_ref()
        .map_or(Disposition::Unspecified, |m| m.disposition())
}

/// A friend's reply on something we call hostile or suspicious: the case that needs a person now.
pub fn mismatch(e: &Entity, now_ms: i64) -> bool {
    matches!(
        disposition(e),
        Disposition::Hostile | Disposition::Suspicious
    ) && friendly_reply(e, now_ms)
}

/// What an emergency Mode 3/A code means, for one of the three.
pub fn squawk_meaning(code: u32) -> Option<&'static str> {
    match code {
        7500 => Some("unlawful interference"),
        7600 => Some("radio failure"),
        7700 => Some("emergency"),
        _ => None,
    }
}

/// An emergency, and where it comes from: a squawk heard, or a flag a publisher or an operator set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emergency {
    /// The emergency code it squawks, if that is what says so.
    pub code: Option<u32>,
    /// An operator declared it, rather than the thing itself saying so.
    pub declared: bool,
}

impl Emergency {
    /// As an alert says it: "squawking 7700: emergency", "emergency declared".
    pub fn detail(&self) -> String {
        match self.code.and_then(|c| squawk_meaning(c).map(|m| (c, m))) {
            Some((c, m)) => format!("squawking {}: {m}", squawk(c)),
            None if self.declared => "emergency declared".into(),
            None => "emergency".into(),
        }
    }
}

/// Whether it is in an emergency (IDENTITY_PLAN step 4). An operator's word on it, either way, stands; else the
/// publisher's flag, or an emergency squawk in what was last heard, however old (it stays an emergency until
/// someone ends it or a newer reply shows another code).
pub fn emergency(e: &Entity) -> Option<Emergency> {
    let code = e
        .transponder_codes
        .as_ref()
        .map(|t| t.mode3)
        .filter(|c| squawk_meaning(*c).is_some());
    let flagged = e.indicators.as_ref().is_some_and(|i| i.emergency);
    let decided = e
        .overrides
        .as_ref()
        .is_some_and(|o| o.overrides.iter().any(|o| o.field_path == EMERGENCY_PATH));
    match (decided, flagged) {
        (true, true) => Some(Emergency {
            code,
            declared: true,
        }),
        (true, false) => None,
        (false, true) => Some(Emergency {
            code,
            declared: false,
        }),
        (false, false) => code.map(|c| Emergency {
            code: Some(c),
            declared: false,
        }),
    }
}

/// The override paths of the flags an operator sets.
pub const EMERGENCY_PATH: &str = "indicators.emergency";
pub const STARRED_PATH: &str = "indicators.starred";
pub const EXERCISE_PATH: &str = "indicators.exercise";

/// Four octal digits as they are read out.
pub fn squawk(code: u32) -> String {
    format!("{code:04}")
}

/// What IFF says of it, for the agent's picture: `IFF M5 valid`, `IFF 3/A 7000`, `IFF no reply`; None when never
/// asked. A reply past fresh says how old it is.
pub fn iff_words(e: &Entity, now_ms: i64) -> Option<String> {
    let (t, age) = asked(e, now_ms)?;
    let said = match mode5(e, now_ms) {
        Some(InterrogationResponse::Correct) => "IFF M5 valid".to_string(),
        Some(InterrogationResponse::Incorrect) => "IFF M5 failed".to_string(),
        _ if t.mode3 != 0 => format!("IFF 3/A {}", squawk(t.mode3)),
        _ if age <= FORGET_MS => "IFF no reply".to_string(),
        _ => return None,
    };
    Some(if age > FRESH_MS {
        format!("{said} ({} s ago)", age / 1000)
    } else {
        said
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::Mode5;

    fn track(reply: InterrogationResponse, mode3: u32, at_ms: i64) -> Entity {
        Entity {
            transponder_codes: Some(TransponderCodes {
                mode3,
                mode5: Some(Mode5 {
                    mode5_interrogation_response: reply as i32,
                    ..Default::default()
                }),
                interrogated_time: Some(prost_types::Timestamp {
                    seconds: at_ms / 1000,
                    nanos: 0,
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// The table the browser checks too (`proto/testdata/iff_suggestions.json`), so both sides suggest alike.
    #[test]
    fn suggestions_follow_the_shared_table() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../proto/testdata/iff_suggestions.json"))
                .unwrap();
        let disposition = |s: &str| match s {
            "unknown" => Disposition::Unknown,
            "hostile" => Disposition::Hostile,
            "suspicious" => Disposition::Suspicious,
            "neutral" => Disposition::Neutral,
            "assumedFriendly" => Disposition::AssumedFriendly,
            "friendly" => Disposition::Friendly,
            "pending" => Disposition::Pending,
            other => panic!("{other}"),
        };
        let now = 10_000_000;
        for row in table["rows"].as_array().unwrap() {
            let mut e = match row["reply"].as_str() {
                Some(r) => track(
                    match r {
                        "correct" => InterrogationResponse::Correct,
                        "incorrect" => InterrogationResponse::Incorrect,
                        _ => InterrogationResponse::NoResponse,
                    },
                    0,
                    now - row["ageS"].as_i64().unwrap() * 1000,
                ),
                None => Entity::default(),
            };
            e.mil_view = Some(crate::pb::MilView {
                disposition: disposition(row["disposition"].as_str().unwrap()) as i32,
                ..Default::default()
            });
            let want = row["suggest"].as_str().map(disposition);
            assert_eq!(suggestion(&e, now), want, "{row}");
        }
    }

    #[test]
    fn an_emergency_comes_from_a_squawk_or_a_flag_and_an_operator_has_the_last_word() {
        use crate::pb::{Indicators, Override, Overrides};
        let now = 1_000_000;
        let civil = track(InterrogationResponse::NoResponse, 7700, now - 400_000);
        assert_eq!(
            emergency(&civil).map(|e| e.detail()).as_deref(),
            Some("squawking 7700: emergency"),
            "stale, it still stands"
        );
        let radio = track(InterrogationResponse::NoResponse, 7600, now);
        assert_eq!(
            emergency(&radio).map(|e| e.detail()).as_deref(),
            Some("squawking 7600: radio failure")
        );
        assert_eq!(
            emergency(&track(InterrogationResponse::NoResponse, 7000, now)),
            None
        );
        let decided = |on: bool, mut e: Entity| {
            e.indicators = Some(Indicators {
                emergency: on,
                ..Default::default()
            });
            e.overrides = Some(Overrides {
                overrides: vec![Override {
                    field_path: EMERGENCY_PATH.into(),
                    ..Default::default()
                }],
            });
            e
        };
        assert_eq!(
            emergency(&decided(false, civil.clone())),
            None,
            "ended by an operator"
        );
        let declared = decided(true, Entity::default());
        assert_eq!(
            emergency(&declared).map(|e| e.detail()).as_deref(),
            Some("emergency declared")
        );
    }

    #[test]
    fn a_reply_reads_as_it_ages() {
        let now = 1_000_000;
        let friend = track(InterrogationResponse::Correct, 0, now - 5_000);
        assert_eq!(iff_words(&friend, now).as_deref(), Some("IFF M5 valid"));
        assert!(friendly_reply(&friend, now));
        let old = track(InterrogationResponse::Correct, 0, now - 60_000);
        assert!(
            !friendly_reply(&old, now),
            "stale: no longer a friend's reply"
        );
        assert_eq!(
            iff_words(&old, now).as_deref(),
            Some("IFF M5 valid (60 s ago)")
        );
        let forgotten = track(InterrogationResponse::Correct, 0, now - 400_000);
        assert_eq!(iff_words(&forgotten, now), None);
        let civil = track(InterrogationResponse::NoResponse, 7000, now - 2_000);
        assert_eq!(iff_words(&civil, now).as_deref(), Some("IFF 3/A 7000"));
        let silent = track(InterrogationResponse::NoResponse, 0, now - 2_000);
        assert_eq!(iff_words(&silent, now).as_deref(), Some("IFF no reply"));
        assert_eq!(iff_words(&Entity::default(), now), None, "never asked");
    }
}
