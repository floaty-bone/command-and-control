# Node core: gateway and bridges

Phase 6 of [ARCHITECTURE.md §14](../ARCHITECTURE.md#14-from-todays-app-to-this). Builds on the secured three-node mesh
from [SECURITY_PLAN.md](./SECURITY_PLAN.md). The gateway is §3's third role: the group control centre, with long
history and the bridges to the outside (§8, §11).

**Goal:** a fourth node, `gw-1`, joins the demo mesh as a gateway. It keeps the group's history in Parquet files that
DuckDB can query, gives operators a track's trail on request, shows the live picture to TAK clients over Cursor-on-Target
and takes their positions and edits back, and mirrors the picture to and from a Lattice environment. Losing it loses
history and the bridges, never the picture (§5.2).

---

## Decisions

| Topic | Choice | Why |
| --- | --- | --- |
| Role | A third certificate role, `gateway`. It may publish its own entities (what its bridges bring in) and overrides; it can't give orders | §3. CoT and Lattice edits arrive as overrides (§11); tasking from outside is a later decision, not a side effect of a bridge |
| What it holds | Everything in its group: no `--scope-km` | §3 table |
| Writing history | The pure-Rust `arrow` + `parquet` crates, in `node/history/<node-id>/`: a small complete file per table every 10 s, merged into one file per table per hour once the hour is over | Embedding DuckDB means building its C++ amalgamation on every clean build (minutes, on Windows). Parquet is the storage contract; DuckDB is the reader. Small complete files mean a crash loses 10 s, not the hour |
| Reading history | In the node, the `parquet` crate with row-group statistics (time and id ranges) to skip what can't match. Outside it, the DuckDB CLI over `history/*/*.parquet` | Trails are one entity over one time range, which row-group pruning answers well. Anything heavier is an analyst's query, which DuckDB does best |
| What history records | Positions (sampled at most once per second per entity), disposition and override changes, task transitions, alerts. Orders, stops, corrections and acknowledgements also go to an **audit** table with who issued them | §8, and §10's audit log of every order and override |
| Reaching history | `QueryHistory` on the client API. A node that isn't a gateway forwards it over the mesh to a reachable gateway, the way orders reach an entity's home | The browser keeps talking only to its own node. No gateway reachable means "History unavailable", not an error |
| CoT out | TCP streaming on 8087 (TAK's default) plus optional UDP multicast SA on `239.2.3.1:6969`. Type from disposition and platform (`a-f-A-M-F-Q` for a friendly UAV, `a-h-G` for a hostile ground track…), `stale` from the entity's expiry | What ATAK, WinTAK and iTAK listen for, with no TAK server needed |
| CoT in | `quick-xml` with a 64 KiB event limit. A TAK user's own position becomes a friendly asset the gateway owns (`tak-<uid>`). A change to one of *our* entities' affiliation becomes a disposition override. Anything else is ignored and counted | §10 untrusted input. §11: ownership is respected, edits are overrides |
| Lattice adapter | REST, since that is what integrators get: `PUT /api/v1/entities` out, `POST /api/v1/entities/events` long-poll in, bearer token from `LATTICE_TOKEN`. Off unless `--lattice-url` is given | No Lattice environment is available here, so it is built and tested against a small mock that speaks the same endpoints |
| Loops | Every bridged entity carries its source in `provenance.integration_name` (`cot`, `lattice`). A bridge never sends back what it brought in | A picture mirrored both ways would otherwise echo forever |

**Workflow:** one commit per step, with the step marked ✅ here and an *As built* note, and `docs/PROGRESS.md`
updated.

---

## Steps

### Step 1 — A gateway joins the mesh ✅

- `gateway` is a role the CA can issue (`c2-node pki --node gw-1:gateway`). `mesh.rs`'s `permitted` lets it publish
  its own entities and overrides; orders from it are refused like an asset's.
- `ensure-node.mjs` starts a fourth node, `gw-1`, on 7073 with Zenoh on 7450, connected to ops-1, unscoped.
- The link popover lists it with its role. The **Running it** table in `PROGRESS.md` gains its row.

*Visible:* `npm run dev` brings up four nodes; the popover shows gw-1 as a gateway. Test: a gateway's override is
accepted, its order is refused with "Not permitted: gateway nodes can't give orders".

*As built:* `c2-node pki` issues `gateway` certificates. In `mesh.rs`, `permitted` takes corrections from operators
and gateways; zones and link settings stay operators' only, and orders are refused by the existing role check, so its
message names the gateway. `ensure-node.mjs` starts gw-1 (7073, Zenoh 7450, linked to ops-1, unscoped). The link
popover shows each peer's role from its certificate in muted text after its id, for every peer rather than the
gateway alone, so the rows stay alike. Test: `a_gateway_may_correct_but_not_give_orders`. Live: the four nodes came
up, each of the others saw gw-1 as a gateway, and `sim:smoke` passed four times with the sim running. *Seen once:*
in a first run, with the sim not yet started, a node exited with code 139 just as the smoke client connected to
ops-1, and nothing was logged. It didn't happen in the next four runs, and none of this step's code runs on a client
connecting, so it is noted here rather than chased; if it comes back, run the nodes one per terminal to see which
one dies. *Later (step 2):* the nodes vanished the same way once more, again with nothing logged, when started from
a shell command that then ended. Started as a task that stays attached, they ran through five smoke tests without a
fault. The likeliest cause is how they were launched in this testing, not the node.

### Step 2 — History in Parquet ✅

- `src/history.rs`: a recorder that follows the node's event stream and buffers rows per table (`positions`,
  `changes`, `tasks`, `alerts`, `audit`), flushing a row group every 10 s or 10 000 rows, and rolling to a new file
  each hour. A file is written under a temporary name and renamed when closed, so a reader never sees half a file.
- Only gateways record, and only with `--history <dir>` (the demo passes `../node/history`).
- `c2-node history --dir node/history/gw-1` prints each table's row count and time span.

*Visible:* after a minute of the demo, `duckdb -c "select entity_id, count(*) from 'node/history/gw-1/positions-*.parquet' group by 1"`
lists every asset and track. Test: rows written survive a restart and a crash mid-hour (the open file is lost, closed
ones aren't); position sampling keeps one row per second per entity.

*As built:* `src/history.rs`. **Changed from the plan:** rather than one open file per hour, which a crash would lose
whole, every 10 s each table's new rows go out as a small complete file (`positions-20261028T140510.parquet`), and
once an hour is over its small files are merged into `positions-20261028T14.parquet`. Every file is written as
`.part` and renamed, so readers never see half of one. A crash loses at most 10 s, and a `.part` it leaves is removed
on the next start. Tables and their columns:

- `positions`: time, entity_id, lat, lon, alt_m, heading_deg, speed_mps. Timed by the source's own stamp, so a late
  report lands where it belongs. At most one a second per entity.
- `changes`: an entity created, deleted, renamed or reclassified (name, template, disposition, owner). A republish
  that changes neither is not a row.
- `tasks`: a row when a task appears, changes status, or is asked to stop. Not on the status version, which the agent
  bumps with every progress report.
- `alerts`: each alert as raised, acknowledged and cleared.
- `audit`: orders, stops, corrections and acknowledgements, with `issued_by` (`ops-1/browser`), the subject, a
  readable detail (`hold TASK-023`, `mil_view.disposition = hostile`) and a `record_id` (`order:task-23`). An order
  is timed by when it was made and a correction by its stamp. The `record_id`s already written are read back at
  start, so a gateway that restarts and learns of the same orders again from its peers logs nothing twice.

Not as planned: **no signature in the audit**. An order's signed command is checked on the asset's node and isn't
kept, so the gateway, which sees the resulting task, has nothing to store; keeping the seal with the task is a later
change. Acknowledgements have no issuer, since the node doesn't record who acknowledged. Orders the simulator
registers itself show an empty `issued_by`.

`c2-node history --dir node/history/gw-1` lists rows, files and time span per table, from the files' footers. Nodes
take `--history <dir>` and record into `<dir>/<node-id>` only if their certificate says gateway. `npm run dev` passes
it to gw-1; `node/history/` is git-ignored. Tests: four in `history.rs` (sampling and a restart, the hourly merge and
a half-written file, the audit and its de-duplication, plus the existing summary). Live: four nodes and the sim, the
smoke test five times, then DuckDB over the folder: 11 entities at one position a second, every smoke order and
correction in the audit with `ops-1/smoke`, and no `record_id` twice across a restart. Query with
`read_parquet('audit-*.parquet', union_by_name = true)` if files from different versions of a table are mixed.

### Step 3 — Trails on the map ✅

- `QueryHistory { entity_id, since, until }` and its reply (positions, newest last, capped at 3 600) in `api.proto`.
- A gateway answers from its files plus its unflushed buffer. Any other node forwards to the nearest gateway it can
  reach, with a 3 s timeout.
- The browser asks when an asset or track is selected and draws the last 10 minutes as a thin line under its marker,
  in its disposition colour at low opacity, refreshing each minute. The panel gets one quiet line, "Trail · 10 min",
  or "History unavailable" when no gateway answers.

*Visible:* select FOXTROT-6 and its path through the valley appears. Stop gw-1 and the line goes, with the picture
untouched. Test: a query routed through ops-2 → ops-1 → gw-1 returns the same rows as one asked of gw-1 directly.

*As built:* `QueryHistory` and `HistoryReply { points: [TrailPoint { time_ms, position }], gateway }` in `api.proto`.
`Recorder::trail` reads the `positions` files, skipping every row group whose time or `entity_id` statistics can't
hold a match, adds the rows not yet written, and keeps the newest 3 600. A node that records answers itself
(`Node::local_history`). Any other node sends the query to a gateway that is up, a direct one first, through the
same signed-command path orders use (`Mesh::ask`, which `command` now also goes through), so it is checked,
deadline-bound and relayed like an order, and the gateway answers with a `HistoryReply` instead of an id. No
gateway up, or none answering, is "History unavailable". In the browser, `NodeClient.history()` and `useTrail`:
the gateway's last 10 minutes, asked again each minute, with the live positions seen since then appended so the
line always meets the marker. The map draws it as a 1.5 px hairline in the entity's colour at 55% opacity, lifted
8 m off the ground for vehicles and ground contacts and at altitude for what flies, with depth testing off like the
other lines. The asset and track panels get one row, "Trail · Last 10 min", or "Unavailable" in the quiet tone.
`sim:smoke` gained step 7, a trail of at least five ordered points through ops-1, skipped when no gateway answers,
and a `skip()` helper so skipped steps keep the numbering. Tests: `a_trail_comes_from_the_files_and_from_what_is_not_yet_written`
and `a_trail_asked_through_a_relay_comes_from_the_gateway` (ops-2 → ops-1 → gw-1 equals gw-1 directly; with gw-1
gone, "History unavailable" and the picture intact). Live: `sim:smoke` passed with 58 points of ALPHA-1's trail
from gw-1 via ops-1.

*Checked in a browser* (headless Chrome driven by puppeteer, software WebGL): with gw-1 up, FOXTROT-6's panel read
"Trail · Last 10 min" and a faint line followed the ground behind it; with gw-1 stopped, the row read "Unavailable"
and the line was gone, while the other three nodes carried on. ALPHA-1's trail is its orbit laps at its altitude.
At the fly-to range a 500 m orbit is about 17 px across, under the selection marker, so it shows only once zoomed
in; a trail that goes somewhere is visible at once.

*Found by the browser check and fixed:*
- A failed question of any kind showed "Unavailable" for a full minute, a dropped browser connection included.
  Now only the node's "History unavailable" means that; anything else keeps what is shown and asks again in 5 s.
- A failed gateway query is now logged on the asking node with the gateway and the reason
  (`history query failed`). The client still hears only "History unavailable".

*Seen once, not reproduced:* gw-1, started on its own before the other three (which were then started, killed and
started again), was up for every node and answered its own clients, but ops-1's queries to it came back at once
with no reply, as if its command key weren't routed. Restarting gw-1 cured it. Replays with real processes, abrupt
kills and the same order all worked, as does the new test
`a_node_can_still_be_asked_after_the_peer_it_dials_restarts`. If it happens again, the new log line says which
gateway and why.

*The node exits from steps 1 and 2, explained:* `ensure-node.mjs` exits when any node does, and a test harness that
ends a task ends its whole process tree, so one node stopping took all four with it. And `cargo build` can't
replace `c2-node.exe` while a node runs from it, so the launcher exits with code 1 if a node is already running from
`target/`. Neither is a fault in the node.

### Step 4 — Cursor-on-Target out ✅

- `src/cot.rs`: entity → CoT event (`uid`, `type`, `time`, `start`, `stale`, `point` with HAE, `detail/contact`
  callsign, `track` course and speed). Assets and tracks only; zones as CoT shapes are left for later.
- The gateway serves `--cot-tcp 8087`: every connected client gets the live picture at once, then changes. With
  `--cot-multicast` it also sends SA every 5 s.
- `examples/tak_listen.rs` prints what a TAK client would receive.

*Visible:* WinTAK or ATAK pointed at `127.0.0.1:8087` (or on the same network) shows our assets and tracks with the
right affiliation symbols, moving. Test: the type table (friendly air, hostile ground, unknown, pending); a deleted
entity goes out with an immediate `stale`.

*As built:* `src/cot.rs`. `cot_type` maps disposition to the affiliation letter (friendly `f`, assumed friendly `a`,
hostile `h`, suspicious `s`, neutral `n`, pending `p`, unknown `u`), the environment to the dimension (from the
platform when unset: UAV air, vessel surface, the rest ground), and adds a function where the platform names one:
`-M-F-Q` for a drone, `-E-V` for a car or vehicle, `-U-C-I` for a person. So the demo's UAVs are `a-f-A-M-F-Q`, its
vehicles `a-f-G-E-V`, an unidentified walker `a-u-G-U-C-I`. Each event has `time` now, `start` the source's own stamp,
`stale` the entity's expiry (a minute on, if it has none; now, if it's gone), the point's HAE with unknown error
(`9999999.0`, as TAK writes it), the callsign from the name, and course and speed. Names are XML-escaped. Anything
whose provenance says `cot` isn't sent, ready for step 5's loop rule. `cot::serve` takes `--cot-tcp`: each client
gets the whole picture, then every entity change, and the whole picture again if it falls behind; what it sends is
read and set aside until step 5. `--cot-multicast` sends the picture to `239.2.3.1:6969`, one datagram per entity,
every 5 s. Both flags are refused with a warning on a node that isn't a gateway. `npm run dev` gives gw-1
`--cot-tcp 8087`. `examples/tak_listen.rs` prints one line per event. Tests: four in `cot.rs` (the type table, an
event's fields, a deleted entity stale at once, escaping and the loop rule) and `tests/cot.rs`, a TCP client that gets
the picture, a move and a delete. Live: `tak_listen` against the demo listed the six assets and three tracks with
the types above. Not checked against a real TAK client, since none is installed here.

*The silent node exit, reproduced:* while checking this step, ops-1 died with an access violation (exit 139,
nothing logged) in 3 of 10 runs of the four nodes and the sim, each time 1–3 s after asset-1 joined and the sim
began publishing. It is always ops-1, the node the other three dial, and no CoT code runs there. *Found and fixed
afterwards:* a data race in Zenoh's TLS link (`zenoh-link-tls`), now patched in `node/vendor`; see **Known issues**
in `PROGRESS.md`. It was also the exit seen in steps 1 and 2.

### Step 5 — Cursor-on-Target in ✅

- The same TCP connection reads CoT from the client. A client's own SA (`a-f-G-U-C` with its uid) becomes a
  friendly asset `tak-<uid>` owned by the gateway, expiring 2 minutes after the event's `stale`. A CoT event for one
  of our uids with a different affiliation becomes a disposition override, audited with the client's callsign.
- Malformed, oversized and unknown events are dropped and counted; the count shows in the popover row like
  `rejected` does.
- `examples/tak_client.rs` connects, reports a moving position and marks a track hostile.

*Visible:* a TAK user appears on our map as a friendly marker labelled with their callsign, and their "hostile" mark
turns our track red for every operator. Test: an edit can't change anything but disposition; an event over 64 KiB is
dropped unread; our own entities sent back by the client don't echo.

*As built:* `src/cot.rs`. A `Framer` cuts the client's stream at each `</event>`; one that runs past 64 KiB is
reported once and skipped to its end without being held. `parse` reads it with `quick-xml` and takes it only if it
is UTF-8 with an `event` root, a uid (≤128 chars) and type (≤64) with no control characters, and a point on the
Earth. `take` then decides, with no I/O: a `t-x-…` ping is nothing; a uid we hold becomes a disposition override if
its affiliation letter differs (joker and faker read as hostile) and nothing if it matches, which is the echo rule;
an unknown uid of type `a-f-G-U-C…` is a TAK user, published as asset `tak-<uid>` (person, friendly, land, named by
callsign, expiring two minutes past its own `stale`) under owner `gw-1/cot`; anything else is dropped, as is an edit
of a TAK user's own asset. The override is applied as the gateway's, with provenance `gw-1/cot:<callsign>`, the
callsign being the client's own from its last position report (its address until then), so the audit names the TAK
user; the mesh already took corrections from gateways. The loop rule now matches any `<node>/cot` provenance.
Drops are counted in `Node::bridge_rejected`, carried in the gateway's presence (`NodePresence.bridge_rejected`) and
`PeerEvent`, and shown on the gateway's row of the link popover as "2 TAK dropped". In the browser an asset whose
provenance is `…/cot` has `source: 'TAK'`: "TAK user" in place of its kind, a Source row instead of battery and
activity, Datalink as its only health component, no sensor or field of view, and no orders, so no right-click menu
and it is never offered to investigate or engage. `examples/tak_client.rs` walks VIPER in a circle and marks the
first track that is neither friendly nor hostile. Tests: four more in `cot.rs` (an ATAK report read, and broken ones
refused; a TAK user becomes an asset; an edit changes disposition only and an echo nothing; the framer) and
`tests/cot.rs`, a client that reports itself, reclassifies a track from a wrong place under a wrong name, sends it
back unchanged and an oversized event, and keeps going. Live: with the demo and `tak_client`, VIPER appeared in the
Assets list and on the map, TRK-001 turned hostile in the browser on ops-1, and two malformed events showed as
"2 TAK dropped" on gw-1's row. Not checked against a real TAK client, since none is installed here.

### Step 6 — The Lattice adapter

- `src/lattice.rs`: with `--lattice-url` and `LATTICE_TOKEN`, the gateway publishes our assets and tracks (fields map
  one to one: our components are Lattice's) and follows Lattice's entity events with a stored session token, so a
  restart resumes instead of re-reading the world. Lattice entities become gateway-owned tracks; overrides go both ways.
- `examples/lattice_mock.rs` serves the two endpoints in memory with a few moving entities of its own.
- `ARCHITECTURE.md` §14 marks phase 6 done; `PROGRESS.md`'s **Now** line moves to phase 7.

*Visible:* with the mock running, its entities appear on our map labelled "Lattice", and ours are listed by the
mock. Test: round trip against the mock; a duplicate snapshot after a cold restart doesn't duplicate anything; a
`401` stops the adapter with one log line, not a retry storm.
