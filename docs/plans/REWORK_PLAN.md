# Rework: steps that were built quickly

Written 2026-11-01, after the user pointed out that recent steps were designed on the fly and that it shows,
with orders for later as the example: the plan promised "at 14:30", and what was built is a menu of offsets up
to an hour. From now on every step gets a full design in its plan, reviewed before any code (see the
`plan-every-step-thoroughly` rule). This file does two things: it audits the recent steps, and it designs the
first piece of rework in full. Every other piece listed here gets a design of its own, reviewed, before it is
built.

---

## 1. Audit of the recent steps

Each step is checked against its own plan, against the code, and against what an operator actually needs.
**Solid** means it does what its plan said and holds up to use. **Partial** means it works, but part of the plan
was dropped or a real need is unmet. **Cut short** means the step was reduced to a stub and recorded as done.

### Item 8 — Missions

| Step | Verdict | What is missing, with the evidence |
| ---- | ------- | ---------------------------------- |
| 1 Orders wait for the link | Partial | The plan said resend "with backoff"; it resends every 2 s whatever the silence (`node.rs`, `spawn_delivery`). Found later, while verifying section 2: an order whose answer was lost was given twice (fixed there). |
| 2 Audit trail | Partial | The plan said "the asset panel's activity **and a selected task** show it" and "the Tasks table can be **filtered** by status, asset and who". Built: selecting a task selects its asset (`TaskPanel.tsx` `onSelect`); there is no view of one order's history. The asset's Activity is closed by default, merges all its orders, and gives only relative times ("2 min ago"), never the time something happened. Free-text search replaces the filters. An audit trail you can't read entry by entry, with times, isn't one yet. |
| 3 Teams | Solid | — |
| 4 Orders to a team | Solid | Moved into the node in item 9 step 1, verified again there. |
| 5 Orders for later | **Cut short** | The plan said "at 14:30", "in 10 min", an end time, and "changed or stopped before they start". Built (`WhenTool.tsx`): starts of now or in 1, 2, 5, 15, 30 or 60 minutes; runs of 5 to 60 minutes; changes limited to Start Now and Delay 5 min (`menus.ts`), done by stopping the order and giving a new one (a new number, and "Cancelled before it started" in the old one's history). No time of day, no date, nothing past an hour, no exact end, no absolute time shown anywhere. The node already takes any timestamp: the gap is entirely the operator's side. |
| 6 Rules | Partial | Its only response is "the nearest asset that can investigates": the operator can't name an asset or a team. Item 9 step 1 deferred "a rule whose response is a team" to item 9 step 5, and step 5 never did it: it was dropped without a word. What a rule has already fired for is kept in memory, so a restart sends an asset again for a track already inside (recorded, never fixed). |

### Item 9 — The agent

| Step | Verdict | What is missing, with the evidence |
| ---- | ------- | ---------------------------------- |
| 1 The node judges orders | Solid | Except the rule-to-a-team piece above. |
| 2 Looking only | Solid | Never run against a Claude model (no key on this machine): open, not rushed. |
| 3 Orders, approved | **Cut short** | The plan: the plan approved as a whole, **drawn faintly on the map until decided**, and "Reject, **with a word of why**". Built: approval change by change, nothing on the map, and the panel's Reject sends no reason (`useAgent.ts` `decide` has no note; the API and the agent take one). An operator approves "Draw a keep-out zone NO-GO: a 300 m circle round 31.0552, -7.9302" without seeing where that is. |
| 4 Outcomes over time | Partial | Works and was verified end to end. Missing: nothing keeps a long job's conversation within the model's context (a local model has 16K), and a job resumed by a different model than the one that started it is untested. |
| 5 Mission command | **Designed on the fly** | Decisions that were the user's were made in code: *On its own* gives orders with no limits at all; limits can only come from a plan the model writes, though the plan said "the operator can change them" (they can't, except by asking for a new plan); outside names cut to 40 characters, which also shortens real names; the "track named as an instruction" scenario was run once by hand, not made a check. |

### Item 7 — Workspace, and the zone draft

| Step | Verdict | What is missing |
| ---- | ------- | --------------- |
| 1 Tables for Tasks and Alerts | Solid | — |
| 2 Tables everywhere, sorting | Solid | — |
| 6 Inspector as a property grid | Partial | The layout persisting across reloads, half the step's "done when", is not done (recorded). |
| Zone draft (ZONE_DRAFT_PLAN) | Solid | Planned in six steps, each verified. |

