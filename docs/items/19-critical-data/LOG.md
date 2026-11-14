# Item 19 — Critical data: tiers, editions, trust: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

Every source belongs to a tier by how its data changes, and the tier decides how it is fetched, versioned, held,
checked and aged. Plan: [CRITICAL_DATA_PLAN.md](CRITICAL_DATA_PLAN.md). Weather stays switched off in the planner
during this item (the user, 2026-11-14).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Tiers: every source names its tier; each tier's rules in one place | ✅ | ccdb2ab |
| 2 | Editions: signed terrain; routes say what they were planned on | ✅ | 94587eb |
| 3 | Verified where held | ✅ | afab948 |
| 4 | Over time | ✅ | cb099f1 |
| 5 | Readiness and carried data | ✅ | |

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

**Step 2 done 2026-11-14.** `editions.rs`: an `Edition` (version, revision, made time, vertical datum, licence, the
publisher's files, its 5° sheets, its maker) is signed whole by its maker's key; each sheet is an object
(`application/x-c2-edition-sheet`) listing its parts by hash, so one signature vouches for every byte. A certificate
carries rights beyond its role (`NodeCertificate.rights`); `c2-node pki --node gw-1:gateway:data` issues `data`, and
a certificate with other rights than asked for is issued again. `ensure-node.mjs` gives it to gw-1, `testMesh.ts` to
a gateway or any node with `--sources` or `--terrain-store`. The node keeps its identity (`Node::identity`) to sign
with. The terrain source signs a new revision whenever squares are added (restored across a restart), its inputs each
raw GLO-30 file with its MD5 (worked out once, kept in `md5.txt`; it equals the S3 ETag); without the right it
publishes no squares and says why. The mesh checks every edition a peer's record carries (certificate from the CA,
the group, not expired, not revoked, the `data` right, the signature over exactly its bytes, the maker named):
one that fails, or terrain squares with no edition, refuses the record whole, keeping what was held, and raises
`Edition refused` on the source until a good one comes. A planned route records `data_used` (terrain's version,
revision and signer). The browser: the source inspector's **Edition** line (`GLO-30 · EGM96 v1  r17 · signed
ops-m`) and the Route section's `Data` line.

*Differences from the plan* (recorded in it): no GLO-30 release name exists to quote, so the version is
`GLO-30 · EGM96 v1` and the inputs' MD5s pin the files; the check sits at the mesh's door; without the right the
refusal is said on the source; `sim:editions` is a Rust test on an in-process mesh.

*Checked:* unit tests for signing, refusals (no right, revoked, another CA or group, bytes changed, another maker
named), revisions, sheets, and rights issued and taken away; `tests/editions.rs` on a three-node mesh: gw's edition
taken, a drone's refused and said, terrain squares with no edition refused, gw's own edition with its revision
changed after signing refused, each time keeping revision 1, then revision 3 taken and the alert cleared, and what a
route records (`editions::used`). `check:terrain` passes both halves, with a new check that its terrain came signed:
`GLO-30 · EGM96 v1 r5 by ops-c: 1 sheets, 12 squares (12 served), 4 DEM files`. `sim:mask` passes (6 checks) on
signed terrain, its asset node holding the store node's edition r6 with 96 squares and no alert. In a headless
browser on that mesh, the terrain source's inspector shows the Edition line. *Not seen in a browser:* the Route
section's Data line. No route could be planned on that mesh, its assets being high in the Atlas (an open issue,
recorded); the line is covered by the schema round trip and `editions::used`.

*Fixed along the way:* `check:terrain` on a node of its own failed at once with "404 for 0/0/0": a source starts
10 s after its node (the lease's settle, since item 14), and the check took the first 404 as final. It now waits up
to a minute for the source.

**Step 3 done 2026-11-14.** `scrub.rs` and `Node::local_object`: the first read after start of a terrain square or an
edition's sheet from the node's own store hashes it against its id; a pass (2 minutes after start, then daily, at
`C2_SCRUB_MBPS`, 4 MB/s) hashes every object pinned for a versioned source again, and a terrain store's raw GLO-30
files against the MD5 kept when an edition first named them. A failure is dropped (kept pinned), counted against its
source, raised as `Held data failed its check` (`ops: Terrain square N31.00 W8.00 failed its check; fetched again`),
fetched again from any holder, and the alert cleared once a good copy is held; a raw file is removed for the store to
download again. Every terrain reader now takes only the squares the edition in force's sheets name
(`editions::named_tiles`), which also closes a gap from step 2 (a genuine edition attached to squares of a node's
own). Sheets are pinned on board ahead of squares. `HeldSource.verified_time` and `failed` carry the tally.

*Checked:* `tests/verify.rs` on two nodes: of a source listing two squares, only the one its edition's sheet names is
used, the sheet fetched from the other node by its hash; bad bytes planted under a square's id before its first read
are never given out, said, fetched again and kept good, the alert cleared; held and read since, then spoiled in the
database, a pass finds it (1 checked, 1 failed), fetches it again, and counts it against `src-terrain`; a clean pass
finds nothing; with the other node gone, a spoiled square is dropped, not held, and stays said. A unit test for the
store: a raw file named with its MD5 (RFC 1321's "abc"), found when it changes, removed so it is downloaded again.
`cargo test -p c2-node --lib` (258), the mesh, editions, verify, identity and persistence tests; `check:terrain` and
`sim:mask` pass again on edition-filtered readers.

**Step 4 done 2026-11-14.** Over time, each tier as its rule says. `editions::in_force` / `next`: the newest edition in
effect that a node holds whole over its reach is in force, else the one before; the on-board pass chooses it per source
(`onboard::choose`), pins the in-force and next editions' sheets and parts, and reports both with the next's loading
percent on `HeldSource`. Readers take the squares from the in-force edition's sheets (`named_tiles`). The terrain
publisher keeps the edition before beside a new one not yet in effect or of another version;
`C2_EDITION_EFFECTIVE_IN_S` delays one, for tests. `tier::Rules::item_until`: an event lives to its valid-to however
long since the last fetch (an event file may give `max_age` for items with no end); a perishable report at least to its
observation time plus `max_age`. `onboard::say_old`: data past its tier's limit (and a cycled edition past its end) is
said once per node as a Caution alert, cleared when current. The source's inspector gains a **Next** line per node
loading an edition; its Edition line reads `GLO-30 · EGM96 v1 r17 / signed ops-m`.

*Checked:* unit tests: the next edition held but unused before its time, switched at it, kept from force while not
whole here, none in force before any takes effect, a cycled edition's end; an event kept four hours to its valid-to
(not 15 minutes), an item with no end at the event source's `max_age`, METARs to their observation time plus two hours.
Mesh tests: an edition effective 4 s later is unused before and switched in at its time; GFS 14 h old said once
(`ops: GFS 14 h old`), not again on the next look, cleared on a new run, static terrain never. `sim:mask` passes again;
on its mesh asset-m reports its edition in force following the publisher's revisions as squares grew (r1, r3, r4),
held whole (65 / 65), verified by the first pass (`C2_SCRUB_S=60`) with 0 failed. In a headless browser on that mesh:
the terrain inspector's Edition line and a Next line, the next edition's progress coming from a node entity a test
client published (`GLO-30 · EGM96 v2 r1 · loading 40% · asset-z`), since no second version of terrain exists.

**Step 5 done 2026-11-14; item 19 done.** The asset inspector's On board section reads by tier (`HeldSource.tier`), a
versioned source's line saying how much of the reach is held and when it was last checked. An asset whose node holds
less than all of its reach of a versioned source has a problem, `Data  Terrain heights 82% of reach held`, derived by
every node from that node's `HeldData`. `c2-node data export` / `data import` (`data.rs`) carry the signed editions,
sheets and parts over an area on a file, checked on import as if from the network and refused whole if anything fails.
`--no-internet` refuses every outside fetch at the one place they are made (`sources::http::fetch`).

*Checked:* `sim:offline` (6 checks): asset-o holds 57 of 57 of BRAVO-2's reach from `GLO-30 · EGM96 v1 r4`; the
Atlas exported from its running database (1 source, 10 objects, 36.6 MB); the file with one byte changed refused
whole ("an object no edition names"), nothing of it kept; imported into lone's database; lone, started with
`--no-internet` and no peers, reads the same ground as asset-o at 100 points, every one held; lone's METAR source
says "No internet: this node was started with --no-internet". A store unit test: the short-reach problem at 41 of 50
(`Terrain heights 82% of reach held`), not for a model run filling in, gone when all held. A unit test for the area.
In a headless browser on that mesh: BRAVO-2's On board section reads `Static  Terrain 100%  ✓ 1 min`. The first
layout put the edition in the line and it overflowed; the edition is in the line's tooltip and the source's inspector.

*Found along the way:* the routes refused in step 2 are explained: the demo's BRAVO-2 is a quadcopter (ceiling
2,500 m) placed at 5,300 m in the Atlas, and GOLF-7 a helicopter (3,000 m) at 4,600 m. The open issue is rewritten
to say so. Windows' Delivery Optimization holds port 7680, so a test mesh can't listen there.

**Fixed 2026-11-14: sources other than terrain were taken unsigned** (found in the data strategy,
`items/18-mesh-data/DATA_STRATEGY.md` 4.3). Only a record carrying editions was checked, so any node of the group, a
captured or hijacked drone among them, could publish weather or hazards (calm wind over a storm) and be believed, or
claim a source's fetcher lease. Now every source's record is taken only from a node whose certificate carries the
right for it (`Mesh::unauthorised_source`, before the edition check); refused ones raise a Warning *Source refused*
on the source and keep what was held. Rights per source: `data` still covers every source, `data/<source id>` one
(`pki::may_publish`, `c2-node pki --node wx-1:gateway:data/wx-gfs`), so a weather fetcher's key can't sign terrain:
an edition needs the right for the source it names, and is taken only inside that source's own record (mesh and
`.c2data` import). The mesh keeps each peer's rights from its certificate beside its role. Checked: new tests (a
drone's weather refused and said; a `data/wx-gfs` fetcher's weather taken and the alert cleared; the same fetcher's
self-signed terrain refused; a good terrain edition inside another source refused; scoped rights in `pki` and
`editions`); all 358 c2-node tests; `sim:sources` on a test mesh: every source arrives from its gateway as before
(one check fails on an expiry expectation older than this, ISSUES.md). The dev stack and every test mesh already give
`data` to each node with `--sources` or `--terrain-store`, so nothing else changes for them.
