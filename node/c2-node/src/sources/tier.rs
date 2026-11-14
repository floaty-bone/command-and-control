//! The tiers data comes in, from static to perishable (CRITICAL_DATA_PLAN.md step 1), and each tier's rules in one
//! place: every source file names its tier, the tier sets how long its data stays good, and every other module (on
//! board, the store, the route check, the browser through the source entity) reads its answer from here.

use std::time::Duration;

use serde::Deserialize;

use crate::pb::SourceTier;

/// How a source's data changes, which decides how it is fetched, versioned, held and aged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// Changes over years (terrain): an edition, never out of date.
    Static,
    /// On a published schedule (airspace's 28-day cycle): an edition with an effective window.
    Cycled,
    /// Irregularly, days to weeks (obstacles): an edition per snapshot, out of date after `stale_after`.
    Updated,
    /// Minutes, each item with its own window (SIGMETs): items kept to their end.
    Event,
    /// Minutes to hours (forecasts, reports, radar): the last kept and aged, old after `max_age`.
    Perishable,
}

impl Tier {
    /// Whether its data comes as signed editions (step 2) rather than per item or per run.
    pub fn versioned(self) -> bool {
        matches!(self, Tier::Static | Tier::Cycled | Tier::Updated)
    }

    pub fn pb(self) -> SourceTier {
        match self {
            Tier::Static => SourceTier::Static,
            Tier::Cycled => SourceTier::Cycled,
            Tier::Updated => SourceTier::Updated,
            Tier::Event => SourceTier::Event,
            Tier::Perishable => SourceTier::Perishable,
        }
    }
}

/// What a source file says of its tier: the three keys every reader takes (`tier`, required; `stale_after` for
/// updated and cycled, how long after it was fetched an edition is out of date with nothing newer; `max_age` for
/// perishable, how old its newest run or observation may be). Each reader holds them as its own fields, since the
/// readers refuse unknown keys and serde can't flatten into those.
#[derive(Debug, Clone, Default)]
pub struct TierKeys {
    pub tier: Option<Tier>,
    pub stale_after: Option<String>,
    pub max_age: Option<String>,
}

/// A source's tier with its limit worked out: what the source entity carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    pub tier: Tier,
    /// Updated and cycled: out of date this long after it was fetched.
    pub stale_after: Option<Duration>,
    /// Perishable: old this long after its run or observation time.
    pub max_age: Option<Duration>,
}

/// How a source's newest data stands against its tier's limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgeState {
    Current,
    /// Past its limit: still used and shown, with its age, and said.
    Old,
}

/// The defaults a reader passes for what only it knows: a model's run spacing, a source's `every`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Defaults {
    /// How often it is fetched (`every`): an updated source is out of date after four of them.
    pub every: Option<Duration>,
    /// A model's: how long after its time a run is complete, and the gap between runs. Old after two runs past due.
    pub run: Option<(Duration, Duration)>,
}

/// A perishable source fetched every few minutes (radar, lightning, storm cells) is old after this.
pub const SHORT_MAX_AGE: Duration = Duration::from_secs(30 * 60);

impl TierKeys {
    /// The rules for a file, or why it is refused.
    pub fn rules(&self, d: Defaults) -> Result<Rules, String> {
        let tier = self.tier.ok_or_else(|| {
            "tier: required, one of \"static\", \"cycled\", \"updated\", \"event\", \"perishable\" \
             (CRITICAL_DATA_PLAN.md)"
                .to_string()
        })?;
        let read = |key: &str, v: &Option<String>| -> Result<Option<Duration>, String> {
            match v {
                None => Ok(None),
                Some(s) => match super::file::parse_every(s) {
                    Some(d) if d > Duration::ZERO => Ok(Some(d)),
                    _ => Err(format!("{key} {s:?}: a number then s, m, h or d")),
                },
            }
        };
        let stale_after = read("stale_after", &self.stale_after)?;
        let max_age = read("max_age", &self.max_age)?;
        if stale_after.is_some() && !matches!(tier, Tier::Updated | Tier::Cycled) {
            return Err("stale_after: only an updated or cycled source goes out of date by time".into());
        }
        if max_age.is_some() && !matches!(tier, Tier::Perishable | Tier::Event) {
            return Err("max_age: only a perishable source ages, or an event source's items with no end".into());
        }
        Ok(match tier {
            Tier::Static => Rules { tier, stale_after: None, max_age: None },
            // An item with no valid-to of its own lives this long (step 4); none: as long as other live items.
            Tier::Event => Rules { tier, stale_after: None, max_age },
            // A cycled edition is out of date past its effective_until (step 4); stale_after only if the file says.
            Tier::Cycled => Rules { tier, stale_after, max_age: None },
            Tier::Updated => Rules { tier, stale_after: stale_after.or(d.every.map(|e| e * 4)), max_age: None },
            Tier::Perishable => Rules {
                tier,
                stale_after: None,
                max_age: max_age.or(Some(match d.run {
                    Some((available_after, gap)) => available_after + gap * 2,
                    None => SHORT_MAX_AGE,
                })),
            },
        })
    }
}

