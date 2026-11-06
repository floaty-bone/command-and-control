# Route planning: research and discussion record

Everything found and decided while planning roadmap item 15, kept so each step can come back to it. The plan is
[ROUTE_PLANNING_PLAN.md](../../plans/ROUTE_PLANNING_PLAN.md).

## What is here

| File | What it is |
| ---- | ---------- |
| [../ROUTE_PLANNING_SURVEY.md](../ROUTE_PLANNING_SURVEY.md) | **The survey (current).** Round 2, 2026-11-06, centred on the turbojet delta wing. Favours primary industry sources and highly cited peer-reviewed work, gives citation counts and says what was read in full. Eight architectures (A–H), three mixes, 14 open questions |
| [survey-round-1.md](./survey-round-1.md) | Round 1, 2026-11-06. Superseded: the round 2 survey lists its corrections (section "What changes from the earlier survey"). Kept for its wider drone and uncertainty coverage |
| [notes-round-1/](./notes-round-1/) | Six research notes behind round 1: optimal control, search and sampling, uncertainty and learned planners, aviation industry, drone practice, performance and compute |
| [notes-round-2/](./notes-round-2/) | Six research notes behind round 2: airline and FMS engine internals (full texts), military jet and cruise-missile planning, landmark literature with citation counts, jet performance, full-text verification of round 1, onboard autonomy and assurance |

Each note lists its sources inline, and separates cited findings from inferences and gaps. When a step needs a
number or a method, the note is the place to check it, not memory.

## The findings, in short

**How the problem is posed.** Not as one objective function. Every fielded system decides in this order:

1. **Hard feasibility.** Can B be reached with reserve, clear of terrain and of forbidden volumes in space and time?
2. **A few discrete choices.** Turn points, altitude bands, one or two inserted waypoints, a landing site.
3. **The physics inside each choice.** Each candidate is flown through the forecast and the performance model.
4. **One ranking scalar the operator sets.** A cost index, minutes saved, exposure seconds or a merit score. Hard
   limits always come first.
5. **Re-plan on every new forecast or event.** Adopt the new plan only past a benefit threshold.

Even the airline version is NP-hard once climb feasibility depends on weight (Blanco et al., ATMOS 2022), so
production engines use near-exact heuristic label setting.

**What industry ships** (round 2 notes, read in full unless marked):

- **Lufthansa Systems Lido/Flight.** Time-dependent A* on airway networks, with a "super-optimal wind" lower bound:
  per arc and time interval, the least crosswind with the most tailwind (ATMOS 2016). It is 17–26× faster than
  Dijkstra. The bound holds when airspeed is at least twice the wind. The 3D version uses an idealised vertical
  profile heuristic, 7–10× faster than Dijkstra (ATMOS 2022). ZIB says the engine plans about 40% of the world's
  flights.
- **Boeing step-climb patent (US 11,081,012).** Candidate step points are where per-level cost curves cross.
  Dijkstra or Bellman-Ford then runs on a small graph of levels × points.
- **NASA TASAR (TAP).** A pattern-based genetic algorithm over templated changes: up to two waypoints, a level
  change, or both. Run every minute, advisory. It saved 38.9 gal a flight on Alaska's 737s.
- **NASA Dynamic Weather Routes.** Not a graph search. Every 12 s it tests a direct route plus up to two inserted
  waypoints against storm probability shapes, and posts only past a benefit threshold.
- **Garmin Autoland (US 10,114,381).** A hard filter, then a weighted merit table over runways, then a template
  route. NASA's Emergency Landing Planner: hybrid A* on a tangent graph, a ranked list within 10 s.
- **Military.**
  - The Collins patent (US 11,640,765) describes 4D A* with exposure-time threat cost and lazy terrain-mask
    checks, then a genetic algorithm to meet fuel and time, on a limited mission computer.
  - Sparse A* (Szczerba et al., IEEE TAES 2000) adds leg-length and turn limits.
  - Planners in the Voronoi-graph line (Bortoff; McLain & Beard) search a graph, then refine.
  - MBDA FastTrack (2026) ranks routes by the share of the flight hidden by terrain.
- **Run-time assurance.** Auto-GCAS (F-16, F-35) and NASA's EVAA monitor architecture led to ASTM F3269: simple
  verified monitors check the complex planner and hand over to a simple recovery.

**What the literature ranks** (round 2, citation counts from Semantic Scholar/OpenAlex):

- **General planners:** A* (14k), RRT* (6k), fast marching (3.7k), Dubins (3.4k).
- **Fixed-wing-in-wind work** is cited ten times less: Techy & Woolsey trochoids, Bry et al., Lolla level sets.
- **No top-venue paper from 2022–2026** does long-range global routing for jet-speed fixed wing. The methods for it
  have not been superseded.
- **Quadrotor planners don't transfer:** minimum snap, EGO-Planner, MINCO, Swift.

**What is specific to the small turbojet delta wing** (estimates; no public part-throttle or altitude data exists for
any micro turbojet):

- **Altitude dominates range.** Sized to hover, the engine cruises near idle low down, where its fuel per unit
  thrust is about 4.5× worse (JetCat P80 data). Specific range at 6–10 km could be 2–3.5× sea level. Airliners gain
  1–3.5%.