Steps 4 and 5 of item 7 aren't started, which is not the same as rushed.

### The order of the rework

1. **Orders for later, properly** (item 8 step 5). Designed in full below. ✅
2. **The agent's proposals on the map, and Reject with a reason** (item 9 step 3).
3. **Mission command's open decisions** (item 9 step 5): limits the operator edits directly; whether *On its own*
   needs limits; the injection scenario as a check; how names from outside are bounded.
4. **An order's own history** (item 8 step 2): an order inspector with every entry, who and when, at its time.
5. **Rules that name who responds, and remember across a restart** (item 8 step 6).
6. **A long job's context** (item 9 step 4).
7. Small: delivery backoff (item 8 step 1); the layout persisting (item 7 step 6).

Each gets its design here, reviewed, before it is built. Then item 9 step 6, designed the same way.

---

## 2. Orders for later, properly

### What the operator needs

An operator plans against the clock: "Hawk searches AO at 06:00", "BRAVO-2 holds over the road until 18:30",
"in 2 h 15 min, send ALPHA-1 home". They need to:

1. **Say when an order starts**: now; after any duration; at a time of day; at a date and time, days ahead.
2. **Say when it ends**: when done; after any duration; at a time of day or a date and time.
3. **See when**, as times, not only countdowns: everywhere a scheduled order appears, its start (and end) as a
   time, with the countdown beside it.
4. **Change when**, exactly, before it starts: move it to 06:30, not "delay 5 min" over and over. The order keeps
   its number and its history says who moved it, from when to when.
5. Do all of it fast, from the keyboard, in the place they give orders.

### Time: what clock, which zone

- **The clock is the node's.** Times are entered and shown against the node's clock, which the browser already
  follows (`useNodePicture`, `time`); the node starts the order by its own clock. The browser never uses its own
  `Date.now()` for scheduling.
- **Times are shown and typed in local time, with UTC beside them** (decided below): `14:30 (1330Z)`. A typed time
  is local unless written with a `Z`. The same everywhere in this design: the field, the label, the Tasks table,
  the inspector, the map prompt.

### The time field

One small parser, shared by every place that takes a time (`data/when.ts`, replacing the offsets in
`data/tasks.ts`). A **start** field reads:

| Typed | Means |
| ----- | ----- |
| empty, `now` | now |
| `15`, `15m`, `+15` | in 15 minutes |
| `1h30`, `1h 30m`, `90m`, `+1:30` | in 1 h 30 min |
| `14:30`, `1430` | the next 14:30: today if it is still ahead, otherwise tomorrow |
| `0630Z`, `06:30Z` | 06:30 UTC, next occurrence (accepted whichever zone is shown) |
| `tomorrow 06:00`, `tue 06:00` | that day, that time |
| `2 nov 06:00`, `11-02 06:00`, `2026-11-02 06:00` | that date and time |

An **end** field reads the same, plus `done` (or empty) for "until done". A duration there (`45m`) counts from the
start; a time is an end time.

Every field shows, live, as you type, what it understood, in full: "Sun 2 Nov 06:00 · in 15 h 12 min", or why it
can't take it: "That's in the past", "Ends before it starts", "More than 7 days ahead". Nothing is applied until it
reads right. The limits: a start must be at least 10 s ahead (closer is "now"), and at most 7 days ahead; an end
must be after the start.

### Where it is set: the When popover

The clock tool in the Orders header (asset and team panels) stays where it is and keeps working the same way:
lit while set, taken by the next order, then back to Now. What it opens changes, from a menu of offsets to a small
popover, in the panels' look (11px, hairlines, no shadow beyond the menu's own):

```
 Start  [ 14:30                ]   Sun 2 Nov 14:30 · in 1 h 12 min
        Now  +5m  +15m  +1h
 End    [ done                 ]   When done
        Done  15m  1h  2h
                                         Clear   Set
```

- The start field has the focus when it opens. Enter sets and closes; Esc closes without changing; Tab moves to
  the end field. The quick buttons fill the field (`+15m` adds to what is there), they don't set anything by
  themselves.
- *Clear* sets it back to Now and until done.
- The tool's label says what is set, short: `14:30`, `14:30–16:00`, `In 15 min`, `Tue 06:00`.
- The map's prompt while placing an order says it too: "Search: pick a zone · Starts 14:30".

