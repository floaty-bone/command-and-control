# Zones: control areas and breach alerts

Roadmap item 2 from [LATTICE_BENCHMARK.md](../../reference/LATTICE_BENCHMARK.md#9-suggested-roadmap), covering benchmark rows
**E7** (geo-entities), **E8** (control areas), and the alert half of **E12** (advisory / caution / warning).

**Goal:** the operator can draw areas on the map that mean something — where our assets may and may not go, and what
ground we're watching — and the app says so the moment something crosses one, instead of the operator having to spot
it.

It's split into six steps. Each one ships something visible and leaves the app working, same as the
[adversary picture](../01-adversary-picture/ADVERSARY_PICTURE_PLAN.md).

---

## How Lattice models it (what we're copying)

| Lattice | Here |
| ------- | ---- |
| `TEMPLATE_GEO` entity with `noExpiry` | `Zone`, which persists until deleted |
| `geoShape.polygon` (rings, ≥ 4 points, closed) and `geoShape.ellipse` (a circle when the axes are equal) | `shape: { polygon: LatLon[] } \| { circle: { center, radiusM } }`. Lines, points, ellipsoids and holes are out of scope |
| `geoDetails.type = GEO_TYPE_CONTROL_AREA` + `controlArea.type` (`KEEP_IN_ZONE`, `KEEP_OUT_ZONE`, `LOITER_ZONE`, `DITCH_ZONE`) | `kind: 'keepIn' \| 'keepOut' \| 'loiter'`. Ditch zones are skipped: nothing here ditches |
| `geoDetails.type = GEO_TYPE_ENGAGEMENT_ZONE` / `HAZARD` (ground being watched for threats) | `kind: 'watch'`: no constraint on our assets; alerts when a non-friendly track enters |
| `geoDetails.visualDetails` {fillColor, lineColor} | Colour and dash come from the kind, not chosen per zone (one consistent legend) |
| `health.activeAlerts[]` {alertCode, description, level `ADVISORY`/`CAUTION`/`WARNING`, activatedTime, conditions}, listed only while active | `Alert`, active while its condition holds, cleared automatically when it stops |
| Filter predicate `COMPARATOR_WITHIN` + `boundedShapeType` (polygon) | `contains(zone, lat, lon)`, used by the alert engine |

---

## Alert rules

What counts as crossing a zone depends on its kind. Everything here is pure (`data/zones.ts`, `data/alerts.ts`), run
once per tick in `stepWorld` after sensing.

| Zone kind | Fires when | Level | Example message |
| --------- | ---------- | ----- | --------------- |
| **Keep-out** | A friendly asset is inside | Warning | "BRAVO-2 inside keep-out IMLIL" |
| **Keep-in** | A friendly asset is outside | Caution | "ALPHA-1 left keep-in AO NORTH" |
| **Watch** | A track is inside: hostile or suspicious | Warning | "TRK-005 (hostile) entered watch zone ROAD" |
| | unknown or pending | Caution | |
| | neutral | Advisory | |
| **Loiter** | Never: it's a place, not a rule (it becomes a task target in roadmap item 3) | — | — |

- **One alert per (zone, subject) pair**, raised on the tick the condition starts and **cleared** on the tick it stops.
  A lingering breach doesn't re-alert every second.
- A track's alert **re-levels** if the track is reclassified while inside (unknown → hostile escalates to Warning).
- A track that's **dropped** clears its alerts. Stale tracks keep theirs (their last known position is still inside).
- Operators can **acknowledge** an active alert: it stops counting toward the badge but stays listed until it clears,
  as in an aircraft's caution/warning panel.

---

## Steps

### Step 1 — Zone model, seeded zones, drawn on the map ✅

- `data/zones.ts`: the `Zone` type ({id, name, kind, shape}), `contains(zone, lat, lon)` (ray-cast for polygons in
  the same flat-earth frame as `geo.ts`, distance for circles), `areaKm2(zone)`, and `outline(zone)` (the edge
  densified to ~40 m, for drawing).
- Three **seeded zones** round Imlil, so the demo has something on screen before anyone draws:
  - **AO** — a keep-in polygon around the fleet's start, which the moving assets will drive out of.
  - **VILLAGE** — a keep-out circle that one of the tasks or patrols would cross.
  - **ROAD** — a watch polygon over the hostile pickup's route.
- Drawn as **Cesium ground-clamped polygons and outlines** (they follow the terrain rather than float), with a faint
  fill, an outline styled by kind (see the visual language below), and a name label at the centroid.
- Zones sit **under** assets and tracks in both draw order and visual weight: context, not subject.

*Done when:* three zones are visible on the terrain, each kind distinguishable at a glance.

*As built:* outlines are **not** ground-clamped polylines: those never drew with this terrain provider plus vertical
exaggeration. Instead each outline is sampled every ~40 m and lifted 8 m off the terrain, re-sampled every 5 s and
rebuilt only if the ground moved more than 5 m. Gaps where terrain hasn't streamed in take the nearest sample's
height. Depth testing is off, like the trajectory, so outlines read through ridges. Fills *are* ground-clamped
polygons, created only once Cesium's terrain-height table has loaded (entities added before then were never picked
up). Labels hang at each zone's northernmost point.