impl Rules {
    /// How long its data stays good, if it ages at all. An event source's items each end at their own time.
    pub fn limit(&self) -> Option<Duration> {
        if self.tier == Tier::Event {
            return None;
        }
        self.stale_after.or(self.max_age)
    }

    /// The rules a source entity carries, as its publisher worked them out.
    pub fn of(s: &crate::pb::Source) -> Option<Rules> {
        let tier = match crate::pb::SourceTier::try_from(s.tier).ok()? {
            crate::pb::SourceTier::Static => Tier::Static,
            crate::pb::SourceTier::Cycled => Tier::Cycled,
            crate::pb::SourceTier::Updated => Tier::Updated,
            crate::pb::SourceTier::Event => Tier::Event,
            crate::pb::SourceTier::Perishable => Tier::Perishable,
            crate::pb::SourceTier::Unspecified => return None,
        };
        let secs = |s: u32| (s > 0).then(|| Duration::from_secs(u64::from(s)));
        Some(Rules { tier, stale_after: secs(s.stale_after_s), max_age: secs(s.max_age_s) })
    }

    /// When a live item fetched at `now_ms` stops being shown, if no fetch says otherwise (CRITICAL_DATA_PLAN.md step
    /// 4): an event at its valid-to, or past this source's `max_age` with none; a perishable item no sooner than its
    /// observation time and `max_age`; never sooner than `least_ms` from now, as any live item.
    pub fn item_until(&self, now_ms: i64, least_ms: i64, valid_to_ms: Option<i64>, observed_ms: Option<i64>) -> i64 {
        let floor = now_ms + least_ms;
        let age = self.max_age.map(|d| d.as_millis() as i64);
        match self.tier {
            Tier::Event => match valid_to_ms {
                // Kept to its end with no fetch since, and gone soon after it however recent the fetch.
                Some(to) => to.max(now_ms + 60_000),
                None => age.map_or(floor, |a| now_ms + a),
            },
            Tier::Perishable => match (age, observed_ms) {
                (Some(a), Some(t)) => floor.max(t + a),
                (Some(a), None) => floor.max(now_ms + a),
                _ => floor,
            },
            _ => valid_to_ms.map_or(floor, |to| to.min(floor).max(now_ms + 60_000)),
        }
    }

    /// Whether data made (fetched, run, observed) at `made_ms` is still within its tier's limit at `now_ms`. Data
    /// never made is not current; a tier without a limit is current once there is any.
    pub fn is_current(&self, made_ms: i64, now_ms: i64) -> bool {
        self.age_state(made_ms, now_ms) == AgeState::Current
    }

    pub fn age_state(&self, made_ms: i64, now_ms: i64) -> AgeState {
        if made_ms <= 0 {
            return AgeState::Old;
        }
        match self.limit() {
            Some(limit) if now_ms - made_ms > limit.as_millis() as i64 => AgeState::Old,
            _ => AgeState::Current,
        }
    }

    /// Onto the source entity.
    pub fn apply(&self, s: &mut crate::pb::Source) {
        s.tier = self.tier.pb() as i32;
        s.stale_after_s = self.stale_after.map_or(0, |d| d.as_secs() as u32);
        s.max_age_s = self.max_age.map_or(0, |d| d.as_secs() as u32);
    }
}

