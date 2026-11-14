# Adversary picture: tracks + disposition

Roadmap item 1 from [LATTICE_BENCHMARK.md](../../reference/LATTICE_BENCHMARK.md#9-suggested-roadmap), covering benchmark rows
**E3** (disposition), **E4** (tracks), **E20** (track quality / sensor hits) and **E9** (expiry / staleness).

**Goal:** the map shows not only our own fleet but what the fleet *sees*. Contacts the assets' sensors pick up become
tracks, everything is coloured by who it belongs to, and tracks fade and drop out once nothing is sensing them.

It's split into six steps. Each one ships something visible and leaves the app working.

---

## How Lattice models it (what we're copying)

| Lattice | Here |
| ------- | ---- |
| `milView.disposition`: `FRIENDLY`, `ASSUMED_FRIENDLY`, `NEUTRAL`, `SUSPICIOUS`, `HOSTILE`, `UNKNOWN`, `PENDING` | `Disposition` union with the same seven values |
| `TEMPLATE_ASSET` vs `TEMPLATE_TRACK` | `Asset` (ours, taskable) vs `Track` (detected, not under our control) |
| `ontology.platformType` (Person, Vehicle, UAV, Animal…) | `Track.platform` |
| `tracked.sensorHits`, `tracked.trackQualityWrapper` (0–15), `tracked.lastMeasurementTime` | `Track.hits`, `Track.quality`, `Track.lastSeen` |
| `relationships.trackedBy` | `Track.trackedBy` (asset IDs currently holding it) |
| `expiryTime` / `EVENT_TYPE_DELETED` | Stale after a few seconds unseen, then dropped |
| Operator override of `milView.disposition` | Classify buttons in the track's detail panel |

**Colour convention** (MIL-STD-2525 frame colours, tuned to the app's dark palette):

| Disposition | Colour | Token |
| ----------- | ------ | ----- |
| Friendly, Assumed friendly | Cyan `#64d2ff` | `--friendly` |
| Hostile | Red `#ff453a` | `--hostile` |
| Suspicious | Orange `#ff9f0a` | `--suspicious` |
| Neutral | Green `#30d158` | `--neutral` |
| Unknown, Pending | Yellow `#ffd60a` | `--unknown` |

Friendly is cyan rather than the UI accent blue, so our own units never get confused with buttons, the selection cage
or task stakes.

---

## Steps

### Step 1 — Disposition palette; assets coloured as friendly ✅

- A `Disposition` type and labels, shared by assets and (later) tracks.
- Colour tokens in CSS (`--friendly`, …) mirrored in `tokens.ts` for the 3D layers.
- Every asset carries `disposition: 'friendly'`. Its body, sensor ring and cone, and the Alpha-1 trajectory are drawn
  in the friendly colour instead of the status colour.
- Asset status (active / idle / alert) stays where it is read today: the dot in the asset list and the detail panel.
  Health on the map comes back properly in roadmap item 4.

*Done when:* the whole fleet draws in friendly cyan; nothing else changes.

### Step 2 — Contacts in the world, and sensing them into tracks ✅

- `data/contacts.ts`: a handful of simulated real-world objects moving around the Imlil area, each with a true
  disposition the operator doesn't know yet. For example: a pickup truck on the valley road (hostile), a group of
  hikers (neutral), a small drone (hostile), a mule train (neutral), a car loitering near the fleet (suspicious).
- `data/tracks.ts`: a pure `sense(world)` step run in `stepWorld`. Any contact inside an asset's `sensorRange`
  creates or refreshes a `Track` with position, heading, speed, `firstSeen`, `lastSeen`, `hits`, `trackedBy`, and
  `disposition: 'unknown'`. Sensing reveals platform type, not allegiance.
- Track IDs are stable per contact (`TRK-001`, …), so a contact that leaves and re-enters range picks its old track
  back up while it's still alive.

*Done when:* unit-level behaviour is in place and tracks exist in state. Not drawn yet.

*Verified* with a headless 15-minute run. 4 tracks open in the first 7 s and the pickup at 74 s when it reaches
DELTA-4. Tracks are lost as the moving assets drive away and re-acquired under the same name, mostly by DELTA-4,
which stands still. All stay `unknown`.

*Note for later:* untasked assets drive off in a straight line forever, so after a few minutes only DELTA-4 (and
whatever's been tasked to hold somewhere) is still sensing. That's the existing fleet behaviour, not part of this plan.

### Step 3 — Tracks on the map ✅

- Track markers in the screen-space overlay, visually distinct from asset cones: a **flat, unfilled symbol** whose
  frame shape follows disposition (diamond for hostile, square for neutral, quatrefoil-ish / circle for unknown), in
  the disposition colour, with a short heading tick. Assets stay 3D bodies, so friend versus everything else reads at
  a glance.
- Clicking a track selects it (shared selection with assets).

*Done when:* contacts the fleet is sensing appear on the map in yellow and move.

*Verified* in the browser. Unknown tracks draw as yellow quatrefoils with heading ticks, over the asset sensor rings.
Clicking one selects it (selection cage, camera flies to it). The other frames were checked by temporarily opening
tracks with their true disposition: hostile red diamond, suspicious orange diamond, neutral green square.
Selecting a track still shows the empty detail panel until step 4.

### Step 4 — Tracks panel and track details ✅

- A third icon-rail tab, **Tracks** (a reticle icon, between Assets and Tasks), whose badge counts the tracks some
  sensor holds right now. Its list shows name, platform · disposition and last-seen age, newest first, in a stable
  order so rows don't jump as sensors gain and lose contacts.
- The detail panel handles a selected track: disposition, platform, position, altitude (airborne only), heading and
  speed, first and last seen, sensor hits, and which assets hold it ("Lost" when none). Quality waits for step 6.
- Selecting a track flies the camera to it, same as assets.
- **Also fixed:** fly-to (for assets too) now orbits in on the selection at ~9 km, keeping the current bearing.
  It used to frame a point ~60 km north (Marrakech) from 180 km up, leaving the fleet a few pixels at the bottom.

*Verified* in the browser: tab and badge, list, selecting from the list (cage, details, camera framing), and asset
fly-to.

### Step 5 — Classify (operator override) ✅

- In a track's detail panel, a **Classify** segmented control: **Hostile · Suspicious · Unknown · Neutral ·
  Friendly**. Each segment is the MIL-STD frame itself in its colour (label on hover), so the control shows exactly
  the symbol it will put on the map.
- Classifying recolours and reshapes the track everywhere at once: map, list dot, panel. It's recorded
  (`classifiedAt`, shown as "Classified 3 s ago") and sensing never touches disposition, which is the same rule as a
  Lattice override beating the publisher.
- The frame-shape mapping moved to `data/disposition.ts`, shared by the map (Three.js) and the icon (SVG).

*Verified* in the browser: Unknown → Hostile → Neutral on one track. The change holds through later sensor sweeps,
and the control fits a narrow (≈200 px) panel.

### Step 6 — Ageing: quality, staleness, expiry ✅

- `quality` (0–15, Lattice's `trackQualityWrapper`) gains a point per tick held and loses one per tick unseen.
  Shown in the track panel as "12 / 15".
- **Stale** when unseen for more than 5 s: the map symbol fades and loses its heading tick, and the list row dims,
  with its age ("8 s ago") already in the row.
- **Dropped** when unseen for more than 30 s: removed from map and list (Lattice's expiry → `DELETED`). A contact that
  turns up again later opens a new track. A dropped selection reads as no selection, since track IDs are never reused.
- *Changed from the original plan:* no extra live-tracks count in the top or status bar. The Tracks rail badge
  already counts tracks held right now, and a second copy would just be noise.

*Verified* headless (stale at +5 s, dropped at +31 s, re-sensed contacts get new numbers) and in the browser
(faded symbol, dimmed row, selected track dropping to the empty panel).

---

**All six steps done.** Roadmap item 1 covers benchmark rows E3, E4, E9 and E20.

---

## Out of scope here (later roadmap items)

- Zones / geofences (roadmap item 2).
- Tasking against a track, e.g. "Investigate" (item 3).
- Health and alerts on the map (item 4).
- Correlating two sensors' views of the same contact into one track (item 5): in this simulation one contact is
  always one track.