*Verified* in the browser: AO (solid) drapes over the ridges, ROAD (dotted) lies over the pickup's route, and NO-GO
(dashed, faint fill) has CHARLIE-3 inside it about two minutes in, matching the placement run (ALPHA-1 clips it at
26–34 s, CHARLIE-3 at 116–185 s; assets leave AO at 39, 60, 156, 329 and 381 s). While terrain is still streaming,
outlines can show brief spikes until the next re-sample.

### Step 2 — Containment and the alert engine (headless) ✅

- `data/alerts.ts`: `Alert` {id, level, zoneId, subjectId, message, raisedAt, clearedAt, acknowledged} and a pure
  `evaluate(alerts, zones, assets, tracks, time)` implementing the rules above: raise, re-level, clear.
- `World` gains `zones` and `alerts`, with cleared alerts kept as history (capped at the last ~50).
- Verified headless like tracks were: run 15 simulated minutes and print the alert timeline.

*Done when:* the expected alerts raise and clear on schedule in the headless run. Nothing new is drawn yet.

*Verified* headless over 15 simulated minutes, with 11 alerts:

```
t=26  RAISE   WARNING "ALPHA-1 inside keep-out NO-GO"          → CLEAR t=34 (8 s)
t=39  RAISE   CAUTION "BRAVO-2 left keep-in AO"
t=51  RAISE   CAUTION "ALPHA-1 left keep-in AO"
t=74  RAISE   CAUTION "TRK-005 (unknown) in watch zone ROAD"   ← operator acknowledges
t=80  RELEVEL caution→warning, ack=false "TRK-005 (hostile)…"  ← after classifying it hostile at t=79
t=116 RAISE   WARNING "CHARLIE-3 inside keep-out NO-GO"        → CLEAR t=185 (69 s)
t=144 CLEAR   TRK-005 (left ROAD)
t=156 / 321 / 329  FOXTROT-6, CHARLIE-3, ECHO-5 left keep-in AO
t=395… later tracks of the car and the pickup pass through ROAD, raising and clearing Cautions
```

*Consequence:* untasked assets drive off forever, so their keep-in Cautions never clear. That's the fleet-drift issue
(see PROGRESS.md), now made visible rather than caused here.

### Step 3 — Alerts in the UI ✅

*As built (differences from the bullets below):*
- **List order is stable:** active alerts by level, then **oldest first**; acknowledging doesn't move a row. The
  first version sorted newest-first, and in testing a new alert pushed the rows down between look and click, so an
  Ack landed on the wrong alert.
- **Rows** show the subject over a short rule ("Left AO", "Inside NO-GO", "Unknown in ROAD"); the full wording with
  the zone's kind is in the hover title. Unacknowledged alerts get a filled dot and an **Ack** button; acknowledged
  ones a ring dot and their age.
- **No pulse** for a Warning zone: the globe renders on demand, and a pulse would redraw all of it (AO and
  supersampling included) every frame. An alerting zone gets its alert's colour and a heavier line instead.
- Top bar badge reads "N Alerts" with a level-coloured dot, and opens the Alerts tab.

*Verified* in the browser: badges in both places coloured by the worst level (amber, then red once CHARLIE-3 entered
NO-GO), Ack and Ack all, selecting an alert flying to its subject, and AO / ROAD amber and NO-GO red on the map.

*Original plan:*

- An **Alerts** rail tab whose badge shows the count of unacknowledged active alerts, coloured by the highest level.
  Its list shows a level dot, the message and the age, active first, then recent cleared ones dimmed.
- Selecting an alert selects its **subject** (asset or track) and flies there, so "what's wrong" is one click from
  "where".
- **Acknowledge** on each active alert, plus **Acknowledge all** in the list header.
- **Map:** a zone with an active alert draws its outline in that alert's colour, with a slow pulse for a Warning.
- **Top bar:** the existing badge row gets an alert badge (e.g. "1 Warning") next to "N Tasks", visible from any tab.

*Done when:* the seeded scenario raises visible alerts that clear on their own, and acknowledging quiets the badge.

### Step 4 — Zones tab and zone details ✅

*As built:* a **Zones** rail tab (dashed-polygon icon, between Tracks and Alerts) lists each zone with a small glyph
in its line style (alert-coloured while alerting), its kind, and how many things are inside. The detail panel has a
Name field (Enter or blur commits, Esc reverts), Kind as a 2×2 grid (four labels don't fit one row of a narrow
panel), shape, area, what's inside and its active alerts (both clickable), and **Delete Zone**. Delete takes a second
press on a red button, with a sentence saying what happens. A selected zone draws heavier with a stronger fill.
Clicking ground with no marker nearby selects the smallest zone under the cursor. Edits re-run the alert rules
immediately (`withZones`) instead of waiting for the next tick.

