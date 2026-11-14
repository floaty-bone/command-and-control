# Item 19 — Critical data: tiers, editions, trust: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

Every source belongs to a tier by how its data changes, and the tier decides how it is fetched, versioned, held,
checked and aged. Plan: [CRITICAL_DATA_PLAN.md](CRITICAL_DATA_PLAN.md). Weather stays switched off in the planner
during this item (the user, 2026-11-14).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Tiers: every source names its tier; each tier's rules in one place | ✅ | |
| 2 | Editions: signed terrain; routes say what they were planned on | ⬜ | |
| 3 | Verified where held | ⬜ | |
| 4 | Over time | ⬜ | |
| 5 | Readiness and carried data | ⬜ | |

**Step 1 done 2026-11-14.** `sources/tier.rs` holds the five tiers and their rules: `versioned()`, the limit
(`stale_after` for updated and cycled, `max_age` for perishable), `age_state()` / `is_current()`, and `base()`, the
source entity every reader fills in. The three file readers (`SourceFile`, `WeatherFile`, `TerrainFile`) take
`tier` (required: a file without it is refused, saying so), `stale_after` and `max_age`, refusing a limit on a tier
that doesn't age that way. Defaults: an updated source is out of date after 4 × `every`; a model is old
`available_after` + 2 × its run gap after its run time (GFS 16 h 30, HRRR 3 h 20, ECMWF 32 h); other perishable
sources after 30 min. All 21 shipped files carry their tier (METAR, TAF, PIREP `max_age = "2h"`; airfields
`stale_after = "30d"`). The source entity carries `tier`, `stale_after_s` and `max_age_s`, so the browser only
compares. The browser: a **Tier** line first in a source's inspector (`Perishable · old after 16 h 30`), its State
`Old` / `Out of date` in the warning colour past the limit, with the age of its newest data (a model's run, else its
last fetch), and the Layers menu's age in the warning colour.

*Design change:* the plan had a Sources inspector listing every source under five tier labels. No list of every
source exists outside the Layers menu, which groups by subject because that is how the operator picks what to draw;
the tier shows where a source is looked at instead (plan updated).

*Checked:* unit tests for every tier's defaults, limits and refusals, and that every shipped file loads with the tier
and limit the plan gives it; `cargo test -p c2-node --lib -- sources weather` (81 passed); `tsc -b`, oxlint,
`check:schema`. In a headless browser on a side mesh (gw-t fetching METAR, PIREP, SIGMETs and airfields, PIREP's
`max_age` set to 1 min): PIREP's age reads in the warning colour in the Layers menu after a minute and the others
don't; its inspector reads `Tier  Perishable · old after 1 min`, `State  Old · 1 min ago`; airfields read
`Updated · out of date after 30 d`.