### Where it is shown

- **Tasks table, Scheduled group** (soonest first, as now): the Status column reads `Starts 14:30` (with the day
  if not today: `Tue 06:00`), the Left column the countdown (`1:12:05`, then seconds under a minute).
- **The asset's or team's Order section**, for a scheduled order: a *Starts* row (time and countdown) and, if set,
  an *Ends* row; both edit in place (below). For a running order with an end: *Ends* with its time.
- **The map**: an asset with an order for later shows the clock glyph beside its label, and its hover card says
  "Search AO at 14:30". (No route is drawn for an order that hasn't started.)
- **History**: "Scheduled for 14:30 by ops-1/browser", "Moved to 15:00 by ops-2/browser", "Started at its time".

### Changing when

- **In place, on the node.** A new request, `RescheduleTask { task_id, start_time, complete_before }`, changes
  the times of an order that hasn't started. The node that owns it (the asset's, or the operator's while it holds
  it for an asset node out of reach) moves the start, keeps the number, bumps the version so every node hears it,
  and logs `RESCHEDULED` with who, the old and the new time. Refused if it has started ("It has started: stop it
  or give a new order"), if the new start is past or more than 7 days ahead, or if the end is before the start.
- **A team's order** moves as one: the request names the team order (`parent_task_id`), and every share that
  hasn't started moves together.
- **From the operator's side:** the *Starts* and *Ends* rows edit in place with the same field; the right-click
  menu on a scheduled order keeps *Start Now* and *Stop* and replaces *Delay 5 min* with *Change time…*, which
  opens the When popover on that order. *Start Now* becomes a reschedule to now, not a stop and a new order.
- Stop and give again is gone from the browser.

### The agent

- `give_order` takes `start_at` and `end_at`, exact times written `2026-11-02T06:00Z`, beside the minutes it takes
  now; the agent's prompt carries the current time; its readout of a scheduled order says when ("Search AO at
  06:00Z, in 15 h 12 min").
- A `reschedule_order` tool, put to the operator like any change.

### What it doesn't do

- Repeats ("every day at 06:00"), a calendar, or a mission timeline you drag orders along: a timeline is a view
  of its own, for item 7 or later.
- Times in an asset's local zone: one zone for the whole display.
- Orders that wait for an event instead of a time ("when HAWK is back, …"): that is the agent's `wait_for`.

### How it is checked

- **Node tests** (`tasks.rs`, `api.rs`, `mesh.rs`): a reschedule in place keeps the id and number, bumps the
  version and logs who, old and new; refused once started, in the past, too far ahead, or ending before it starts;
  a team order's shares move together; an order held by an operator's node is rescheduled there and arrives at
  the asset node with its new time after the cut heals.
- **The parser**, `npm run check:when` (new, as `check:schema` is): every row of the table above, today and
  tomorrow either side of midnight, the zone chosen, durations, refusals.
- **In headless Chrome against a test mesh**: an order set to start at a time of day three minutes ahead shows
  `Starts hh:mm` and its countdown in the Tasks table and the panel; moved to two minutes ahead in place (same
  number, history says moved); started when due; one set to end at a time ends then; one set for tomorrow 06:00
  shows the day; typed nonsense and a past time are refused with the reason, and nothing changes.
- `npm run sim:team` with a team order scheduled at a time, moved, and both shares starting together.

### As built ✅

- **Node** (`tasks.rs`, `node.rs`): `RescheduleTask` moves an order that hasn't started (`Tasks::reschedule`): the
  number stays, the version goes up, the delivery deadline moves with the start, and the history gets
  `RESCHEDULED` with who and "From 2026-11-01T13:30Z, to 2026-11-01T14:00Z" (UTC, `utc_minute`, for any client to
  read in its own zone). Refused once started ("It has started: stop it or give a new order"), more than 7 days
  ahead (`MAX_AHEAD_MS`), or ending before it starts. A start of now starts it there and then, through the same
  code as the node's sweep. It goes to the node that holds the order, as a stop does; an order an operator's node
  holds for an asset node out of reach is moved there and arrives with its new time. `Node::reschedule` expands a
  team's order into its shares. A new order more than 7 days ahead is refused once, before any split.
- **Browser**: `data/when.ts` reads what is typed (the design's table: durations, times of day, days, dates, `Z`),
  says what it understood or why not, and shows times as `14:30 (1330Z)`, with the day when it isn't today.
  `WhenPopover` is the popover, used by the Orders header's clock tool, by the *Starts*/*Ends* rows, and by
  *Change Time…*. The asset's panel has a **Scheduled** section, which it lacked (an order for later appeared
  nowhere in its panel): each order with Start now and Stop, then *Starts* and *Ends* as times with the countdown,
  each a click from the popover. The team's panel shows its order for later the same way, moving every share.
  The Tasks table's Scheduled group reads `Starts 14:30 (1330Z)` with the countdown (days past 24 h); its menu
  has Start Now, Change Time… and Stop. The history reads "Moved · From 14:30 (1330Z), to 15:00 (1400Z)". An
  order held by an operator's node with its start ahead counts as scheduled. The agent panel shows the agent's
  UTC times the same way.
- **Agent**: `give_order` takes `start_at`/`end_at` (exact UTC) beside the minutes; `reschedule_order` moves an
  asset's, a team's or a numbered order for later (reversible, so a job's mode and limits apply as to orders); a
  scheduled order reads "starts 2026-11-02T06:00Z (in 15 h 12 min), ends …"; the briefing says the time.
- **Changed from the design:** the map shows no asset labels to put a clock beside, so the asset's hover card
  says what it will do next and when ("Hold at 15:11 (1411Z)").

**Found while verifying, and fixed:**

- **An order could be given twice** (item 8 step 1's delivery). An order sent straight to the asset's node
  carried no id of its own; when its answer was lost on a flapping link, the operator's node held it under a new
  id and resent it, and the asset's node, not knowing that id, took it as a second order (seen: TASK-012 and
  TASK-013 for one Hold). Now every order is named on the operator's node before it goes ("ops-1~<ms>", later than
  the last one even within a millisecond), so a resend is the same order. Mesh test: an order sent again under
  its name changes nothing.
- An order held for an asset node out of reach with its start ahead was counted both scheduled and running: two
  rows in the Tasks table, two Stops in its menu, and the asset's current order in its panel. Now it is only
  scheduled.
- *Change Time…* opened nothing: the menu's items are made before the menu opens, so it never knew where the menu
  was. The position is now kept as the menu opens.
- A move wasn't in the asset's Activity, which listed only how orders ended and stops; a person moving an order is
  a decision, and now reads "Hold · Moved · From 15:28 (1428Z), to 15:29 (1429Z) · ops-t".
- A move to the times it already had was recorded; now it changes nothing.

**Verified:** node tests (163: moving in place, keeping the number, who and when in UTC, refused once started,
too far ahead or ending before it starts, the same times changing nothing, UTC formatting; through a node, a
team's order moved as one and a share moved to now starting at once; on the mesh, moved from the operator's node
to the asset's, moved while held across a cut and arriving with its new time, and an order sent again under its
name not given twice); agent tests (15, with exact UTC times read with or without seconds or an offset, an
order at an exact time, and a team's order moved); `npm run check:when`, 50 checks over the design's table, both
sides of midnight, in local time and UTC, and the refusals. In headless Chrome against a test mesh (DELTA-4,
Hold): nonsense refused with "Not a time: try 14:30, 1h30, tomorrow 06:00" and Set disabled, a past time
refused, "tomorrow 06:00" read as "Mon 2 Nov 06:00 (0500Z) · in 14 h 35 min", 8 days ahead refused; set for
15:28, the tool lit "15:28", given, and back to Now; the panel's Scheduled section and the Tasks table read
"Starts 15:28 (1428Z)" with the countdown, one row; *Change Time…* from the row's menu opened on "15:28"; moved to
15:29, still TASK-008, one row; started 2.2 s after 15:29; Activity read the move in local time. On the final build,
against a fresh test mesh: `npm run sim:team` 8/8, its new first part moving the team's orbit for later from +5 min
to +20 s, keeping TASK-007 and TASK-008, both shares starting together 0.4 s after the new time, then the search
and orbit as before; `npm run sim:agent` 16/16, its orders now named on the operator's node.

### Decided with the user (2026-11-01)

1. **Times are local, with UTC beside them**: `14:30 (1330Z)`, `Tue 06:00 (0500Z)`. Typed times are local unless
   written with a `Z`.
2. **Up to 7 days ahead.**
3. **Start Now acts at once**, as before; a started order can be stopped like any other.
4. The rework goes in the order of section 1.