*Verified* in the browser: list and counts, selecting from the list (fly-to fits the zone), rename NO-GO → VILLAGE,
re-type it to Watch (label, line style and list all update), two-step delete, and clicking inside AO selecting AO.

- A **Zones** rail tab: a list showing each zone's kind glyph, name, kind, and count of things inside.
- **Selecting a zone** (from the list, or by clicking inside it on the map where no marker is closer) highlights it
  and flies to fit it.
- The detail panel for a zone shows name (editable inline), kind (segmented control: Keep-in · Keep-out · Watch ·
  Loiter), shape and area, what's inside it right now (assets and tracks, each clickable), its active alerts, and
  **Delete**.
- Changing the kind re-evaluates alerts immediately.

*Done when:* every zone can be inspected, renamed, re-typed and deleted.

### Step 5 — Drawing new zones ✅

*As built:* as planned, plus Backspace to undo a corner (or move a circle's centre), a centre dot for circles, and
the draft **draped over the terrain** like a finished zone. Straight 3D chords between corners at different heights
made edges look crossed when they weren't (or the reverse), so the operator saw one shape and the crossing check
judged another. Testing also exposed a pick error that affected every ground click while terrain refines; fixed in
`map/groundPick.ts` (see [general/LOG.md](../general/LOG.md)).

- **New Zone** at the foot of the Zones list enters drawing mode, using the same modal pattern as tasking (map
  cursor changes, hint bar, Esc cancels):
  - **Polygon:** click to drop vertices, with a live rubber-band edge to the cursor. Click the first vertex, or press
    Enter, to close (3+ vertices).
  - **Circle:** click the centre, move to size it (radius shown live in the hint), click to set.
  - A two-option segmented control (Polygon · Circle) in the hint bar picks the shape. Polygon is the default.
- On close, the zone is created as **Keep-out** with the next free name (ZONE-01…), selected, and its detail panel
  opens for naming and re-typing. Draw first, configure after.
- Self-intersecting polygons are refused with a hint ("Edges can't cross").

*Done when:* an operator can draw both shapes, and the new zones alert like the seeded ones.

### Step 6 — Persistence and polish ✅

*As built:* zones are saved to `localStorage` on every change and loaded at start (`lib/zoneStore.ts`). Stored
zones are validated and anything malformed is dropped; unreadable storage falls back to the seeds. While choosing a
task objective, the hint bar warns live — "Inside keep-out NO-GO" / "Outside keep-in AO" · click to send anyway —
without blocking. *Verified:* a deleted zone stays deleted across reloads, corrupted storage falls back to the seeds,
and the guard's three states (inside keep-out, outside keep-in, clear) show as the cursor moves.

- Zones persist in `localStorage` (wrapped in try/catch, falling back to the seeds), so they survive a reload, the
  way Lattice's `noExpiry` geo-entities outlive any one session. Alerts don't persist: they're re-derived on the
  first tick.
- **Tasking guard:** picking a task objective inside a keep-out zone (or outside every keep-in zone) shows a warning
  in the hint bar before the order is sent. It doesn't block, since the operator may mean it.
- Update the benchmark scorecard.

---

## Visual language (decisions; say if you want different)

Zones must not compete with the disposition colours, which already own red, orange, yellow, green and cyan on this
map. So **zones are neutral by default and only take colour when they alert**:

| Kind | Outline | Fill |
| ---- | ------- | ---- |
| Keep-out | White, **dashed** | White 6%, plus a diagonal hatch if Cesium's stripe material reads cleanly; otherwise flat |
| Keep-in | White, solid | None (it's usually large; a fill would grey out the whole AO) |
| Watch | White, **dotted** | White 4% |
| Loiter | White, long dash | White 4% |
| Any zone with an active alert | The alert's colour: Warning red, Caution amber, Advisory white | Fill in the alert colour at 10% |

Alert levels follow aviation CAS convention: **Warning red, Caution amber, Advisory white**. Red is shared with
hostile, but alerts are text-led (badge, list) and a zone isn't a symbol, so they don't collide in practice.

---

## Out of scope (later)

- **Editing vertices** of an existing zone. Delete and redraw for now.
- **Altitude floors / ceilings** (extruded zones, Lattice `heightM`) and **schedules** (Lattice cron windows,
  `ZONE_TEMP_ENABLED`).
- **Route planning around** keep-out zones, and loiter zones as task targets: roadmap item 3 (task types).
- **Per-asset assignment** of zones (e.g. keep-in only for ALPHA-1). Every zone applies to the whole fleet.
- Zones shared between operators. That needs a backend; this app is single-user and local.