- **Hover is expensive.** One minute of hover costs about 20 km of cruise fuel.
- **Mass falls 30–50% with fuel,** so it is a label in the search, and cruise-climb is favoured.
- **The turn radius is small at our speed:** about 190 m at 57 m/s and 2 g, about 590 m at 100 m/s.
- **Wind can be half the airspeed.** That breaks NASA's linearised wind routing and the super-optimal bound's
  guarantee.
- **The best-range speed rises into a headwind.**

## What we discussed (2026-11-05 to 06)

**The user's direction, in their words:**

- "proper aviation grade path planning, with optimisers that account for temperature, wind and the drone's own
  data; whatever is the state of the art" (2026-11-05)
- "it could be not an optimization of an objective function at all … please look for yourself"
- "search more deeply … what state of the art is used in the industry … papers with high peers and high
  recognition first … this will be used mostly for our turbojet powered delta wing"
- "it's ok to pull different architectures. we can go through them and decide the best or do a mix of them"
- "we will have cases of contested missions. with altitude limits and also no fly zones … but other cases where
  we want to maximise range and therefore relax constraints to a mix 1 style … a plan to have all options
  available depending on the constraints of the mission"
- "don't shy off giving settings. to dial to fine desires. there will be an llm choosing compromises. so expose to
  it and to the operator interesting sets of hyperparameters … as opposed to just giving 3 options"
- "break it down into pieces so we implement each step thoroughly"

**Graph search, explained.** Yes, it is Dijkstra, with two changes.

- **The mesh.** The graph is a mesh of points (latitude, longitude, altitude band) about as fine as the weather
  grid. Edges are legs between neighbours, removed while they cross terrain or an active no-go volume.
- **Costs depend on arrival time.** As the search grows from A, each node carries the time (and fuel) at which it is
  reached. When the search tries the next leg, it reads the forecast wind and temperature there at that time and
  flies the performance model along it:

  ```
  reach node n at 10:42 with 61% fuel
    → leg n→m: forecast wind at m's height for 10:42, air density there
    → choose the airspeed that is cheapest into that wind (from the performance tables)
    → leg takes 3.1 min, uses 2.4% fuel
    → reach m at 10:45 with 58.6%
  ```

This is exact as long as leaving later never means arriving earlier (FIFO), which essentially holds for wind; it
is how airline engines work. Plans below the reserve are dropped: it is a shortest path with a resource limit.

- **A\*.** A\* adds an estimate of the remaining cost, so the search heads for B. The best estimate is a backward
  Dijkstra from B over the forecast.
- **The contingency map.** Run the same backward search from every landing site too, and from anywhere on the route
  it says whether home or a divert is still reachable.
- **Refinement.** Near endpoints, terrain and storm edges the legs become flyable pieces (turn radius, climb rate),
  and the flight controller's tracking smooths the rest.
- **The open question.** Once airspeed and altitude are chosen per leg, does FIFO still hold? If not, the search
  carries speed or time in the state (slower). It is tested on archived forecasts in step 4.1.

**Optimal control versus the MPC.** Same mathematics, two scales.

- **The MPC (the firmware's).** Optimal control solved over a few seconds, re-solved 10–100 times a second, on the
  full dynamics, with the wind held constant at the current estimate. It flies the route. Nothing in item 15
  changes it.
- **"Optimal control" in the survey (architecture E).** The whole flight on a point-mass model through the forecast:
  the classic Zermelo heading problem and Erzberger's fuel-optimal climb–cruise–descent (the basis of the cost index
  and ECON speed).
- **Its use here.** Mostly offline, building each airframe's tables (best speed, climb schedule, transition and
  hover cost), which the graph search looks up.
- **Later, perhaps.** An NMPC path follower on the companion was flight-tested at 10 Hz on a Jetson (arXiv
  2512.24326). It is an option for later, not part of this item.

**What contested planning does** (public sources only):

- **Threat reach as 3D volumes**, masked by terrain for line-of-sight sensors.
- **Cost by exposure seconds**, not by mere presence.
- **High-low-high profiles.** For a turbojet the low legs are expensive, so they are priced honestly.
- **Airspace control measures**: volumes with floor, ceiling and active times.
- **Time on target.**
- **Ingress, egress, lost-link and abort routes** planned and stored before entry.
- **Simple verified monitors** guarding an untrusted planner.

**Decisions made in the discussion:**

- **The architecture.** Mixes 1 and 2 of the survey, as one planner whose behaviour is set by mission profiles.
  Mix 3 (level-set reachability) is deferred to a benchmark.
- **Settings.** Profiles are presets of a full, exposed set of settings, not a few fixed options. The operator and
  the agent can dial every one, within the bounds the operator's authority sets.
- **Exploring trade-offs.** By sweeping settings and returning the non-dominated set, with each route's cost
  broken down by term and its binding limits named, so an LLM can reason about the compromise.
- **The MPC** stays as the execution layer. The monitors of architecture H go on the STM32H743.
- **The eight choices (2026-11-06).** The user took every recommendation, and asked that step 2.1 list the full
  vehicle data (engine map, idle thrust, store drag and release, VTOL hover margin and transitions, limits,
  navigation accuracy, radar cross-section, battery for the rotorcraft), each with a placeholder.
