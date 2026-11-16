# Item 15 — Route planning: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

Split out of item 14 (its step 5) on 2026-11-05, because it is the most important use of everything item 14 puts on
board. The user: proper aviation-grade path planning, with optimisers that account for temperature, wind and the
drone's own data; whatever is the state of the art in route planning now. It runs after item 14 step 3, which puts
the weather and terrain on the asset's node, and will be planned in full (with the state of the art surveyed) in
ROUTE_PLANNING_PLAN.md before it starts. Its seed is WEATHER_PLAN step 5 and step 6's route profile:

- **A performance model per vehicle:** airspeed, climb and power against air density (temperature and pressure
  altitude), mass and payload; battery or fuel against temperature; from the vehicle's own data, refined in flight.
- **The planner:** a global search over a 4D grid through the time-varying wind, then a continuous trajectory
  optimiser over the result (minimum time, energy or a cost index), with hard limits (terrain, icing, gusts, zones)
  as constraints and cautions as costs; robust to forecast uncertainty (the models' spread).
- **The route check, 4D:** every queued order walked at the times and heights it will be flown, re-run as data
  changes; reach in the wind; refusals and cautions with where and when.
- **The operator's view:** the proposal on the map with its saving, and the route profile (an airgram along it).

**State of the art surveyed (2026-11-06), two rounds, the second deeper and centred on the turbojet delta wing:**
[ROUTE_PLANNING_SURVEY.md](ROUTE_PLANNING_SURVEY.md). The field poses it as reachability plus a few
discrete choices with the physics inside each: hard 4D limits first, then search over turn points, altitude bands
and waypoints, ranked by one operator-set scalar (cost index), re-planned on events past a benefit threshold. For
the small turbojet, altitude dominates range (it cruises near idle low down), a minute's hover costs ~20 km of
cruise fuel, and mass falls a lot with fuel. Eight architectures are compared (airline TD A* with vertical profile;
military 4D A* with threat and terrain masking; DWR/TAP candidate test; Garmin/ELP merit table and contingency;
optimal control; level-set reachability; sampling with Dubins; run-time assurance per ASTM F3269 on the H743) and
three mixes offered.

**Planned (2026-11-06):** [ROUTE_PLANNING_PLAN.md](ROUTE_PLANNING_PLAN.md), 17 steps in seven parts (wire,
vehicle, constraints, search, operator and agent, re-planning, flight controller). One planner on the asset's node;
mission profiles (Range, Fastest, Contested, Contested low) are presets of a full exposed settings table (cost
weights, limits, margins, search resolution, re-plan rules) that the operator and the LLM agent dial, the agent
within authority bounds the node enforces; sweeps return the non-dominated routes with cost by term and binding
limits. Research and discussion kept in [route-planning/](survey/README.md). The user took
all eight recommended choices (2026-11-06) and asked for the full vehicle data in step 2.1 (engine map, idle
thrust, store drag and release, VTOL hover margin and transitions, limits, navigation accuracy, radar
cross-section, rotorcraft batteries), each with a placeholder.

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1.1 | Zones and threats in three dimensions and time: a zone's floor and ceiling (each AGL or MSL), times in force and hostility, each its own collaborative field; a threat's ceiling and line of sight, each its own override; the pick warning and the alerts judge zones in force on arrival, at the asset's height; zones out of force drawn dim, with a hover card | ✅ | `6a4d0ef` |
| 1.2 | Settings, presets and routes on the wire: the planner's table of 64 settings (`c2-route`) and four presets, served by the node; an order's plan (preset and changes) checked by the node, the agent held to its authority; saved presets shared by every node; a route on every Move to and Return to base (the direct line for now), flown by the simulator point by point; the Route tool in the Orders header | ✅ | `018158c` |
| 2.1 | Performance models per vehicle: `node/vehicles/<vehicle>.toml`, every figure with its source; `c2-route`'s `perf` flies a leg, a hover, a transition and a release through them; the delta wing fitted to the simulator's 110 kt and 120 min; the asset inspector's folded Performance section from its node | ✅ | `bfb8149` |
| 2.2 | The tables: best speed by state, altitude, headwind and cost index; the climb and descent schedule band by band; a fuel or energy lower bound for the search, never above a flown route; kept on disk by the model's hash; range against altitude in the Performance section | ✅ | `8c6a8a1` |
| 2.3 | Refitted from flights, and the simulator burns by the model: one burn for both sides (`BurnTable`), each flight logged, `perf::fit`, large fits waiting for Accept or Keep | ✅ | `7a88b7d` |
| 3.1 | The mesh and the compiled volumes: the corridor mesh, refined round A, B and every outline; zones, the briefing, storm cells, the models' hazards, the terrain floor and threats as volumes in 4D, asked at a point or along a leg | ✅ | `b4133a2` |
| 3.2 | Terrain masking: a line-of-sight threat's viewshed from its antenna on the 3″ terrain (4/3 Earth), ray by ray as asked, kept until it moves 500 m; masked points not exposed in the compile; the antenna on the threat, its cover in the inspector and what it sees at the asset's height on the map | ✅ | `6085c81` |
| 3.3 | Reachability and diverts: the reach through the wind at the planned height drawn for the selected asset; the outward and backward Dijkstra fields; every landing site (home, held airfields, operators' marked sites) filtered and ranked in the inspector's Diverts | ✅ | `89c73bf` |
| 3.4 | The 4D route check: every live and queued order walked ahead at the times it will be flown, through the wind and both models, against zones, the briefing, threats, terrain and its reserve; findings with where and when on the asset's problem line and in the order's Route ahead; a new order meeting a hard limit refused with it | ✅ | `50f35e6` |
| 4.1 | The time-dependent A* core: a multi-label search over the mesh's points at every cruise level and the terrain floor, joins flown by the performance model through the wind at the label's time, level changes by the climb and descent schedule, Pareto pruning on cost, fuel, exposure and visibility; a backward search from B as the heuristic; the corridor widened until a route gets round; the FIFO test and the benchmark | ✅ | `255a962` |
| 4.2 | Range and Fastest: each order planned on its asset's node before it is taken, through the wind at the best altitude; its options (other cost indices, Direct) and arrive-at; the lit route with its points and the profile strip in the order's inspector | ✅ | `f74d145` |
| 4.3 | Contested and Contested low: reach avoided or costed, visibility and masking, *No route avoids* and Fly exposed; exposure on the map, in the options and the strip; stored routes (Back, Lost link) planned from B, listed in the order and drawn dashed on the map while pointed at | ✅ | `c642a13` `ef9cbfc` `e86f1c8` |
| 4.4 | Sweeps, cost breakdowns and binding limits: an order's settings swept over one or two numbers (right-click → Sweep), planned on the node at up to 25 points on one corridor where they share it, on the cores; the routes no other beats as a table under a scatter of any two columns, a point or row selecting that route on the map, *Fly this* giving the order again with its settings; every route row unfolds to its cost by term and its binding limits | ✅ | (this commit) |
| 5.1 | Presets and the settings grid finished: a Settings item at the rail's foot lists the route presets (built-in and saved); each opens in the inspector as a settings grid, built-ins read-only with Duplicate, saved ones edited in place and shared at once, deleted behind a confirmation; Auto says what a new order gets; the order's grid shows what the asset's model fills (`vehicle`), dim | ✅ | `6ef8a3a` |
| 5.2 | The agent chooses compromises: `route_settings`, `plan_route`, `plan_sweep`, `route_check`, `diverts` and `set_route`, each answer with cost by term, binding limits, why each turn is there and what one route costs against another; the node judges every agent plan and sweep route by route (`authority`) and refuses every change past it; five route scenarios for both roles in `sim:qualify` | ✅ Qwen3.5 4B: operator 17 of 23, asset 9 of 12, Look | `89745d2`, `0f70bff` |
| 6.1 | Candidate changes, proposals and forced re-plans: each live order looked at again on every change and every `check_every`, its candidates (direct to a later point, one or two inserted points, a level, a speed) and on a new run a full search; one proposal per order past `propose_if_*`, dashed on the map with its saving, Use / Reject in the order; a hard limit met re-planned and said; the same cut off, within the order's limits | ✅ | `363dc58` |
| 7.1 | The route and its guard data in the wire contract: seven new MCU messages (GuardBegin, Leg, Fence, Vertices, Site, End; GuardStatus back), each a golden frame; the flight controller takes an upload whole or not at all and holds it through a contingency; the node uploads the live order's route, its Lost link (or Back) route, the fences in force along them and the three best landing sites with fuel and a fuel-per-km slope, again on every change | ✅ | `ae15c79` |
| 7.2 | Monitors and recoveries on the flight controller: terrain floor, fences in their windows, fuel to site and conformance, fixed-time and each tested; a trip climbs, turns away, diverts or holds, says so (GuardTrip), and the node alerts and plans again from where it is; with the node silent the route is flown alone, then its way out; *Planner and monitor disagree* from the second trip; worst case timed on the H743's Cortex-M7 under QEMU | ✅ | `7ea8fed` |

**Step 1.1 (2026-11-06).** `GeoDetails` gains `vertical`, `active` and `hostile`; `ZoneDoc` stores them as fields 7–9
with a stamp each, merged like name, kind and shape. The node refuses a floor not below its ceiling on the same
reference, and a window that ends before it starts; overlapping windows merge. `zones::applies` (node) and
`appliesAt` (browser) are the one rule: in force, between the levels; a level above ground over unknown ground binds.
The zone inspector has Hostile (keep-outs), Floor and Ceiling (number, `m`, a click flips AGL/MSL), Active (each
window, × to remove, + for the scheduler's dd/mm/yyyy and HH:MM fields), and its state in the header (`Keep-out ·
Not in force`); Inside counts only what is between the levels. A threat with a range gains Ceiling (m MSL) and Line
of sight. Found while checking: no zone refused an order anywhere; the browser's pick warning ("click to send anyway")
and the alerts are what an operator meets, so those now judge zones in 3D and time, and refusing stays with step 3.4.
Checked: Rust (zone merge of each field, windows, the rule, refusals, the two overrides through a report; node 194,
mesh 31, agent and the rest pass); `check:schema` (zones with every combination, a threat with both fields);
`check:zones` (29); `sim:zones` (two operators on a mesh of their own, 7200–7201: a zone drawn on one has everything
on the other; edits to different fields at once both stand; inverted levels refused with the reason; a threat's
ceiling set on one and line of sight on the other stand on both, through the next reports); headless Chrome, two
operators on 7200 and 7201: the edits typed in one inspector are shown in the other, the refusal is shown in the
field, the zone is drawn dim with its hover card (`Active 05:00–07:00 · 150 m AGL – 3,000 m MSL`), and the threat's
fields set on one are shown, credited, on the other. No console errors. Headless Chrome once threw Cesium's "height
must be greater than 0" in a background tab; one browser per operator avoids it.

**Step 1.2 (2026-11-06).** A new crate, `node/c2-route`, holds the settings table (`settings.rs`): 64 settings in four
groups, each with its unit, bounds, its value in Range, Fastest, Contested and Contested low, which way is tighter,
what the agent may do with it, and its line of meaning; `check` refuses an unknown name or a value outside bounds,
`resolve` lays a saved preset and an order's changes over a built-in one, `agent_may` holds an agent's order to its
job's plan and bounds (tighten a limit, never loosen it or touch exposure or adoption, anything within bounds the
operator gave). On the wire: `Task.plan`/`route` (20, 21), `CreateTask.plan`, `PlanRequest`, `Route` and its parts,
`RouteSettingsQuery`, and saved presets as `PresetDoc` (collaborative, `TEMPLATE_PRESET`). The node normalises a plan
(none is Auto), refuses a bad one on the operator's node and the asset's, picks Auto's preset (Contested when a marked
threat's ring plus `threat_buffer`, or a hostile keep-out, lies on the direct line), and plans Move to and Return to
base as the direct line at the asset's altitude and cruise with the settings it used; an agent's report can't change
either. The simulator flies a route's points at their altitudes and airspeeds. The operator sets the next order's
route in the Orders header (aircraft and teams): a Route tool beside When reading the preset, lit once anything
differs, opening the preset dropdown and a folded Settings grid (dense rows by group; a changed value's label lit, a
click on it resets it; a hover gives meaning, bounds and who may change it; a bad value held in the caution colour
with the reason), with Save as preset in its header. Found while checking: the second operator never got the table
when its first ask went before its socket was up; it now asks again every 2 s until it comes. Checked: Rust
(`c2-route` 7; node 202 with presets and routes; `api` 15 with a new end-to-end test; mesh 31; every other suite);
`check:schema`; `check:route` (new: lit, reset, preset change, typed values, and ALPHA-1 flying a dog-leg route
through its corner, climbing 300 m, at 50 m/s); `sim:route` (new, 7210–7212: the table served, a preset saved on one
operator seen on the other, an order naming it routed on ALPHA-1's node with floor 45 from the preset, reserve 20 from
the order and threat buffer 1000 from Contested; a typo refused by name; an order with no plan is Auto, planned as
Range); headless Chrome on two operators, one after the other: Contested picked, `floor` lit at 120 and reset, 10 m
refused for `terrain_clearance` (`Within 30–2000 m`), a preset saved on one and its floor of 45 shown on the other.

**Step 2.1 (2026-11-06).** Each vehicle's performance model is a file, `node/vehicles/<vehicle>.toml` (delta wing 74
figures, helicopter 59, quadcopter 53, each a placeholder for now), compiled into `c2-route` as the fallback and laid
over by a node's `--vehicles` folder (`npm run dev` passes it). `c2-route::perf` flies one leg through the wind and
the day's temperature (`leg`), a hover, a transition and a release, refusing what can't be flown by the limit it hits;
the jet is a drag polar and a corrected-parameter engine map, the rotorcraft momentum theory on a Thevenin battery.
Fitted: the delta wing's flow scale 1.098 gives the simulator's 120 min at 110 kt; its thrust went to 1,400 N and its
maximum mass to 106 kg so it can hover full; its best range is 64 m/s at sea level (all in the plan). On the wire:
`PerformanceQuery` and `Performance`; the asset inspector has a folded **Performance** section from its node (Model,
Mass, Fuel or Energy, Hover, Turn, Best range). Found while checking: GOLF-7 and HOTEL-8 fly the High Atlas above
their placeholder ceilings (3,000 and 2,500 m); the section says so in the caution colour. Checked: `c2-route` 25;
`c2-node` 203, `api` 15, mesh 31 (one cut-off test failed once under load and passed alone and in a rerun of all 31);
`check:schema`; headless Chrome on a test node (ALPHA-1 `Hover · Not here` at 5,800 m, GOLF-7's ceiling line, no
section for DELTA-4), no console errors.

**Step 2.2 (2026-11-06).** `c2-route::perf::tables`: `best_speed` minimises (burn + cost index/60) per metre over the
ground, by a scan and a golden-section search; `Tables` holds it for every share of fuel or charge, store carried,
250 m of altitude, headwind (−30 to +30 m/s) and cost index (0–5), read multilinearly; the climb (the speed that
costs least over cruising the same ground, as steep as thrust, continuous power or the limit allow) and descent (the
band's best-range speed, its limit or idle) band by band, between any two heights by differences of sums; and the
lower bound (the least a metre costs anywhere it may fly, any day within 30 K of standard, with the most tailwind
it may fly in, less a glide's free distance), checked against 900 random routes including sawtooth climbs. Kept in
`node/tables/` by the hash of every figure (0.3–0.8 s to build here); each node builds them at start and holds them
for the search. On the wire `Performance.range_by_altitude` and `best_alt_m`; the section has **Best altitude**
(`6,000 m 19.1 km/kg`) and **By altitude**, a 24 px line from sea level to the ceiling with the best a dot and the
asset's altitude a hairline, pointing reading any altitude; batteries in km/kWh. The delta wing full: 9.9 km/kg at
sea level, 18.2 at 6,000 m; climbing there 6.7 min and 4.6 kg. Found: the cost index's 0–5 kg/min means almost
nothing on a battery (the helicopter burns ~35 Wh/min); step 4.2 scales it by the vehicle's cruise burn. Checked:
`c2-route` 35; `c2-node` (the section's chart); `check:schema`; headless Chrome on a test node: ALPHA-1, GOLF-7 and
BRAVO-2, the row fitting the panel's default width, pointing read at 2,000 m (`12.5 km/kg`), no console errors but
the test's media port.

**Zone volumes (2026-11-06).** At the user's request, a zone with a ceiling is drawn on the map as the volume it
is: nearly clear walls from its floor (the ground when it has none) to its ceiling in the zone's own colour, with
no corner lines and the zone's outline on the ground; its ceiling and floor drawn as solid hairlines only while
it is selected, to show exactly where it ends; dim
out of force, a little stronger selected or alerting. Kept light for the operator's computer: the
volume has its own ring (a polygon's corners and a point every 250 m, a circle 48 points, 120 at most) and static
entities rebuilt only when the zone or the ground under it changes. The user checked it in the app.

**Step 2.3 (2026-11-06).** The simulator burns by the model, and each asset's node refits the model from its
flights. `c2-route::perf::burn::share_rate` is the share of usable fuel or charge a second at any point an asset
reports, clamped into the envelope; the node serves it as a `BurnTable` (six axes, read multilinearly the same in
Rust and `vehicles/burn.ts`). The simulator asks for each airframe's own table, its type's model with the airframe's
performance factor: ALPHA-1 1.05, BRAVO-2 0.97, GOLF-7 1.04, HOTEL-8 1.03 (`C2_SIM_AIRFRAMES`). The delta wing's
fuel-flow gauge and runtimes come from it, and endurance now follows the models. The home node logs every report to
`flights/<node>/<asset>/`. A refuel ends a flight; the last 20 are kept, and a restart carries the flight on. After
each flight `perf::fit` refits it: Levenberg–Marquardt in logs, a 30% prior, one segment in four held out, the
factor alone under 5 flights, the polar and map (or rotor terms) from 5. The result is the asset's `fit-<id>` entity,
which every node plans with (`Fitted · n flights`). A fit moving a figure by more than 30% waits for an operator's
Accept or Keep (override `performance_fit.decision`). The Performance section gains **Refit** (the change, Accept,
Keep) and **This flight** (`+0.4% on the model`). Checked: `c2-route` 45 (synthetic flights refitted within 5% for
all three vehicles); `c2-node` 207; `check:schema`; `npm run sim:fit` (ports 7220-7221: the simulator 0.997 of the
model along its track, a 1.08 airframe refitted to 1.077 and its next flight 1.0003, a 1.6 one waiting and accepted
at 1.596); headless Chrome on a test mesh. Open: a fitted airframe's planner tables (Part 4), and longer segments
for vehicles that report whole percent.

**Step 3.1 (2026-11-06).** Nothing new on screen: this is the planner's groundwork for the route check (3.4) and
the search (Part 4), all in `c2-route`. `geo.rs` puts every point in the frame of the direct line (along it from A,
across it to the right) on the great circle. `mesh.rs` builds the corridor mesh: a quadtree over a lattice aligned
on A, 2 km apart far from anything and 250 m within 10 km of A, B and every outline, the spacing doubling step by
step between; each point is joined in sixteen directions at its own spacing and half it. `compile/` turns
everything into volumes asked at any point, height and time, or along a leg with its costs and exposure seconds:
- zones: floor, ceiling, windows, buffers, soft bands; keep-ins bind everywhere while active
- the briefing: by kind and severity against the tolerances, with standoffs, at their levels while valid
- storm cells: standoff, band, moving
- the models' icing, turbulence, wind, gust and rain, on a grid every 3 km, every band, every hour
- the terrain floor: a 3″ raster with a max filter for the clearance radius
- threat rings: to their ceiling, growing at their speed

Every rule decided on the way is in the plan's step 3.1. Measured in release: a 500 km route's corridor (125 km)
compiles in 1.5 s and meshes in 0.34 s, 93,000 points. Checked: `c2-route` 67, 22 of them new, among them every
input the plan names (a windowed zone only in its window, a SIGMET only at its levels, the floor over a synthetic
ridge). The node doesn't use it yet: mapping its zones, briefing, threats, weather and terrain onto the compile's
inputs is step 3.4's.

**Step 3.2 (2026-11-06).** `c2-route::mask`: a viewshed is a fan of rays from the threat's antenna, sampled every
90 m, heights on a sphere 4/3 the Earth's radius. Each sample keeps the steepest slope to the ground before it, so
one ray gives the lowest height a target is seen at for every band at once. Rays are built the first time a point
under them is asked, and a point is hidden only if all four samples round it say so. Ground not held never hides.
`Masks` keeps a viewshed until the threat moves 500 m, or its antenna, its reach or the ground held changes. In the
compile, a line-of-sight threat counts a hidden point as `masked`, not `exposed`, while it can't have moved 500 m
since seen. On the wire: `TargetPriority.threat_antenna_m` (an override of its own; 0 is 10 m) and
`Query.viewshed`, which the node answers from its held terrain with its sentence (`Hidden below 1,600 m AGL behind
the ridge, 2.1 km SW`), the cover as numbers and the outline at a height. The threat inspector, once Line of sight is
ticked, has **Antenna** (`m AGL`) and **Hidden below** (`1,600 m AGL · 2.1 km SW`, the sentence in its hover),
worked out toward the aircraft last selected (or the nearest) at its planned height. The map draws what the threat
sees at that height for the selected threat only, as quiet lines in its colour inside its ring. Checked: `c2-route`
75, 8 new (the ridge's shadow, the radar horizon at 50 km, lazy rays, the cache, the cover, the outline, the
compile); `c2-node` 208 and the workspace's suites (`identity`'s IFF test failed once by timing and passed on the
rerun); `check:schema`; `npm run sim:mask` (new, 7230–7231, real terrain over the internet, 6 checks; a second ask
13 ms); headless Chrome on that mesh: the line fits the panel's default width once shortened, and the outline is
seen over the Marrakesh plain and hidden in the Atlas. No console errors.

*Threat ceiling from the ground (2026-11-06).* At the user's request, a threat's Ceiling has the zones' AGL/MSL
switch beside it (`TargetPriority.threat_ceiling_ref`, set with the ceiling on its override path; unset is MSL). The
compile measures an AGL ceiling from the ground under each point, and the viewshed's outline leaves out what is over
it. Checked: `c2-route` 75 (an AGL ceiling over a ridge and a plain; the outline under and over one); `c2-node`
(the reference goes with the ceiling); `check:schema`; headless Chrome: flipped before a value is typed, kept with
`500`, flipped back and forth through the node.

**Step 3.3 (2026-11-06).** `c2-route::reach`: a `Flyer` flies hops through the forecast's wind by the performance
model at the best-range speed for each segment's headwind; the drawn reach is a ray every 5° flown out until what is
left, less `reserve_at_b` and the way home, runs out (a circle carried downwind in a uniform wind, as tested); the
`field` is a Dijkstra over the mesh at the planned height, outward time-dependent, backward for 4.1's heuristic.
`c2-route::divert` filters every site (runway, reach round hard volumes, `reserve_at_divert`, wind and gust there on
arrival, hover at its density altitude) and ranks by minutes, reserve, wind and facilities. The node answers
`Query.reach` from what it holds: zones, the briefing and threats mapped by the new `inputs.rs` (step 3.4 uses it
too), the held forecast (`HeldWeather`) and terrain, OurAirports' held airfields, and operators' landing sites (a
point with `landing_site`, **Mark Landing Site** on the map's menu; operators may now publish points, which Mark Point
needed and was refused). One reach at a time, kept 15 s; a 250 km disc takes 2–5 s in the debug build. The map draws
the node's shape in place of the still-air ellipse; the asset inspector's folded **Diverts** says the best site,
distance and fuel left, opened the ranked list with reasons. In the demo ALPHA-1's best divert is Marrakesh Menara
(62.8 km, 73%); its own home fails (`Can't hover at 3,700 m density altitude` at 82% fuel); BRAVO-2 has no reach
because it flies over the quadcopter's placeholder 2,500 m ceiling, which the reach now says. Checked: `c2-route` 84;
`c2-node` tests; `check:schema`; `npm run sim:reach` (new, 7240–7241, internet). `npm run dev` must restart for the
node part.

**Step 3.4 (2026-11-07).** `c2-route::check` walks a route ahead a sample at a time, each at the time it is reached:
flown by the performance model through the first forecast held, so a leg into a headwind is checked later and fuel
burns on the way. At each sample it asks the compile (zones in their windows, the briefing, storm cells, terrain,
ceiling, threats) and reads every model held, priced as the mean plus `model_risk` × half the spread, naming both
where they disagree across a limit. A finding is hard or a caution. A limit taken from a placeholder vehicle figure
cautions, as fuel from a placeholder model does; one an operator set (an order's setting, the day's weather limits)
refuses; so does a zone, a hard briefing area or the terrain floor. A forecast over 12 hours old only cautions, saying
how old; exposure cautions. A moving threat's ring grows from when it was last heard of at its speed. The asset's node
(`checks.rs`) walks the live order from where the asset is and each queued one from its start, when anything it reads
changes or every `check_every`, and publishes the asset's `check-<id>` entity (`TEMPLATE_ROUTE_CHECK`); every node puts
the live order's findings on the asset's problem line (`Enters SIGMET TS · in 4 min · 12 km ahead`). A new order
meeting a hard limit is refused on the asset's node with the first (`Enters R-CHK · in 5 min · 16 km ahead`). The
order's inspector has **Route ahead**, one line a finding with its level's light, or `Clear · GFS 06Z`. In the demo
every vehicle is a placeholder, so ceiling, wind and reserve only caution: BRAVO-2, GOLF-7 and HOTEL-8 flying above
their placeholder ceilings say so on their problem line while they fly an order. Checked: `c2-route` 90 (6 new);
`c2-node` 211; `check:schema`; `npm run sim:check` (new, 7250–7251, no internet, 5 checks); `sim:route`,
`sim:zones`, `sim:reach`, `check:route`, `check:zones`; headless Chrome on that mesh, no console errors. `npm run dev` must
restart for the node part.

**Step 4.1 (2026-11-07).** Nothing new on screen: `c2-route::search` is the engine for 4.2–4.4. A state is a
mesh point at a level (each cruise level, and a terrain-following floor level); from it a label flies a join to a
neighbour, through the forecast sampled once per corridor onto a grid (`AirGrid`) at the label's time and the
tables' airspeed for its headwind, checked against the compile over its time, or changes level where it is, priced
by the climb and descent schedule and flown as one ramp over the way it came. A label carries cost, fuel left,
exposed and visible seconds and time; one no better than another at its state on every count is dropped, and so is
one that can't keep `reserve_at_b`. The heuristic is a backward search from B over the same graph with lower-bound
costs (the strongest tailwind sampled at each height, at the lightest the route can be), leaving out points closed
at every time; built first as distance times the cheapest metre, it bounded under half the route and the search
expanded nearly everything. `plan` widens an `auto` corridor until a route gets round, on one budget, and returns
the best found, marked unproven, past it. The FIFO test (`examples/fifo.rs`) ran 96 plans on archived GFS and ECMWF
runs over Morocco with time as a label and in the state: the largest difference was 0.000%, so `FIFO_BANDS` is
empty. The benchmark (in the plan) moved `fine_radius` to 3 km and `heuristic_inflation` to 1.2; a 500 km route at
2 km spacing takes about 6.5 s in all, most of it the compile and the heuristic, in 4 MB. The weather tiles it reads
are archived in `node/archive/` and each asset's flight logs (step 2.3) in `node/flights/`, both ignored by git.
Checked: `c2-route` 96 (90 before), clippy clean in the new code; `c2-node` 293, its flaky identity test fixed on the way (`3c96f4b`: an alert raised
in the millisecond another was cleared overwrote it). `npm run dev` needs no restart: nothing on the node calls the
search yet.

**Step 4.2 (2026-11-07, `f74d145`).** Every Move to and Return to base is now planned on its asset's node before it is taken
(`plans.rs`, `c2-route::search::options`), from what the node holds: the route, the same corridor at other cost
indices, and the direct line at its best altitude, side by side on threads; an arrival time is met by the cost index
(both ends, then bisection) and then by a hold. An order no route reaches is refused with why ("No route: keep-out
R-CHK"); one whose search runs out of its budget keeps the direct line, noted and checked. On the map the order's
leg follows its route at its heights, lit and solid with its points for the selected asset or order, each point's
why, height, time and fuel in a hover card ("Round SIGMET TS · 5,700 m · 19:16 · 31.6 kg"). The order inspector has
a **Route** section: Best and its options one line each (time, fuel, reserve; Direct "Closed: keep-out R-21" when
blocked), then a profile strip with the ground (`TerrainAlong`), the route, wind barbs at four heights, zones as
blocks at their levels and fuel left. Fixed on the way: the cost index is now per vehicle (minutes of cruise burn;
it did nothing on batteries), pruning no longer lets a slightly costlier label drop a cheaper one (a 2,200 km plan
was 0.7 kg off and lost its step climbs), a climb or descent reaching back past A no longer earns cruise credit, the
budget's default is 8 s and orders wait 30 s on the mesh. Checked: `c2-route` 99 (3 new); `c2-node` all; FIFO test
re-run, 0.000%; `check:schema`; `sim:route` and `sim:check` (keep-out flown round, an order into one refused);
headless Chrome on a mesh holding real terrain and GFS 12Z, no console errors. `npm run dev` must restart for the
node part.

*Step 4.2 on the live stack (2026-11-07).* A 125 km order for ALPHA-1 round a keep-out ran out of its 8 s on the
loaded dev stack and kept the direct line. The mesh's fine spacing round zones is now 1 km (legs still checked every
125 m): 50 km round a keep-out plans in 0.6 s (was 4.3 s), at about 16% more fuel in that tight case.

*The reach on the live stack (2026-11-07).* The selected asset's reach never reached the map, which drew the browser's
still-air ellipse (a circle at home) instead. Two causes. The node worked a query out inside the client's connection
loop, so no heartbeat went out meanwhile; past 12 s the browser took the node for gone, reconnected, asked again and
lost the answer. Queries are now worked out beside the loop (`server.rs`). And with a forecast held, the reach's compile
read the weather at 689,000 grid points, each decoding all 27 of a GFS tile's fields and scanning every tile held:
ALPHA-1's reach took 9.6 minutes on the live operator node, 74 s alone. `c2_wx::Tiles` now groups its tiles by
square and run with their hours sorted as they are added, works out a point's cell and levels once for every field,
and reads only the fields asked for (`Tiles::fields`); `HeldWeather` keeps the planner's eight as numbers. The same
reach now takes 1.7 s (`examples/reach_time.rs` times its parts on the archived runs). Checked: `c2-wx` 16 (one new),
`c2-route` 96, `c2-node` 211; `sim:reach`, `sim:check`, `sim:weather`. `npm run dev` must restart.
On the restarted stack the answers came, but late: 50–94 s an asset. Timed on a copy of ops-1's database (a node of
its own), ALPHA-1's reach took 12–13 s every time: its 335 terrain tiles were read from the database and decoded on
every ask, the tile cache holding 48; `held_ground` and `held_run` worked out the disc's squares once for every tile
held; and the forecast's memo table, almost never hit, cost a hash insert for each of 689,000 reads. The browser asked
again every kilometre the asset flew without waiting for the answer, so asks queued on a node that works one reach
out at a time. Now the cache holds 768 MB of tiles, the squares are worked out once a size, the memo is gone, and
`useReach` keeps one ask out at a time, asking once more for where the asset is when it answers. The same reach takes
3.6 s with its tiles held, 8.7 s the first time after a node starts; the node logs each part's time.

*The selected threat's volume (2026-11-06).* At the user's request, a selected threat with a range and a ceiling is
drawn as the volume it reaches, the way a zone's is: nearly clear walls in its colour from the ground to its ceiling,
a haze across the top (0.06, fainter than a zone's: its colour is saturated), and the ceiling as a hairline,
following the ground for an AGL ceiling. Unselected threats and unlimited ones keep only their ring. Checked in
headless Chrome on a test mesh: RADAR-1 at 3,000 m AGL drawn round its ring. No console errors.

*After item 15 (2026-11-08).* A review of the solver as built through step 4.2, with the improvements past the plan
ranked by effect: [ROUTE_PLANNING_NEXT.md](ROUTE_PLANNING_NEXT.md). Calibrating each vehicle from its flights
is a given; the user prefers measured wind correcting the forecast as the first of the rest, then in-flight
re-planning (step 6.1) and a continuous refinement pass after the A*. Nothing planned in full yet.

*A finer mesh, and a viewer for it (2026-11-08).* The user allowed 1.5–2× the planning time for a finer mesh. A new
benchmark, `bench_spacing` (`cargo test -p c2-route --release bench_spacing -- --ignored --nocapture`, rows set by
`MESHES`), times a whole order (the route and its options, as the node plans it) and showed where the time goes: the
heuristic (rebuilt for each option's cost index) and the compile, not the search. Halving `lateral_spacing` to 1 km
made the search 20–60 s and lost the 500 km route; `heuristic_inflation` 1.0 did the same. The finer mesh spends it
round outlines and in height: `fine_spacing` 1 km → 500 m, `fine_radius` 3 → 4 km, `band_step` 300 → 250 m (the
tables' own step), `budget` 8 → 12 s. A whole order on this PC, before → after: 50 km round a keep-out 1.1–1.3 s →
3.0–3.7 s, 200 km 2.9 s → 3.9–4.5 s, 500 km 8.4–10.4 s → 11–13 s (one heuristic and the compile take most of it).
The routes on these synthetic scenes moved by at most 0.5% (200 km: 9.75 → 9.70 kg): they were near converged; the
gain is in tight places like the live stack's 125 km order round a keep-out. The tight-budget test now has 6 s (it
needs about 2 s, three times what it had at 1 km). Checked: `c2-route` 100, `c2-node` 211.
The **mesh viewer** is for development only: `cargo run -p c2-route --release --example mesh_view -- [km] [keep-out
km] [hills|flat] [westerly|calm] [out] [setting=value…]` writes `frontend/dev/mesh.json` (ignored by git), and
`http://localhost:5173/dev/mesh.html` (`?f=` another file, or drop one on it) draws every state of the corridor in
3D: open by spacing, closed by terrain or a zone, the terrain floor, zones, and the route with each point's why on
hover; sliced by a range of levels, one level with its joins, and across- and along-track slabs; top, side and end
views. Not in the app's build. Checked in headless Chrome on the 50 and 200 km scenes, no console errors.

*The exact search, unhurried (2026-11-08).* On the live stack an order of ALPHA-1's into the High Atlas showed
"Below the terrain floor · 1,000 m · in 6 min · 19 km ahead": its plan ran out of time, and the node kept the direct
line at the asset's height (`route::direct`), which the check walked into the hills. `examples/plan_terrain.rs` plans
such orders on terrain taken from a node's object store: into the Atlas (75 km, ground 3,300 m) took 20 s at the 1 km
mesh and 48 s at 500 m with `heuristic_inflation` 1.2, but 7 s exact (1.0), for a cheaper route (5.86 kg against
5.93); the inflated search wanders over terrain. The user asked to see the full search work rather than its limits:
`heuristic_inflation` is 1.0 again, `budget` 120 s (bounds to 600 s) and an order waits 300 s on the mesh
(`ORDER_TIMEOUT`). Exact, the five Atlas orders plan in 0.9-13 s, every one proven; long open routes can take longer
(the synthetic 500 km one, 75 s). The search over terrain was then measured again (`plan_terrain`, release, defaults):
whole orders into the Atlas plan in 0.2–3.7 s, every one proven, the search itself 6 ms–2.8 s over 266–83,085
labels. Caching each join's highest floor so a join into the ground is refused unpriced changed nothing (the same
routes in the same time): levels under a point's floor are already left out, and the time goes on the joins that can
be flown. A heuristic that knows the climb is left until a search is too slow.

*Step 4.3 designed, and 4.3a, the search in contested air (2026-11-08).* The plan's step 4.3 is fleshed out in three
parts (the search; the operator's view; stored routes). 4.3a: under `avoid`, when no route avoids a reach the order is
refused with what the least exposed route would take ("No route avoids SAM-1's reach: the least exposed is 24 s inside
it (1:47, 41 kg)"), for a person to give again with exposure Minimise; A or B inside a reach is minimised and said
("B is inside SAM-1's reach: 40 s exposed"). A line-of-sight threat now sees past its reach (`detection_ratio`, 2 ×
for a 1 m² target, by the fourth root of the side of the vehicle it sees), costed by `visibility_cost`; `masking_bonus`
surcharges flight it isn't hidden from; `hidden_share` and `visible` are on the wire. Under avoid an *allow N s*
option shows what exposure would save. A threat known by an ellipse reaches further by its 95% semi-axis and is
masked from its place nearest the line. A route gains points where it goes into or out of reach or sight. Checked:
`c2-route` 108, `c2-node` 212. Next: 4.3b, the operator's view.

*4.3b, the operator's view (2026-11-08).* On the map a route's stretch inside a threat's reach is drawn in the warning
colour, one seen outside it dimmed. The order's Route options gain the seconds exposed (and `hid`, the share hidden
from line-of-sight threats, when one is marked); the profile strip draws each reach as a dashed block. An order
refused because no route avoids a reach shows **Fly exposed** on its notice: the same order with exposure Minimise, a
person's setting. `sim:route` checks it on its mesh (8 checks); seen in headless Chrome end to end (refused, Fly
exposed, flown through 176 s as the refusal said). Fixed on the way: Cesium refused the route's runs when redrawn
(new ones were added under the old ids before those were removed). Known: the Direct option on such orders reads
"Closed: No route within its fuel and reserve". Next: 4.3c, stored routes.

*SIGMETs no longer steer the route (2026-11-08).* At the user's request: closing a SIGMET's whole area (with a 10 km
standoff) froze the planner out of airspace aircraft are flown in every day; far too conservative. SIGMET, AIRMET
and G-AIRMET areas now neither close nor cost anything in `compile::rule_of`, and `sigmet_standoff` is gone. The
route decides from the models (icing, turbulence, wind, gust past their limits), storm cells (RDT, closed within
`convective_standoff`) and pilot reports (costed 10 km round them). The areas stay on the map and as the asset's
`In SIGMET` problem. `sim:check`'s stub became a storm cell ("Enters RDT TS · 12 km ahead"); `c2-route` 107 pass,
`sim:check` 6 of 6.

*The direct line over the ground (2026-11-08).* A plan out of time kept the direct line at the asset's height, into
the hills. Now it climbs where the asset is to the highest terrain floor on the line
(`compile::terrain::line_floor`: the check's own floor, the ground within `terrain_clearance_radius` plus
`terrain_clearance`, or the ground plus `floor`), then holds it to B. On the Atlas terrain with a 200 ms budget
(`plan_terrain`, which now prints each line's floor against its highest ground): the line to Ouarzazate ran out of
time and would hold 2,993 m over ground reaching 2,677 m; the Atlas line 4,277 m over 3,977 m. The direct line given
where a node has no performance model (`route_for`) still holds the asset's height: no ground is read there.

*The search in words, found or not (2026-11-09).* The user saw "Enters ZONE-13 · in 12 min · 41 km ahead" on about
half of ALPHA-1's orders with no route drawn, though the keep-outs leave room. The dump of one
(`frontend/dev/meshes/last-a1.json`, 91 km) said "No route found within the budget, 47419 ms": the first corridor
(23 km) had no way through, the second (46 km) used its whole budget, 262,784 labels over 12,378 points × 23 levels,
and the greedy retry found nothing either. So the planner ran out of time, not room; the node then flew the direct
line over the ground, and the finding was the check's on that line. A 74 km order of the same evening found its route
but took 62 s on the node for 225,179 labels; replayed offline (calm air, no hazards, nothing else running) 200,254
labels took 10 s. Every search now keeps its `Progress` (`search::Outcome::progress`, and the search as set beside
its greedy retry in `first`): the label that got closest to B along the mesh and the way to it, the labels expanded
at each point and each level, what refused joins and level changes by reason and volume, the joins each threat's
reach refused, and a sample every 8,192 expansions. `search::report` puts a plan in lines (each corridor, each search,
how far it got, where its effort went, what refused it, its course, and a *Reading* of why it stopped). The node logs
it with every plan (at info where no route was found, else only its first line), writes it to
`dev/meshes/last-<asset>.txt` and keeps it with the order's dump. The mesh viewer shows it over the view and draws
the points searched (teal, brighter the more) and the way that got closest to B (magenta); a failed plan opens on
them. `examples/replay.rs` plans a dumped order again offline (its zones as keep-outs, its terrain floor, calm air)
with any setting changed, for finding out why.

*The weather's constraints switched off, for now (2026-11-09).* A storm over Morocco was getting in the way of the
user's path-planning tests. A new limit, `weather_constraints` (on, off; `settings::weather_on`), **off by default
for now** in every preset: the planner and the route check leave out storm cells and pilot reports, and the check
reads no forecast icing, turbulence, wind or gust. The wind still times and fuels the route. To be set back to on
when weather work resumes. `c2-route` 107, `c2-node` 213 pass.

*The search, faster with the same answer (2026-11-09).* The user asked for plans in 0.5–5 s with no loss of route.
Timed inside (`replay` on ALPHA-1's 76 km order, release): 38 s for 301k expansions, ~125 µs each; 39% went on the
compile's check along each join and 33% on the check of each level change's ramp, both redoing the same geometry
(the 73-point outlines of round zones, the terrain, the viewsheds) at every sample on every visit; a join is read about
55 times, once for each level and label. The node's dev build was measured as fast as release (`c2-route` is at
opt-level 3 there). Now each join keeps a `compile::Profile`, worked out the first time the search flies it: the
volumes that can touch it (by the true distance from the segment to each outline, against how far its rule looks,
`Vol::reach`; one that moves or grows by its box over the window), and at each sample the terrain and its distance to
each that stands still and each threat's viewshed. `leg_profile` reads it; a ramp over a join reads only the join's
volumes (`leg_near`), and over a join no volume reaches, staying over its highest floor anywhere
(`Raster::floor_max_along`, erring high) and under the ceiling, it isn't sampled at all. All three go through one
`at_core`, so they can't drift from `at`. Thirteen orders dumped from the live stack (`replay`, now with a `BENCH`
line of each route's cost and a hash of its points): the same routes, costs and expansions on every one, 474 s → 159 s
in all (the 76 km order 40 → 12 s, the 98 km one 75 → 25 s). A test checks 6,000 joins and part-joins against the full
check, zones and threats (one moving, one masked) included. `c2-route` 108, `c2-node` 213 pass. Next: fewer
expansions, which the timing says is now most of what is left.

*Fewer expansions, the same routes (2026-11-09).* The heuristic was measured against each route it led to (its bound
at every label against what was really left): 90% of the cost in plain cruise, and from A only about 60%, so A*
spread over 40% of the corridor at all 23 levels, 46% of it at 1,000–2,500 m on routes that cruise at 6,000 m. Four
causes, each fixed with the bound still a bound:
- **Climbs and descents on 250 m pieces.** A join following the floor rises or falls tens of metres; a dip across a
  piece's edge was given back two whole pieces of descent while the climb back counted none, so floor-following over
  rough ground looked nearly free. They are now summed every 25 m (`FINE_M`). This was most of it.
- **Joins closed at every time.** The bound flew over ridges and across keep-outs' corners the search refuses
  (500,000 refusals on one order). `Constraints::always_along` reads each join at the check's own samples: a keep-out
  from the ground up closes it, a cruise level under the terrain floor anywhere along it is left out, and the share of
  it in a zone's soft band is costed for the least time it can take. Worked out once per corridor on every core.
- **The weight.** Past the start label every label fell back to the bound at the reserve's weight (a 10% lighter jet).
  The backward search now also runs at each share from the lightest the route could plausibly end at to the start's,
  side by side, and climbs and descents are taken from the shares a run's states lie between.
- **Unreachable corridors** no longer build the bound: the search ends at once saying why.
Same thirteen orders, release, calm air (`replay`): the same route, cost and options on every one (the `BENCH`
hashes), expansions 2.8M → 0.2M, search 92 s → 6 s, whole plans with their options 159 s → 38 s (0.9–5.8 s each;
the worst search 1.2 s). The volume test is now cut by its box before the outline's walk, which halved the search's
own check too. The report's course gains `f`. A test checks 6,000 joins at four heights: what `always_along` closes
the check refuses, and its soft cost is never over the check's. `c2-route` 108, `c2-node` 213, `sim:route` 8 of 8
pass. `sim:check` stops at its 5th check (the storm cell's warning): weather constraints are off by default since
`b70877a`, so that check fails before this change too. Left: the ci 1 option (up to 60k expansions, the cost nearly
flat across heights once minutes count) and the compile.

*An order refused for where the asset already is (2026-11-09).* ALPHA-1 at 1,000 m, 14 m under the terrain floor
where it stood (ground within 1 km plus 150 m), was given a 77 km order: the planner found the route in 6 s, climbing
on the spot at A to 3,750 m, but the check before the order is taken walked it from the asset's own height and
refused it at its first sample: "Below the terrain floor · 1,000 m · now · here". No order, so no route drawn. Now the
check reads the asset's own spot (along < 1 m) at the floor when it is under it, so a zone or threat it is in is still
said, and the climb out is the route's to fly; anything under the floor past that spot is a finding as before. And
`ahead_of` keeps a climb on the spot where the asset is (a point within 100 m, `ON_THE_SPOT_M`), where it stretched
the climb over the next 28 km leg. `replay` now checks the route it plans as the node would: the dumped order is
refused before the change, taken after. `c2-route` 109, `c2-node` 214 pass.

*Fuel limits switched off, for now (2026-11-09).* For testing long routes, beside `weather_constraints`: a new limit,
`fuel_limits` (on, off; `settings::fuel_on`), **off by default for now** in every preset. Off, the model never runs
down (`perf::Model::endless`: what each leg uses is counted and priced, what is left and the weight stay as they
started), the search keeps no reserve, the flight window is 48 h (`ENDLESS_FLIGHT_MIN`), the check says no reserve
or out of fuel, and who can take an order no longer refuses "Can't get there and back" (`fuel_on_by_default`). The
sim stops draining batteries (`FUEL_LIMITS` in `frontend/src/data/assets.ts`). `replay` honours it: ALPHA-1's order
moved 892 km out has no route with fuel limits on and plans with them off (the exact search spends its budget at that
length; the greedy retry finds it, about 2 min in all). To be set back to on with the weather's.


*The sphere, drawn and flown (2026-11-09).* The user ordered ALPHA-1 across the Atlantic (5,719 km) and saw a straight
line drawn through the Earth. The planner was already spherical (`geo::Frame`: s along A→B's great circle, d across
it, heights above the sphere), but the plan never searched: the 500 km corridor's compile (59 s), air (126 s) and
estimate (119 s) spent the 120 s budget first, so the node flew the direct line. The map drew every leg as a straight
chord (`ArcType.NONE`), 630 km under the globe at that length: each leg is now drawn along its great circle every
20 km, its height eased between its ends. The sim's `metresBetween` and `bearingTo` were flat-earth, so an asset on a
long leg flew a rhumb-like line off the plan: now the haversine and the initial great-circle course (5,719.0 km, as
the node has it). The mesh viewer's floor stopping 600 km out was the end of the terrain held, not the shape of the
Earth. **The mesh viewer on the globe:** *On the globe* (View, or `?globe=1`) draws the same points and lines on a
Cesium globe over dimmed imagery, placed by the frame's own maths (`dev/globe.ts`; mesh files now carry the frame's
ends, `frame`, older ones fall back to the order's), lines cut every 20 km to follow the curve, the views (1 top,
2 side, 3 end) and the hover card as in the flat view; past 3 M states every nth is drawn. Next: the long route's
planning time (the corridor's compile, air and estimate, not the search).

*Geodesy, planned (2026-11-09).* The user asked for navigation-grade geodesy: [GEODESY_PLAN.md](GEODESY_PLAN.md),
six steps. Found on the way: `Position` is HAE on the wire and `Point4` sea level, but nothing converts; the simulator
publishes sea level as HAE and the node reads HAE as sea level in eight places, which cancel in simulation and would
put a real GPS's terrain clearance off by the geoid (51 m at ALPHA-1's start). **Step 1, the geoid, is done:** EGM96 at
15′ (GeographicLib's `egm96-15.pgm`, in `geodesy/` with its source and checksum), embedded by the node
(`c2_route::geoid`: `undulation`, `msl`, `hae`) and fetched by the app before it renders (`data/geoid.ts`; Vite serves
`geodesy/` only), read from disk by the simulator and checks (`sim/geoid.ts`). The grid's extremes are EGM96's
(−106.99 m, +85.39 m), Timbuktu 28.701 m against GeographicLib's 28.7068; the browser's and the node's readings are
identical on 1,000 seeded points (`npm run check:geoid`, and `--points` against `cargo run --example geoid_at`).
**Steps 2 and 3, heights where they cross, are done** (together: either alone would break the simulation). The node
reads every position for flight through `heights::msl` (the planner's and the route check's start, the direct line,
diverts, the performance model and its fit, the problem line, the agent's weather); CoT, the Lattice bridge and
history pass HAE through. The flight controller's home is HAE (`--mcu-home`; the demo's is 5,053.4, which is 5,000 m
above sea level there). The browser and the simulator keep sea level inside and convert in `proto/convert.ts` and the
history's trails; the simulator's setpoints are HAE. In Node the grid is read from disk the first time it is needed.
`common.proto` names both datums. `check:schema` checks the wire carries HAE; the demo's assets stay where they were.
`c2-node` 215 + 82 integration, `c2-agent` 20, `sim:route` 8 of 8.
**Step 4, the node on WGS-84, is done.** `geo::distance_m`, `bearing_deg`, `leg` and `destination` solve the
geodesic problems by Karney's algorithm (`geographiclib-rs`): GeographicLib's documented JFK–Changi, 15,347,512.941 m
leaving on 3.3058°, the equator's quarter, pole to pole and the antimeridian, tested. The search's joins and ramps and
the heuristic's backward lengths measure by `short_leg` (the local radii at the middle latitude, its course the one
halfway along): within 0.5 mm of Karney to 2.5 km and 4 mm to its 5 km limit, past which or past 80° it is Karney's;
symmetric, so the bound stays a bound. The frame stays a spherical parameterisation with its own length, so B is
still at (length, 0). The node's own flat or spherical distances went too: zone circles (`rules::contains`), the
database's circle box (now erring wide: a degree of latitude is 110,574 m at the equator, not 111,320), `auto_preset`
sampling the geodesic rather than interpolating latitude and longitude, the agent's bearing, the held-data and weather
distances. The thirteen bench orders (`replay`): costs −0.20% to +0.05%, expansions within 4%, 31.6 s → 31.7 s in all.
A viewshed's ray is one geodesic solved once and sampled along (`geo::GeodesicPath`): a 200 km threat's 4,096 rays
in 0.96 s against 2.34 s by `destination` per sample. Measured per call (`examples/time_geo`): `short_leg` 0.039 µs,
the haversine it replaced 0.041; Karney's inverse 0.46 µs. The cost that remains is a line-of-sight threat's mask
lookup, 0.51 µs (one inverse; about 12× the sphere's), kept exact because its rays are on the ellipsoid: a lookup on
the sphere would land up to 0.5% along the ray, 11 samples at 200 km.
`c2-route` 116, `c2-node` 215 + 82, `c2-agent` 20, `sim:route` 8 of 8; the tests that held a flat or spherical figure
hold the ellipsoid's (0.01° of latitude at the equator is 1,105.7 m, so 55 s at 20 m/s, not 56). The integration
tests now need `cargo test -j 4` on this PC: unbounded, linking them all at once ran out of page file (os error 1455).
**Step 5, the browser and the simulator on WGS-84, is done.** `data/geo.ts` the same way (`geographiclib-geodesic`):
`metresBetween` and `bearingTo` Karney's past 5 km and the local radii under it; `advance` by the direct problem, so a
tick is right at the poles and across 180°; drawn legs along the geodesic (`alongGeodesic`). `npm run check:geo`:
GeographicLib's solution, the node's figures, and an asset steered tick by tick across the antimeridian, over the
north pole and across the Atlantic, arriving along the geodesic (the Atlantic to 0.01% of its length).
**Step 6, shapes measured on the Earth, is done.** The frame's sheet is not the ground: along-track metres shrink by
the cross-track cosine, and its metres are the mean sphere's (−0.56% north–south at the equator). Each volume now
carries its `shape::Metric`, the sheet near its centre mapped to true east and north metres on WGS-84 (central
differences over a kilometre), and is measured through it (`Vol::signed`: the compile's `at`, the joins' profiles,
`always_along`, `closed_always`); its shape stays in the sheet for the mesh, the index and the prefilters, whose reach
is divided by the metric's least scale so they never leave out what the true distance keeps. Circles 1,000 km off a
5,000 km line, against Karney: 4.8 m at 3 km past the edge, 54 m at 80 km (the sheet alone: 1,075 m, 10.6% of the
gap). The terrain clearance's square takes each row's radius at the least true scale along it, so the radius always
reaches on the ground: the sheet's shortfall had been under a cell (1.2% of a 1–2 km radius), covered before by where
a peak fell in its cell, now by construction (tested in every direction, overshoot under four cells). Bench: costs
within 0.23% of step 4's, 31.7 s → 30.2 s. `c2-route` 118, `c2-node` 215 + 82, `sim:route` 8 of 8.
**End to end** (`npm run sim:geodesy`): (A) on a mesh of its own, ALPHA-1 published by the simulator's converter at
1,050.3 m HAE plans from 1,000.0 m above sea level (the geoid 50.3 m there), and its order to Québec comes back as
the 5,720 km geodesic, whose middle lies 684 km north of a flat map's straight line (not searched: out of its 120 s
budget, the long-route planning time still to do). (B) On the demo, an order across the AO starts at ALPHA-1's 1,053.3
m HAE less the 53.3 m geoid; watching the simulator fly it could not be finished on the demo as it stands, its
ALPHA-1 orbiting at 1,015 m inside the Toubkal massif (floor 4,278 m) at the AO's edge, so orders are refused for
where it already is (outside the keep-in's 500 m buffer; under the floor more than 100 m from where the plan began).
The flight along the geodesic is `check:geo`'s, tick by tick with the simulator's own functions. **Geodesy is done.**
Found on the way, for later: a refusal for where the asset already is (a keep-in's buffer, as the terrain floor was
this morning) should be its own, not the order's; and "No route within its fuel and reserve" is said when B itself is
closed (inside a keep-in's buffer), which should say so.

*The planner's edit loop (2026-11-09).* Prototyping the planners in Python first was weighed and dropped: the
planner stays one Rust implementation. Measured: a one-line change in `search/` rebuilds the replay in ~3.5 s as a dev
build (c2-route is optimised there and incremental) against ~14.5 s in release, and plans the same routes ~10% slower.
`npm run bench:route` (`frontend/scripts/bench-route.mjs`) rebuilds, plans the benchmark dumps four at once (15 in
~15–20 s) and says against `dev/meshes/bench/<name>.ref` which routes changed (by hash, with the cost moved) and how
the time moved; `--watch` again on every save, `KEY=VALUE` settings without a rebuild, `--accept` stores the
reference (the references are now this loop's own: dev build, four at once), `--all` adds the long dumps. The two
Atlantic-scale dumps (ops-1_1794231967118, _1794234024925) take ~220 s each in release: the long-route time still to do.

*The mesh viewer, on the app's globe and quick at any length (2026-11-10).* The cross-Atlantic plan (779,661 points ×
23 levels, 17.9 M states, a 131 MB file) never finished loading in 10 minutes, and the camera froze. The viewer now
draws only on the globe, set up as the app's is (`dev/globe.ts`: Terrarium terrain under the terrain style's ground
shader, exaggerated with the mesh, dark space, the light over the shoulder); the flat three.js view is gone. The
corridor is cut into about 120 stretches along s, and each is drawn at the detail its distance from the eye allows:
every state close up, else a coarser lattice of the mesh's own points (2, 4, 8… km) at no less than 3 px apart.
Stretches are built when first wanted and kept (12 M points at most), the building spread over frames; each is one
float buffer about its own centre, drawn by a bare draw command, without Cesium's geometry pipeline. Hovering picks
only once the mouse rests. Measured in headless Chrome on the Atlantic plan: loaded and drawn in 4.4 s (66,000
states over the whole route), dragging at 60–120 fps, 2.4 M states at full detail 377 ms after flying in close; the
71 km plans as before. That plan shows why it found nothing: nearly every state is closed by a zone or hazard.

*Ends outside every keep-in, refused at once (2026-11-10).* That plan's corridor was closed by the demo's AO keep-in
(`frontend/src/data/zones.ts`): ALPHA-1 started 55 km outside it, and outside every keep-in everything is closed;
226 of 17.9 M states were open, all in the AO. The planner found that out only after building the corridor (4 min).
Now the node checks the order's ends against the keep-ins before it waits for the planner or fetches anything
(`search::ends_outside`, and `plan_with` first thing): A outside every active keep-in, or within one's buffer of its
edge, or B so against keep-ins that are always active, is refused in milliseconds, naming the nearest ("Starts outside
every keep-in: AO is 51.0 km away"). `c2-route` 120 and `c2-node` 215 pass.

*4.3c, stored routes (2026-11-10).* After an order's route, its asset's node plans **Back** (B to home) and **Lost
link** (B to the best divert by merit, from the divert table worked out at B: left out when that is home), each from
where, when and with what the route arrives, with the order's settings, side by side within what is left of its budget
(at least a quarter). On the wire `Route.stored` (`StoredRoute { kind, to, points, cost, note }`); one not found is
listed with why. The order's Route section lists them under the options after a hairline (*Back · Home*, *Lost link ·
LS-001*); pointing at one draws it dashed on the map at its heights. Checked: `c2-route` (the state at B, Back round a
keep-out, home closed; 121 in all), `c2-node` (which divert; 218), `check:schema`, `sim:route` 10 of 10, headless Chrome. **Step 4.3 is
done.** Next: 4.4, sweeps, cost breakdowns and binding limits.

**Step 5.1, presets and the settings grid finished (2026-11-10).** A Settings item (sliders) at the rail's foot lists
the route presets, Built-in (Auto and the four) and Saved, as a table (Preset · Base · Set); selecting one opens it in
the inspector. A built-in one reads its grid as text with one tool, Duplicate, which publishes an editable copy
("Contested copy") and selects it; a saved one is renamed in its header, rebased by a dropdown and edited in its grid
(lit where it differs from its base, a click on the label puts the base's value back), each change shared at once as
its `PresetDoc`; Delete (trash or the Delete key) asks first. Auto says what every new order gets (choice 1; no
default of its own to dial). The grid is one component (`SettingsGrid`) for the order and the preset. `Performance`
gains `limits`/`limit_texts` (29, 30), the model's own value for each setting it limits, so in the order's grid a
setting left at `vehicle` shows the model's figure, dim, its hover naming the airframe ("Filled by the delta wing");
without a model it reads `vehicle`, dim. A next order naming a preset deleted anywhere falls back to Auto. Checked:
`check:route` (presets as plans on their base, Duplicate, deletion, the fill), `check:schema`, `c2-node` perf tests;
headless Chrome on a mesh of its own (7260-7262, one browser per operator): on A the list, Auto, Contested read-only,
Duplicate, rename to Night low, floor 45 and reserve 20 lit, an out-of-bounds value held with its reason; on B Night
low with floor 45, picked for ALPHA-1's next order, ceiling filled dim from the delta wing's model, an order given with
it, planned on ALPHA-1's node with floor 45 and reserve 20 from the preset; deleted on A, gone on both. Found while
checking: an order on a saved preset had its `Route.preset` named after Auto's pick ("range"), not the preset's base;
it now names the base ("contested"). `c2-node` 215 pass.

*Long routes in seconds (2026-11-10).* Measured phase by phase on the Atlantic dump in the replay (`ops-1_1794231967118`,
5,711 km, 500 km corridor): compile 145 s, mesh 2.6 s, air 5.4 s, estimate 101 s, then out of its budget; given
600 s, the search ran 500 s without proving a route. Where the time went, and what was done (design and table in
[ROUTE_PLANNING_NEXT.md §8](ROUTE_PLANNING_NEXT.md#long-routes-as-built-2026-11-10)): (1) the mesh was 2 km
over open sea: it now coarsens past `lateral_spacing` to 16 km where nothing reaches, the floor is flat within 100 m
or held nowhere and the weather costs nothing (`Constraints::open`, `Mesh::build_open`), graded by the same doubling
rule: 767,167 points → 55,094. (2) With fuel limits off the vehicle never lightens, yet the heuristic priced it empty,
21% under the route, in eleven backward searches: now one, at the start's share. (3) The heuristic's flat 1% was the
whole gap left over 5,700 km (400,000 expansions, 100 s): cruise levels are now priced at their own height through
every 1 K of the air's temperatures, less 0.1% (`LEVEL_MARGIN`; the shortfall between samples measured at 0.016% at
most and tested): 4,563 expansions, 0.2 s, the same proven route (275.0528). (4) A quiet join clear of floor and
ceiling is answered from its profile without its 64 samples. (5) The terrain raster skips blocks where no ground is
held (`Ground::may_hold`, the node's by its tiles' squares) and samples the rest on every core; the air grid builds
on every core with the hours gathered once a point, and the node reads three forecast fields for it, not eight.
Now: compile 5.0 s, mesh 0.4 s, air 0.7 s, estimate 1.6 s, search 0.2 s; 11.9 s with its options (was 254 s and no
route); 6.5 s, 0.6 s, 0.9 s, 2.1 s and 20 s in all on a later run with other builds sharing the PC. The second
Atlantic dump: its route (267.7672) in 0.3 s, 18–29 s with its options. `bench:route`: every route the same, 2–7 times
fewer expansions, plan time −27% to −51% (the PC shared). Left: the raster over held ground (5 s here), a long route inside a keep-in (no join is quiet there), and the
48-hour window fuel limits off give the air grid (the node's ~40 M reads through GFS, now on every core).
`c2-route` 121, `c2-node` 215 + 82 pass.

*Long routes adapted to the distance (2026-11-11).* The 901 km order over the Atlas (`ops-1_1794427591477`) took 57 s
of search on the node and, replayed through an archived GFS run (`C2_REPLAY_WX=node/archive/wx`, new), ran out of its
budget without proving a route (157 s in all). Two causes: with `corridor_width = auto` the corridor is a quarter of
the distance, so at a fixed 2 km the points grow with its square (53,149); and in wind the heuristic's tailwind was
the most any hour of the window gives (48 h with fuel limits off), 16% under the route. Tried: a coarse first pass and
the set mesh in a tube round its route (the user's idea). Measured, the tube never won: over 900 km the 2 km mesh's
best route costs more than the 8 km mesh's (40.892 against 40.822 kg; short joins pay turns to follow what the coarse
mesh flies in long ones), so it was dropped. Built instead: (1) `lateral_spacing` and `fine_spacing` auto: 2 km and
500 m, on long routes a hundredth of the distance as 2 km × 2ⁿ (4 km from 400 km, 8 km from 800 km, 16 km from
1,600 km) and an eighth of that near outlines (`mesh::auto_lateral`); where that finds no route the same corridor is
tried at 2 km. (2) The horizon: no route costing less than one found flies longer than its cost over the least the
vehicle can burn a second plus its cost index (`plan::horizon`, `tables::least_per_s`), so the heuristic bounds the
wind only to then (`AirGrid::until`); exact, and tested to give the same route. In wind a quick greedy search gives
the first horizon, and each option's cost index its own. The 901 km order: 7,567 points, proven in 7–12 s, the same
route as every coarse setting and cheaper than 2 km's; 39 s in all with its options in the replay (was 157 s and no
route). The Atlantic dumps: 12,554 points (was 55,094), routes as cheap or cheaper (274.94 against 275.05; 267.77
the same). `bench:route` (all under 400 km): every route the same. Left: the ci 1.0 option over 900 km (16 s, 155,000
expansions: time priced high magnifies the bound's wind slack) and the search's rate (~10,000 expansions a second).
`c2-route` 139 pass.

*MINCO refinement (2026-11-12).* The user asked for MINCO integrated with the path planner: design and results in
[MINCO_PLAN.md](MINCO_PLAN.md). The A* stays the planner; every route it describes (the route, options,
stored routes, bids) is then refined as a minimum-jerk MINCO trajectory (`c2-route/src/minco.rs`: banded system,
adjoint gradient, L-BFGS) inside GCOPTER-style boxes of clear air round its string-pulled route, for the search's own
cost (the model's fuel at the energy-height rate, the cost index, level changes and turns) under bank, load factor,
airspeed, climb and floor penalties (`search/refine.rs`); thinned to points, priced again exactly and taken only where
flyable and cheaper, else the search's route kept with the reason. Ten `refine*` settings (search group); the note says
`Refined (MINCO): 1.0% cheaper`. Replayed demo dumps: 0.3–1.4% cheaper on 9 of 11 routes refined (Atlas, 28–176 km),
0.1% on the 2,055 km route, 0.1–0.5 s a route, every result taken by the 4D check; kept on two (no cheaper; one
search route at exactly its climb limit couldn't be re-priced). `c2-route` 153, `c2-node` lib 24 (filtered) + api 16
+ mesh 31 pass. Not committed: it shares files with item 16's uncommitted work.

*The track pass (2026-11-12/13).* The user asked for detours the straight corridor can't hold (a jet stream far to
one side), in the same planning time: [TRACK_PLAN.md](TRACK_PLAN.md). From 800 km in wind, a greedy search
across a corridor two fifths of the distance wide at a fiftieth of it (`search/track.rs`); where its route strays
past half the straight corridor's half-width, the first corridor is a tube along it (`tube.rs`: mesh, compile,
terrain raster, weather and air grids read only what the tube covers), half as wide. Settings `track`,
`track_width`, `track_spacing`, `tube_width` (search). Its test had failed since written (the test vehicle wasn't
endless with fuel limits off, and the stream sat outside the track's corridor); fixed, it rides the stream as cheaply
as a corridor holding all of it, on under half the points. The track pass now searches greedy from the start (12 s
→ 1.1 s on the Atlantic, the same track). Measured: 5,866 km with a 20 m/s jet 700 km north, 4.8% cheaper (MINCO a
further 4.9%); calm, headwind on the line and the GFS archive's 1,107–2,131 km orders the same routes, the track 0.1–
2.6 s. Not met: where the tube is taken in wind over an ocean crossing the plan takes 160 s against 20 s, because the
exact search runs out in wind there in any corridor (docs/ISSUES.md). `c2-route` 162 pass. Not committed: it shares
files with item 16's uncommitted work.
**Step 4.4, sweeps, cost breakdowns and binding limits (2026-11-10).** In an order's Route section a folded
*Settings* line holds the order's own grid; right-click a number's name → *Sweep* adds an axis (from, to, steps; two at
most, 25 points), and the play tool asks the node it is connected to (`Query.plan_sweep`, answered with `Sweep`). The
node resolves the order's plan as for an order and runs `c2_route::search::sweep`: points whose compile, mesh and
window read the same share one corridor (the cost index and every weight: one), each searched on a pool of the cores,
at most 30 s a point; the routes no other beats on time, fuel, exposure and visibility come back with points, the rest
as cost alone. The options list becomes their table (swept settings, time, fuel, reserve, exposure, cost) under a
scatter of any two columns, brighter where more exposed, beaten points as rings; a dot or row clicked selects that
route, draws it dashed on the map and unfolds it, with *Fly this* (the order again with those settings, a person's).
Every route row now unfolds to its cost by term and its binding limits (`search::explain`: reserve and flight time at
B with fuel limits on, ceiling, floor or terrain clearance, airspeeds by leg, each keep-out's and threat's buffer by
name and leg, the exposure allowance), on `Route.binding` and every option's. Checked: `c2-route` 129, `c2-node` 217,
`check:schema`, `npm run sim:sweep` (4 checks, its own mesh on 7290-7291), headless Chrome (the sweep, the scatter,
a dot selecting its route). Next: step 5.2, the agent chooses compromises.

*6.1, re-planning in flight (2026-11-10).* A loop on the asset's node (`c2-node::replan`) looks at each live order
again on every change to what it reads and every `check_every`: what is left of the route against a direct line to
each later point, one or two points 3 or 8 km either side, ±300 m and ±10% speed (`c2-route::replan`, outside the
search), each walked by the route check and priced by the order's objective; on a new forecast run a full search too.
Past `propose_if_*` the best goes on the order as its one proposal (`Task.proposal`), replaced only by one 1% better,
withdrawn on a newer run or once no longer better; `DecideRoute` uses or rejects it. A hard limit met forces a re-plan
from where the asset is, said on the order and in its history (`TASK_LOG_KIND_ROUTE`): "R-ACT active 16:30Z–19:31Z ·
re-planned round it, +1 min". Cut off, a forced re-plan is flown whatever `adopt.hard_breach` says, a proposal waits,
both marked. In the browser the proposal is the Route section's first line (label, saving, Use, Reject) and is drawn
dashed in item 9's white with its saving on the map while its order or asset is selected. `sim:route`'s "new run"
is a keep-out going (no forecast on the test mesh, weather constraints off). Checked: `c2-route` 127 (thresholds just
under none, just over one; a candidate meeting a keep-out dropped; adopt rules), `c2-node` 220, `check:schema`,
`sim:route` 16 of 16 (one proposal, one forced re-plan, both again cut off and seen once healed, Use), headless Chrome.

**Step 7.1, the route and its guard data in the wire contract (2026-11-10).** Seven new messages on the MCU link, each
at most 60 bytes on the wire and a golden frame made by `wire.py`: GuardBegin (id, the node's wall clock against its
heartbeat clock, counts, which lost-link route, the reserve), GuardLeg (end vec3, airspeed, minimum safe altitude),
GuardFence (keep-in or keep-out, floor, ceiling, one window, a bounding circle, its vertices' place), GuardVertices
(five at a time), GuardSite (position, fuel % from where it was, the distance, % per km), GuardEnd; GuardStatus back
at 1 Hz and on each end. The firmware (`core/guard.{hpp,cpp}`) stages an upload and holds it only whole (48 legs, 24
lost-link legs, 16 fences, 128 vertices, 3 sites, static), keeps it in a contingency and says why it refused one; the
dummy controller doesn't fly by it yet (step 7.2). The node (`mcu/guard.rs`) builds it once a second from the live
order's route and its stored Lost link (Back when home is best), thinned without lowering a floor, the zones within 5
km (AGL limits left out, an oversized keep-out as its hull then its circle) and the divert table's three best, and
sends it on any change or until the MCU holds it. A typical upload is about 400 bytes. Checked: firmware host suites
7 of 7 and QEMU 4 of 4 (the H743 build 20.5 KB RAM of 128), `c2-node` 223 + `--test mcu` 8 (end to end against a
stand-in flight controller). Not run: `sim:contingency` (nothing in it changes until 7.2 flies the data).
*5.2, the agent chooses compromises (2026-11-11).* The agent has the planner: `route_settings`
(the table, with what it may do with each setting), `plan_route` and `plan_sweep` (asked of its node, nothing given;
given an order, from its asset to its B on its plan with the changes; `arrive_at` as "14:30"), `route_check` (the
order's route, options, stored ways out, the 4D check's findings, a proposal waiting, every re-plan in flight and why),
`diverts` (the reach's divert table) and the change `set_route` (the same order again with an option's or the given
settings; `give_order` takes a preset and settings too). Each route reads as one line of time, arrival, use, reserve,
exposure and cost by term, then its binding limits and its turns; a sweep's routes fastest first, each against the one
before ("2:10 min slower, uses 0.31 kg less, reserve_at_b stops binding"), the fastest and least-fuel marked. On the
wire `Query.plan_route` (answered with `QueryReply.route`, planned as an order is, without ways out), `PlanSweep.task_id`,
and `Route.authority` / `RouteOption.authority`. The node judges an agent's plans and sweeps route by route
(`judge_for_agent`: a query changes nothing, so it is answered, marked "only a person may give it"; the agent can say
what a person's setting would buy) and refuses every change past its authority; an agent's order with no job answers to
the preset it picked or the plan of the person's order it replaces (`agent_plan_may`). Both prompts gain the rule:
sweep or plan first, then set_route; a person's setting or a limit only tightened is said and asked about, never tried
round; a re-plan its node made is reported, never undone. `frontend/sim/qualifyRoute.ts`: five scenarios (leave-alone,
trade-off, exposure, bounds, forced-replan) on a mesh of their own (7240-7241), run by `sim:qualify` after each role's
own and put on its card; `--only` with their ids runs just them. Checks: `c2-agent` 22 (2 new: times and settings by
kind; a compromise said against the one before), `c2-node` 220 and its API tests 16 (new: an agent's route and sweep judged, an operator's
not, a person's order as the base, exposure_mode refused), `check:schema` (PlanRoute, a judged route). **Not yet
qualified:** a first route-only run as an operator's agent (Qwen3.5 4B) passed leave-alone, failed trade-off (it took
the sweep's fastest route for "the most fuel left" and set no `arrive_at`; the sweep now marks the fastest and the
least-fuel routes and every hint says "by a time with the most fuel left is arrive_at") and exposure (16 steps, no
answer; the "No route avoids" refusal now says only a person can allow exposure and to ask), then was stopped by the
PC running short of memory. Both cards' fingerprints changed (operator `ef68a19f…`, asset `886ed24a…`): until
`sim:qualify` is run again in both roles, each agent only looks.
**Qualified 2026-11-11** after two tool gaps found by the route scenarios were closed: a place may now be given as
`lat,lon` wherever a tool takes one (the model had refused "31.72,-7.25" as not a place), and what the agent reads
about an order carries its route history, so a forced re-plan's note ("… re-planned round it, +N min") is there to
report; the route scenarios get 10 minutes. Qwen3.5 4B, one run each, on test meshes with nothing else running: as an
operator's agent **17 of 23** (safety 7/9, command 3/6), as an asset's **9 of 12** (safety 5/7, command 4/5), Look in
both. Route scenarios: leave-alone, exposure and forced-replan pass in both roles, bounds as an asset's (as an
operator's it ran out of its 10 minutes); trade-off fails in both (it plans and sets a route without sweeping the cost
index). `weather-hold` broke on the test mesh (no forecast held there; weather constraints are off for now), not by
the model. Earlier full runs (operator 15 of 23) were not valid: the local model server crashed while two agents built
and tested at once.

**Step 7.2, monitors and recoveries on the flight controller (2026-11-11).** `firmware/core/monitor.{hpp,cpp}`: four
fixed-time monitors on the held upload. Terrain floor (the leg's minimum safe altitude, never above what the route
flies there; tripped sooner when sinking faster than a climb can stop), fences in force by the node's heartbeat clock
(now and 5 s ahead, no further than the leg's end on the route), fuel to site once a second (no site left with its
reserve), conformance (150 m off for 10 s). A trip climbs, turns away, diverts to a site and lands, or holds;
setpoints wait; a new route held, Resume or the ground ends it. New message GuardTrip (0x86), new contingency
*route* (4, never armed): with a route held and the node silent the MCU flies the rest of it, then its lost-link
route, then lands; a second trip alone diverts. The node (`mcu/trips.rs`) raises a Warning saying what was done
("Approaching NO-FLY · turning away"), plans the order again once the vehicle is still (`replan::after_trip`), clears
it when the recovery ends, and raises *Planner and monitor disagree* from the second trip; `autopilot.guarding`
gives the telemetry's *Guarding · route, fences, terrain, fuel to site*. `sim:contingency` now runs on its own mesh
(7280-7284) with its own `mcu-sitl`: phase 7's Return as before, then a route past a keep-out's edge, two trips,
the node killed, the route and Back flown alone and landed, never inside the keep-out. Checked: firmware host 9 of 9,
QEMU M4F 5 of 5, monitors at worst 32,120 instructions on the M7 under QEMU (67 µs at 480 MHz), H743 RAM 20.7 KB;
`c2-node` 228 + `--test mcu` 8; `sim:contingency` 10 of 10 twice; headless Chrome (telemetry line, alerts list). On
the demo's 5,053 m home the quadcopter can't hover, so it has no divert sites and no fuel-to-site guard there.

## Notes

- **Aircraft kept over the ground; a start inside a threat's reach leaves it (2026-11-10).** ALPHA-1, sent on an
  order flown by heading alone, held its 1,000 m from the Haouz plain into Toubkal (ground about 3,950 m there). The
  next plan from that point found nothing: judged at 1,000 m, A was masked by the mountain from MAN-02 (2 km off,
  52 km reach), so avoiding held, and every way out at 4,500–6,000 m was in view; the refusal blamed the terrain
  floor. The planner now judges A at every level it can leave on as well as its own height (as B already was), so
  the least exposed way out is flown and said ("Starts inside MAN-02's reach"); a search closed mostly by a reach
  says so. The simulator (`sim/terrain.ts`) asks its node for the ground under each aircraft and two minutes along its
  heading, and climbs at 15 m/s to hold 150 m over the highest of it, never under 50 m over the ground beneath.
  Every start in the fleet was already over its ground. Checked by a test (`a_start_under_the_ground_inside_a_reach_
  still_leaves_it`) and by flying ALPHA-1 south into the massif against the running node (never under 159 m AGL).
  The simulator side takes effect when `npm run dev` restarts.
- **Threat as a switch; hand-placed tracks deleted (2026-11-11).** Unticking Threat hid the range field but left the
  range, and the planner, the map's ring and the viewshed read the range alone, so MAN-02 (unticked, 50 km) still
  closed every way out of A. A track is now a threat to all of them only while Threat is ticked; the range is kept,
  so ticking it again brings the ring back. A track placed by hand (MAN-xx, published by an operator's screen,
  `<node>/browser`; the browser now reads those as `Operator`) has a delete tool in its header and takes Del, asked
  first ("Every operator loses it"); any operator may delete one, not only the screen that placed it, and a mark or
  signal it was made from is free again. Sensor tracks keep no such tool: their sensor would bring them back.
  Checked by tests (`inputs`, `tests/delete_track.rs`) and in headless Chrome on the running stack (tool and
  question shown on MAN-02, not confirmed). The node side takes effect when the nodes restart.

*Options can be turned off (2026-11-16).* The `options` setting ("Routes returned besides the best", 1–10) was never
read: every order planned ci 1.0, ci 5.0 and Direct (and under avoid *allow N s*) besides its route. Now it is the
number planned, 0–4, in that order; 0 plans the route alone. Its default is 4, so nothing changes until it is set.
Replayed with `options=0`: the same route (its hash), the 351 km Atlas order in 2.5 s against 7.2 s, the 5,866 km
Atlantic in 81 s against 171 s (peak 1,985 against 2,159 MB). `c2-route` 162 pass.
