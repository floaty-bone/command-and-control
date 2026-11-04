//! Who a thing is beyond its name (IDENTITY_PLAN.md): what its transponder answered an interrogator, and what follows
//! from that. The codes are the publisher's; everything here is derived by whoever reads them, the same in every
//! client (the browser's `data/identity.ts` keeps the same rules).

use crate::pb::{Entity, InterrogationResponse, TransponderCodes};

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