/// An empty source entity carrying a file's tier, the base its readers fill in (`..tier::base(f.rules())`).
pub fn base(rules: Result<Rules, String>) -> crate::pb::Source {
    let mut s = crate::pb::Source::default();
    if let Ok(r) = rules {
        r.apply(&mut s);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: Duration = Duration::from_secs(3600);

    fn keys(tier: Option<Tier>, stale_after: Option<&str>, max_age: Option<&str>) -> TierKeys {
        TierKeys { tier, stale_after: stale_after.map(Into::into), max_age: max_age.map(Into::into) }
    }

    #[test]
    fn a_file_without_a_tier_is_refused() {
        assert!(keys(None, None, None).rules(Defaults::default()).unwrap_err().contains("tier: required"));
    }

    #[test]
    fn each_tier_has_its_defaults() {
        let none = Defaults::default();
        let r = keys(Some(Tier::Static), None, None).rules(none).unwrap();
        assert_eq!((r.limit(), r.tier.versioned()), (None, true));
        let r = keys(Some(Tier::Event), None, None).rules(none).unwrap();
        assert_eq!((r.limit(), r.tier.versioned()), (None, false));
        let r = keys(Some(Tier::Cycled), None, None).rules(none).unwrap();
        assert_eq!((r.limit(), r.tier.versioned()), (None, true));
        // Updated: four fetches missed, unless the file says.
        let weekly = Defaults { every: Some(H * 24 * 7), run: None };
        assert_eq!(keys(Some(Tier::Updated), None, None).rules(weekly).unwrap().stale_after, Some(H * 24 * 28));
        assert_eq!(keys(Some(Tier::Updated), Some("30d"), None).rules(weekly).unwrap().stale_after, Some(H * 24 * 30));
        // Perishable: two runs past due for a model (GFS: 4 h 30 then every 6 h), 30 min for an observation.
        let gfs = Defaults { every: None, run: Some((Duration::from_secs(270 * 60), H * 6)) };
        assert_eq!(keys(Some(Tier::Perishable), None, None).rules(gfs).unwrap().max_age, Some(Duration::from_secs(16 * 3600 + 1800)));
        let hrrr = Defaults { every: None, run: Some((Duration::from_secs(80 * 60), H)) };
        assert_eq!(keys(Some(Tier::Perishable), None, None).rules(hrrr).unwrap().max_age, Some(Duration::from_secs(3 * 3600 + 1200)));
        assert_eq!(keys(Some(Tier::Perishable), None, None).rules(none).unwrap().max_age, Some(SHORT_MAX_AGE));
        assert_eq!(keys(Some(Tier::Perishable), None, Some("2h")).rules(none).unwrap().max_age, Some(H * 2));
    }

    #[test]
    fn a_limit_on_the_wrong_tier_is_refused() {
        let none = Defaults::default();
        assert!(keys(Some(Tier::Perishable), Some("1d"), None).rules(none).unwrap_err().contains("stale_after"));
        assert!(keys(Some(Tier::Static), Some("1d"), None).rules(none).unwrap_err().contains("stale_after"));
        assert!(keys(Some(Tier::Updated), None, Some("1h")).rules(none).unwrap_err().contains("max_age"));
        assert_eq!(keys(Some(Tier::Event), None, Some("1h")).rules(none).unwrap().max_age, Some(H), "an item with no end");
        assert!(keys(Some(Tier::Perishable), None, Some("2 hours")).rules(none).unwrap_err().contains("max_age"));
        assert!(keys(Some(Tier::Perishable), None, Some("0m")).rules(none).unwrap_err().contains("max_age"));
    }

    /// CRITICAL_DATA_PLAN.md step 4: an event kept to its end with the internet cut; a perishable item at least to
    /// its age.
    #[test]
    fn live_items_last_as_their_tier_says() {
        let none = Defaults::default();
        let (now, least) = (1_000_000, 15 * 60_000);
        let event = keys(Some(Tier::Event), None, None).rules(none).unwrap();
        // A SIGMET valid for four more hours lives four hours, not the fifteen minutes of a live item.
        assert_eq!(event.item_until(now, least, Some(now + 4 * 3_600_000), None), now + 4 * 3_600_000);
        assert_eq!(event.item_until(now, least, None, None), now + least);
        let event_age = keys(Some(Tier::Event), None, Some("1h")).rules(none).unwrap();
        assert_eq!(event_age.item_until(now, least, None, None), now + 3_600_000);
        assert_eq!(event_age.limit(), None, "events age item by item, not as a source");
        // A METAR observed an hour ago, kept two: another hour; one seen just now, two hours.
        let metar = keys(Some(Tier::Perishable), None, Some("2h")).rules(none).unwrap();
        assert_eq!(metar.item_until(now, least, None, Some(now - 3_600_000)), now + 3_600_000);
        assert_eq!(metar.item_until(now, least, None, Some(now)), now + 2 * 3_600_000);
        // Rules read back from the entity they were put on.
        let mut s = crate::pb::Source::default();
        metar.apply(&mut s);
        assert_eq!(Rules::of(&s), Some(metar));
    }

    #[test]
    fn data_ages_against_its_limit() {
        let r = keys(Some(Tier::Perishable), None, Some("2h")).rules(Defaults::default()).unwrap();
        let now = 100 * 3_600_000;
        assert_eq!(r.age_state(now - 3_600_000, now), AgeState::Current);
        assert_eq!(r.age_state(now - 2 * 3_600_000, now), AgeState::Current);
        assert_eq!(r.age_state(now - 2 * 3_600_000 - 1, now), AgeState::Old);
        assert!(!r.is_current(0, now), "nothing held is not current");
        let terrain = keys(Some(Tier::Static), None, None).rules(Defaults::default()).unwrap();
        assert!(terrain.is_current(1, now), "static data never goes out of date");
        let mut s = crate::pb::Source::default();
        r.apply(&mut s);
        assert_eq!((s.tier, s.stale_after_s, s.max_age_s), (SourceTier::Perishable as i32, 0, 7200));
    }
}
