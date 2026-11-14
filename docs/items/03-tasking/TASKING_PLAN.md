# Tasking: a real vocabulary of orders

Roadmap item 3 from [LATTICE_BENCHMARK.md](../../reference/LATTICE_BENCHMARK.md#9-suggested-roadmap), covering benchmark rows
**T3** (per-asset catalog), **T4** (task types), **T5** (entity-targeted tasks), **T6** (task form), **T7** (cancel
with accept/reject), **T9** (failure with a reason), and on the way **T8** (operator-requested completion) and **T11**
(replaced tasks).

**Goal:** the operator can give each asset the orders it can actually carry out, such as go here, hold, circle this,
search that zone, investigate that track or come home. They can see each order run, stop it, and read a plain reason
when one fails or is refused. Nothing on the map drives off forever any more.

It's split into six steps. Each ships something visible and leaves the app working, same as the
[adversary picture](../01-adversary-picture/ADVERSARY_PICTURE_PLAN.md) and [zones](../02-zones/ZONES_PLAN.md).

---

## How Lattice models it (what we're copying)

| Lattice | Here |
| ------- | ---- |
| `taskCatalog.taskDefinitions[]` on the asset entity; the UI offers only those | `catalogFor(asset)`: the task types an asset's kind supports, and the only ones its New Task menu lists |
| Task `specification` (a typed protobuf `Any`, e.g. `Objective` with oneof `entity_id` / `lla`) | `spec`, a tagged union: `moveTo {point}`, `hold`, `returnToBase`, `orbit {center, radiusM}`, `search {zoneId}`, `investigate {trackId}` |
| Task Details panel, a form generated from the task's schema | `TASK_DEFS[type].target`, which says what the order needs (`point`, `zone`, `track` or nothing), and the UI asks for exactly that: a map pick or nothing at all |
| `STATUS_CREATED → SENT → WILCO → EXECUTING → DONE_OK / DONE_NOT_OK`, side state `REPLACED` | `created → sent → wilco → executing → done / failed`, plus `replaced`. Machine-receipt and ack stay folded into Sent |
| `TaskError {code: CANCELLED / REJECTED / TIMEOUT / FAILED, message}` | `error {code: 'cancelled' \| 'rejected' \| 'failed', message}` on a failed task. Timeouts are left out |
| Cancel: before sending it's immediate; after sending the agent **accepts** (DONE_NOT_OK + CANCELLED) or **rejects** (keeps going, reason attached) | Same: `cancelRequested`, answered by the asset on its next tick |
| `CompleteRequest`: the operator asks the agent to finish, and it ends DONE_OK | How a *continuous* order (hold, orbit, investigate) is stopped: it ends Complete, not Cancelled |
| Activity text on the entity (`status`: "RECONNAISSANCE", "RTB") | The asset's free-text `task` field goes; its activity is read off its task ("Orbiting", "Returning to base", "Standing by") |

## The catalog

| Task | Needs | Air | Ground | Ends when |
| ---- | ----- | :-: | :----: | --------- |
| **Move to** | a point | ✓ | ✓ | it arrives (within 200 m) |
| **Hold** | — | | ✓ | the operator stops it (continuous) |
| **Orbit** | a point (or a loiter zone's centre) | ✓ | | the operator stops it (continuous) |
| **Search** | a zone | ✓ | | it has flown the whole pattern |
| **Investigate** | a track | ✓ | ✓ (ground tracks only) | the operator stops it (continuous), or **fails** if the track is lost |
| **Return to base** | — | ✓ | ✓ | it's home |

An asset with no order doesn't drive off. A ground vehicle stops where it is, and an aircraft circles where it is
(it can't stop in the air). "Base" is one shared point inside AO, near the bottom of the valley.

---

## Steps

### Step 1 — Task model, catalog, and nothing drifts ✅

- `data/tasks.ts`: `TaskType`, the `spec` union, `TASK_DEFS` (label, target, continuous, which kinds), `catalogFor`,
  and the new statuses (`done`, `failed`, `replaced`) with `error`. Superseded tasks stay in history as **Replaced**
  instead of vanishing.
- Execution for **Move to**, **Hold** and **Return to base**, plus the untasked behaviour: ground stops and air circles
  in place. That fixes the known issue where untasked assets drift off and keep-in Cautions never clear.
- Assets lose the free-text `task` and read their activity from their task.
- The demo starts with real orders instead of fake labels, so the Tasks tab is populated on load and the fleet stays in
  view.
- Existing UI keeps working: New Task still means Move to.

*Done when:* a headless run shows no asset more than a few km from the AO after 20 minutes, and the Tasks tab shows the
seeded orders, with Replaced history when one is retasked.

*As built:* one shared `BASE` (31.04, −7.93) rather than a home per asset, so a seeded Return to base has somewhere to
go. Opening orders (`initialWorld`): ALPHA-1 and BRAVO-2 move to points in AO and then circle there, CHARLIE-3 drives
through NO-GO, DELTA-4 holds, ECHO-5 returns to base and FOXTROT-6 moves west. Idle aircraft circle 500 m round
where they were left (`orbitHeading` in `geo.ts`, which step 3 reuses).

*Verified:* in a 20-minute headless run no asset left AO at any tick. CHARLIE-3's NO-GO Warning was raised at 116 s
and cleared at 185 s, no zone alert was still active at the end, and all five tracks were still held. The idle
circle held 514 m throughout. In the browser the Tasks tab opened with six executing orders, and retasking DELTA-4
left TASK-004 as Replaced under the new TASK-007, with Activity going from "Holding" to "En route".

### Step 2 — The New Task menu ✅

- **New Task** opens a short menu of the selected asset's catalog, one row per type with an icon. The menu is driven by
  `TASK_DEFS`, so it's the schema-driven form: an order that needs a point goes into map pick mode with a hint naming
  the order ("Click where ALPHA-1 should go"), and one that needs nothing (Hold, Return to base) is sent at once.
- The asset panel shows the order's type, target and status, and the task list shows the type on each row.
- The objective stake and leg are labelled with the type ("TASK-007 · Return to base").

*Done when:* each asset's menu lists only its catalog, and Move to, Hold and Return to base can all be sent from it.

*As built:* the menu replaces the New Task button in the asset panel's footer (Cancel closes it), with a small
glyph per order (`TaskGlyph`). `TASK_DEFS` gained `ask`, which finishes the map hint. The asset panel shows Order,
Target and the task's status; task rows read "TASK-007 · Move to"; the map label is two lines, the order then its
handshake stage. A long order name such as "Return to base" truncates in a default-width task list.

*Verified:* in the browser, ALPHA-1's menu listed only Move to and Return to base, Move to showed "Click where
ALPHA-1 should go · Esc to cancel", and the click produced TASK-007 with Target and Remaining in the panel.

### Step 3 — Orbit ✅

- Air assets get **Orbit**: pick a point and it circles at a default radius (one per kind, no form). Clicking inside a
  loiter zone orbits that zone's centre, which is what loiter zones are for.
- On the map, an orbit is a ring on the terrain instead of a stake.
- The idle circling from step 1 uses the same steering.

*Done when:* an aircraft flies a steady circle round the picked point and the ring matches its path.

*As built:* `orbit {center, radiusM}` with one radius per kind (`ORBIT_RADIUS_M`, 800 m for air). Orbit is a
continuous order, so it runs until retasked until step 6 adds Stop. The ring is a terrain-sampled polyline like the
zone outlines, so it follows the relief and looks lumpy on steep ground. `zoneCenter` gives a circle's centre or a
polygon's vertex average for the loiter-zone click.

*Verified:* a headless 10-minute run held the aircraft at 814 m from a 800 m orbit throughout (min and max equal).
In the browser Orbit appeared only in the air asset's menu, and picking a point produced "TASK-007 · Orbit" with the
ring drawn and the aircraft on it. Clicking inside a loiter zone was not exercised in the browser.

### Step 4 — Investigate a track ✅

- **Investigate** targets a track rather than a point (T5). From the asset's menu, pick it on the map; from a track's
  panel, **Investigate** lists the capable assets nearest first.
- The asset closes to a stand-off distance and keeps the track in its sensor: ground vehicles stop at stand-off, and
  aircraft orbit the track as it moves.
- If the track is dropped, the order **fails** with "Lost TRK-004". Ground assets aren't offered airborne tracks.

*Done when:* an investigated track stays fresh while it's followed, and losing it fails the order with that reason.

*As built:* `investigate {trackId, trackName}`. From an asset's menu the operator clicks a track marker on the map
(a track that asset can't reach, such as an airborne one for a ground vehicle, is ignored and the order stays open).
From a track's panel an Investigate list shows every capable asset with its distance, nearest first. Ground vehicles
close to 250 m and stop; aircraft orbit the track at 800 m. The stake and dashed leg follow the track as it moves.
`failed` is now a real status with `error {code, message}`; it shows in the task list as "Failed: Lost TRK-001"
(amber dot). Step 6 still owns refusals and the final colours.

*Verified:* headless, a vehicle and an aircraft investigating a moving ground track kept it fresh for 400 s (never
more than a tick unseen), settling at 233 m and 805 m. Removing its contact made both orders fail with
"Lost TRK-001" once it was dropped. In the browser the track panel listed assets nearest first and sending ALPHA-1
produced an executing TASK-007 · Investigate.

### Step 5 — Search a zone ✅

- Air assets get **Search**: pick a zone, and the asset flies a lawnmower pattern across it, spaced by its sensor
  range, then completes. Progress shows as a percentage in the task's row and panel.
- On the map, the remaining legs of the pattern draw faintly over the zone.
- Tracks found on the way appear as they're sensed, which is the point of searching.

*Done when:* a search over AO completes, its progress climbs smoothly, and contacts inside AO turn into tracks along
the way.

*As built:* `search {zoneId, zoneName}`; the route is computed once when the order is given (`searchRoute`: east-west
legs one sensor range apart, clipped to the zone, alternating direction) and kept on the task with `routeIndex`,
`progress` and `routeLengthM`. From the asset's menu the operator clicks a zone on the map. Progress is 1 minus
remaining over total route length, shown as a percentage on the task row and in the asset panel. The remaining legs
draw as a faint dashed line following the terrain, from the asset forward.

*Verified:* headless, BRAVO-2 searching AO flew 4 legs (13.0 km) and completed after 219 s with progress never
falling. In the browser Search appeared only for air assets, the hint read "Click the zone BRAVO-2 should search",
and a click inside AO produced TASK-007 · Search at 2%. Note the seeded contacts are already tracked by the fleet's
sensors before any search starts, so "tracks appear along the way" only shows for a contact outside the sensors'
current reach; the sensing itself is unchanged.

### Step 6 — Stop, refusal, and failure reasons ✅

- **Stop** on a live order (in the asset panel and on its task row). A continuous order ends **Complete**. A finite one
  is **Cancelled**: at once if it hasn't been sent yet, otherwise the asset accepts or refuses on its next tick.
- Assets **refuse** orders they can't carry out, with a reason:
  - Low battery (below 25%): only Return to base is accepted ("Battery 23%: returning to base only").
  - A low-battery asset that's returning to base also refuses to be cancelled.
- Failed, cancelled and rejected tasks show their reason in the task list and asset panel, in the alert colours:
  rejected and failed in amber, cancelled in quiet grey.
- Scorecard updated.

*Done when:* Stop works for both kinds of order, ECHO-5 refuses a Move to with its reason, and every terminal state
reads clearly.

*As built:* `stopTask` in `data/tasks.ts`. `rejected` and `cancelled` join `failed` as terminal statuses with an
`error {code, message}`. A refused order is recorded as Rejected and never starts, so what the asset was doing
carries on. A refused cancel leaves the order running with a `note`. While a stop awaits the asset's answer the
status reads "Cancelling". Stop is on the asset panel beside Retask, and on the selected row of the task list (a
button on every row squeezed the order names out). With no live order, the asset panel keeps the last failed,
rejected or cancelled order and its reason until something replaces it.

*Verified:* headless, stopping Hold completed it at once; stopping an executing Move to cancelled it on the next
tick; stopping one not yet sent cancelled it immediately; ECHO-5 (battery 23%) rejected a Move to with "Battery 23%:
returning to base only" while its Return to base kept running, and refused to cancel that with "Cancel refused:
battery 23%, returning to base". In the browser the Move to showed as TASK-007 Rejected with the reason in amber,
and Stop sat beside Retask. Scorecard: ✅ 13 · 🟡 20 · ❌ 31.

---

## Added afterwards: Engage

Asked for after the six steps: **Engage** is Investigate against a track that isn't ours. It closes in tighter (a
ground vehicle to 120 m, an aircraft orbiting at 400 m), is continuous, fails with "Lost TRK-nnn" like Investigate, and
is never offered against a friendly or assumed-friendly track (`canEngage`). It's in an asset's menu (click a
track) and in a track's panel under its own Engage list. Verified headless: a vehicle and an aircraft settled at 116 m
and 419 m, and a friendly track was refused.

Not built, though mentioned: a loiter-when-battery-low behaviour, which would be a rule on the asset rather than an
order, and belongs with the health work.

---

## Out of scope for this item

Teams and sub-tasks (T12, T13), scheduled delivery and retries (T14, T15), the author trail (T17) and automation (T18).
Battery drain belongs to item 4, so battery stays a fixed number here and only feeds the refusal rule.
