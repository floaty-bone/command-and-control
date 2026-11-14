# Asset health: power, components, links and sensors

Roadmap item 4 from [LATTICE_BENCHMARK.md](../../reference/LATTICE_BENCHMARK.md#9-suggested-roadmap), covering benchmark rows
**E10** (online/offline), **E11** (component health), **E12** (asset-health alerts), **E13** (power and runtime),
**E15** (sensor list), **E16** (sensor field of view) and **P2** (data-link indicator).

**Goal:** the operator can tell at a glance which assets are fit to fly, which are running down, and which have gone
quiet, and is told when that changes. Nothing about an asset's health is a fixed number any more: battery drains,
links drop, sensors degrade, and the tasking rules from [item 3](../03-tasking/TASKING_PLAN.md) react to it.

It's split into six steps. Each ships something visible and leaves the app working, same as the
[adversary picture](../01-adversary-picture/ADVERSARY_PICTURE_PLAN.md), [zones](../02-zones/ZONES_PLAN.md) and [tasking](../03-tasking/TASKING_PLAN.md).

---

## How Lattice models it (what we're copying)

| Lattice | Here |
| ------- | ---- |
| `powerState.sourceIdToState[]` {percentRemaining, remainingRuntimeS}, which an asset publishes | `battery` as a real percentage that drains, and `runtimeS` worked out from the drain rate |
| `health.connectionStatus` `ONLINE` / `OFFLINE`, set by the platform: offline after 1 minute with no updates | `link: 'online' \| 'offline'`, an asset's last-heard time, and a 60 s timeout |
| `health.components[]` {id, name, health, messages[]} and the `healthStatus` roll-up (`HEALTHY`, `WARN`, `FAIL`, `OFFLINE`) | `components` (Battery, Datalink, Sensor, Mobility), each healthy / warn / fail with a message; `health` is the worst of them, or offline |
| `health.activeAlerts[]` {alertCode, description, level, activatedTime} | The same `Alert` list as zone breaches, with a `source` of zone or asset, so one tab and one badge cover both |
| `sensors[]` {sensorId, name, type, operationalState, fieldsOfView} | `sensors` per asset: kind, state (operational / degraded / off) and a field of view |
| Heartbeat-driven connection state in the UI | The top bar's "Live" badge counts the links that are down |

## What the simulation does

| Thing | Rule |
| ----- | ---- |
| **Battery** | Drains with time, by kind and by what the asset is doing: a full aircraft battery lasts 90 minutes of flight, a ground vehicle's 6 hours moving, and a vehicle holding still drains a third as fast. These are demo-scale, quick enough to watch. It never recharges here. |
| **Runtime** | Percent remaining over the current drain rate, shown as "1 h 20 min". |
| **Datalink** | An asset goes quiet for a while at a scheduled moment in the demo. Offline after 60 s of silence, back online on the first update after. While offline it shows where it was last heard and does not take orders. |
| **Sensor** | One sensor each, degrading at low battery, and off while the link is down. Range stays the existing `sensorRange`; step 5 gives it a shape. |
| **Health roll-up** | Offline if the link is down; otherwise the worst component: Fail if any fails, Warn if any warns, else Healthy. |

---

## Steps

### Step 1 — Battery that drains ✅

- `Asset.battery` becomes a real number that falls each tick at a rate set by kind and by activity, and `powerRuntimeS`
  works out how long is left at the current rate.
- The asset panel shows the percentage and the runtime ("Battery 76% · 4 h 10 min"), and the list row's value stays
  speed.
- The low-battery refusal from tasking now bites for real: an asset that drains below 25% starts refusing orders other
  than Return to base.
- Drain is demo-scale: an aircraft loses about 1% a minute and a moving vehicle under 0.3%, so a twenty-minute
  session moves the numbers without emptying the fleet.

*Done when:* a headless 20-minute run shows every battery falling at a plausible, kind-dependent rate, runtimes that
agree with it, and ECHO-5 (already at 23%) not recovering.

*As built:* `drainRate`, `runtimeS` and `formatRuntime` in `data/assets.ts`; `stepAssets` draws the battery down
each tick. Battery is a float, rounded wherever it's shown or quoted in a refusal. The asset panel reads
"Battery 76% · 4 h 10 min" (not yet seen on screen).

*Verified:* a 20-minute headless run took ALPHA-1 82 → 59.8% and BRAVO-2 64 → 41.8% (about 1.1% a minute), vehicles
by 1.9–2.6% and ECHO-5 23 → 20.6%, with runtimes of 54 and 38 minutes for the aircraft. The browser check did not
complete: the automation tab stopped answering screenshot calls (see the testing caveat in [general/LOG.md](../general/LOG.md)), so the
panel row is unconfirmed by eye. Type check and lint are clean.

### Step 2 — Components and the health roll-up ✅

- Each asset gets four components: Battery, Datalink, Sensor and Mobility, each healthy, warn or fail with a message
  ("Low: 24%").
- The asset panel gets a Health section listing them, and the status dot and the list row show the roll-up instead of
  the old active / idle / alert.
- Battery component: warn under 40%, fail under 15%. The rest stay healthy until steps 4 and 5 give them reasons not
  to.

*Done when:* an asset's roll-up follows its worst component, and a draining battery walks Healthy → Warn → Fail in the
panel.

*As built:* `data/health.ts` (`componentsOf`, `healthOf`). Battery warns under 40% and fails under 15%; the other
three components are listed and always healthy until steps 4 and 5. The list dot, list subtitle and panel header all
read the roll-up; the Health section sits under the asset's rows. `Asset.status` is no longer displayed.

*Verified:* type check and lint clean; not yet seen in the browser (the automation tab was unresponsive).

### Step 3 — Health alerts ✅

- Alerts gain a `source` of zone or asset, so the engine, the Alerts tab, the badge and the top bar all carry health
  alerts too. Zone alerts keep working unchanged.
- Rules: battery under 40% is an Advisory, under 25% a Caution (return to base only), under 15% (the component's
  fail line) a Warning; any failed component is a Warning.
- Clicking one selects the asset, as a zone alert does.

*Done when:* a draining battery raises an Advisory, then a Caution, then a Warning for the same asset in order, each
clearing when the condition does, and acknowledging works as it does for zones.

*As built:* `Alert.zoneId` is now `string | null`, null for an asset's health; matching across ticks uses one key
(`keyOf`). The rule text carries no live number ("Battery low", "Battery critical"), so one alert stays one alert as the
battery falls and the figure is read in the asset panel. Alerts of both sources share the tab, badge and top bar, and
selecting one selects the asset. Map zone highlighting skips health alerts.

*Verified:* headless, with BRAVO-2 started at 41%: Advisory at 54 s, Caution at 864 s, Warning at 1404 s, ECHO-5 held
a Caution from the first tick and its acknowledgement survived 2000 ticks, ids stayed unique. Not yet seen in the
browser.

### Step 4 — Online and offline ✅

- A link model: a scripted dropout in the demo (FOXTROT-6 goes quiet for two minutes shortly after the start), a 60 s
  timeout, and an online / offline state on every asset.
- An offline asset is drawn grey with its last-known position and a "Last heard 74 s ago" row, and its roll-up reads
  Offline. Its tracks are no longer held by it, so they age as usual.
- Orders sent to an offline asset are refused with "Link down", and its live order is left as it was.
- The top bar's "Live" badge shows how many links are down (P2).

*Done when:* the dropout shows as Offline in the list, panel and top bar, tracks it was holding go stale, and it comes
back by itself.

*As built:* `Asset.lastHeard` and `Asset.link` in `data/assets.ts`, with `LINK_TIMEOUT_S` (60 s) and a `DROPOUTS`
schedule — FOXTROT-6 silent from 90 s to 210 s, while its opening order still has it driving, so the freeze is
visible on the map rather than only in the panel. An asset that is sending nothing is left *entirely* alone:
`stepWorld` skips its task, its steering and its movement, and leaves it out of the sensor sweep, so its position,
battery and order all hold at the last report and the tracks it held age out. Offline is its own `Health`, taken by
`healthOf` before any component, with Datalink reading "No contact". The panel shows "Last heard" from the first
quiet tick — a minute before the formal timeout, which is when it is most worth knowing — and drops the battery
runtime, which would be a projection from a reading that stopped arriving. The map draws an offline asset in the
secondary grey (`OFFLINE_COLOR`), not a disposition colour: it is a statement about what we know, not about what the
thing is. Orders are refused by `refusal` with "Link down: no contact with the asset", ahead of the battery rule.
The top bar's Live badge becomes "1 link down" in amber, and a `caution` alert carries it into the same list as
zone breaches.

*Verified:* headless over 300 s — the position, battery and order froze at the t=89 report, the link went offline
at t=150 (61 s of silence), `linksDown` read 1, a Hold sent at t=160 came back rejected with the link reason while
the prior TASK-007 stayed executing, and at t=210 it came back by itself and resumed the same order. Seen in the
browser too: "Ground · Offline" with a grey dot and a dash for speed in the list, "Last heard 1 min ago" in amber,
Datalink "No contact", the battery without a runtime, "1 link down" in the top bar, the position frozen at the last
report, and the link coming back on its own. Two things are headless-only so far: the refused order's reason as it
reads in the panel, and the grey asset symbol on the map.

### Step 5 — Sensors and field of view ✅

- Each asset lists its sensors with type and state (Operational, Degraded, Off) in the asset panel.
- On the map, an aircraft's sensor is a cone of ground under it instead of a bare disc, and a ground vehicle's is a
  wedge in its heading, with a degraded sensor drawn dimmer.
- A sensor that is off or whose asset is offline holds no tracks.

*Done when:* the sensor shape matches what is actually sensed, and taking a link down visibly empties its cone's
tracks.

*As built:* `data/sensors.ts`. `sensorOf` works out each asset's one sensor from its state: an **EO/IR turret** on
aircraft that sees the disc of ground under it, a **forward camera** on vehicles that sees a 90° wedge ahead, a
**surface radar** on vessels that sees all round. It is Degraded below 25% battery (60% of its range) and Off once
the link times out. `covers` is the one test of what a sensor sees, and `sense` now uses it, so the map and the
track picture can't disagree. The 25% line is one constant, `LOW_BATTERY` in `data/assets.ts`, shared by the
tasking refusal, the Caution alert and the sensor. The asset panel gets a Sensors section ("EO/IR turret ·
Operational · 2.0 km", warn-tinted when degraded or off) and the Health section's Sensor row reads "Degraded: low
power" or "No data". On the map the selected asset's field of view is laid on the ground: an aircraft's disc sits
under it rather than at its altitude, and every shape is flattened by the camera's pitch so it lies on the terrain.
A degraded sensor is drawn fainter, and a quiet asset (`QUIET_S`, 2 s without an update, the same threshold as the
panel's "Last heard") draws no coverage at all, so its shape goes the moment its tracks start ageing.

*Verified:* headless over 400 s — no track was ever held by an asset whose field of view didn't cover it, 821
contact-ticks fell inside a vehicle's range but outside its wedge and were correctly not sensed, ECHO-5 (23%) read
Degraded at 360 m from the first tick, and FOXTROT-6 let go of TRK-002 the tick it went quiet, read Off at the
timeout and picked the track up again after it came back. In the browser: ALPHA-1's disc on the ground under it,
CHARLIE-3's and FOXTROT-6's wedges pointing along their routes, ECHO-5's shorter and fainter wedge with a track just
outside it unheld, the Sensors row in the panel, and FOXTROT-6's wedge gone once it went quiet.

### Step 6 — Persistence, polish, scorecard ✅

- Decide what a reload keeps. Zones are saved already; health is simulation state and restarts with the demo, which
  is noted in PROGRESS.md.
- A pass over wording and colours so health, zones and tasks read as one system, and the scorecard updated.

*Done when:* the scorecard reads true and nothing in the three alert sources looks different from the others.

*As built:* health stays simulation state and restarts with the demo; only zones are saved (noted in PROGRESS.md).
The three 25% rules now read off one constant, and the battery Caution says what the line means in full: "battery
below 25%: return to base only, sensor degraded". Sensor states take their tint from the same warn colour as
components and alerts. Scorecard: E10, E11, E12, E15 and P2 to ✅; E13 and E16 stay 🟡 with what's missing named.

---

## Out of scope for this item

Fuel and munitions (E14), range rings (E17), uncertainty ellipses (E18), recharging, and any real connection to
Lattice (item 7).
