# The track pass: a wide coarse search first, then the corridor along its track

Asked for on 2026-11-12. On a long route the corridor is too narrow for the detours pilots fly: crossing the
Atlantic, airliners go hundreds of kilometres off the great circle to ride a jet stream or to keep out of one. Today
the corridor is a quarter of the distance and at most 500 km wide (±250 km), so on the 5,700 km Atlantic order it
is 1 : 11. It also widens only when **no** route is found, never because a better one might lie outside it. The
planner can't know a detour is worth flying.

The user's constraint: **the same planning time, no more compute.**

## The idea

Plan in two passes, as airline flight planners and the North Atlantic track system do.

1. **The track pass: wide and coarse.** A search across a corridor about half the distance wide (±1,400 km on the
   Atlantic), on a uniform mesh about an eightieth of the distance apart (64 km on the Atlantic), through the
   forecast sampled at half that. Jet streams are hundreds of kilometres across and the global models a node holds
   are 13–25 km apart, so a 64 km mesh loses nothing that decides a detour. It answers one question: is it worth
   going round, and which way?
2. **The tube: the fine pass along that track.** Today's corridor, with today's mesh, but bent to follow the
   track pass's route instead of the straight line A–B. Everything fine stays as it is: the mesh refined round
   zones, storm cells, threats and terrain, the compile, the heuristic, the horizon, the options.

## Why the compute stays the same

- **The track pass is small.** About 3,000 points on the Atlantic (64 km apart, 2,900 km wide), against 12,554 in
  today's corridor. Its compile reads the terrain at a coarse sample and its air grid is sampled at half its own
  spacing (32 km, not 10 km): about a fifteenth of today's samples per square kilometre.
- **The tube is no bigger than today's corridor.** Same width rule, same spacing. What it costs to compile, mesh,
  sample and search scales with its area, and a tube has the same area whichever way it bends. Its box in the frame is
  bigger when it bends, so the terrain raster, the weather grid and the air grid skip everything outside the tube
  (and a margin): they read only what the tube covers.
- **Nothing changes where nothing is gained.** Where the track runs within a quarter of today's half-width of
  the line, the plan is today's, exactly, on today's straight corridor. Routes under 400 km (no long mesh), and
  calm air, skip the track pass altogether. `bench:route` must stay the same, route for route.
- **It can only add.** If the tube finds no route, the plan goes on to today's corridors as before.

## Steps

Each step is built, tested and benchmarked before the next. `bench:route` runs after each (every dump route the
same); the long cases are timed in release.

### Step 1: A benchmark that can show a jet stream

There is no Atlantic forecast held (the archive covers 25–40°N, 15°W–0°), and the Atlantic dumps were lost.

- `replay` takes `C2_REPLAY_JET=off_km,mps,half_km`: a synthetic jet stream, a band of wind along A→B (a
  tailwind for mps > 0, a headwind below 0) whose core is `off_km` left of the line (negative is right), falling
  evenly to nothing `half_km` either side. The same at every height and hour.
- A hand-made dump for an Atlantic order, Marrakech to New York (`frontend/dev/meshes/atlantic_synthetic.json`:
  the meta and no outlines or ground).
- **Baseline**, before any change, in release: the synthetic Atlantic with a tailwind jet 700 km north of the
  line, a headwind on the line, and calm; the long dumps through the archive's GFS (1,106 km, 2,055 km, 2,131 km);
  `bench:route`.

### Step 2: The tube

The corridor becomes a band round a polyline, the **spine**, in the A–B frame. A spine of just A and B is
today's corridor, to the bit.

- `mesh::Spec` gains the spine. `Builder::inside` and the cell test measure the distance to the spine, not
  to the segment A–B. The cells are walked over the spine's box grown by half the width.
- `Constraints::compile` takes the spine (as `compile_tube`; `compile` stays the straight one). `area` is the
  tube's box; `in_corridor` measures to the spine. The terrain raster and the weather grid skip blocks outside the
  tube grown by the terrain radius and a cell (`Raster::build` gets a predicate beside `Ground::may_hold`).
- `AirGrid::build_tube`: the cell size a parameter, and points outside the tube, grown by two cells, not
  sampled (NaN, which every read already treats as not held). The tails bound only what is held, and every
  join the search reads is within the tube.
- `refine`'s own `in_corridor` asks the compile's.
- Tests: a straight spine builds today's mesh, compile and air, node for node and sample for sample; a bent spine's
  mesh holds only points within half the width of it; the air grid holds what the tube needs.

### Step 3: The track pass

- `track::Track`: the coarse corridor and its route. Its width is half the distance (`track_width`, auto), its
  spacing 2 km × 2ⁿ, the largest no more than an eightieth of the distance (`track_spacing`, auto), and uniform:
  `fine_spacing = lateral_spacing`, no refinement (small things are the tube's to go round).
- Its compile: the plan's own params, but the terrain read every eighth of its spacing and a leg sampled every
  sixteenth (not every 125 m: a 64 km join would take 512 samples). The weather grid at its spacing.
- Its air: sampled every half of its spacing.
- Its search: the plan's settings (the same cost index, cost terms and limits) with a share of the budget
  (`TRACK_SHARE`, 15%), greedy where the exact search runs out.
- The spine: the route's points in the frame, simplified (Douglas–Peucker to a quarter of the tube's half-width),
  A and B kept.
- `Plan::track`: what it took and found, and the report says it ("Track · 2,900 km wide · 64 km · 3,105 points
  · found, 690 km off the line at most · 1.2 s").

### Step 4: Into the plan

- In `plan_with`, before the widths: on a long route (auto spacing past 2 km), with `track = auto`, wind held and
  `corridor_width` auto, the track pass runs.
- If its route strays from the line by more than a quarter of the first width's half (`TUBE_MIN_OFF`), the tube
  is built along it, the first width wide (`tube_width`, auto), and searched as a corridor is today (the horizon's
  quick search, the greedy retry, the short-spacing retry). If that finds a route, it is the plan, and its corridor
  is the one every option searches across. If not, the widths as today.
- Settings, all **search**, free to the agent: `track` (auto, off), `track_width` (km, auto), `track_spacing`
  (km, auto), `tube_width` (km, auto). The sweep's corridor shape holds them.
- Tests: a jet 600 km to one side of a 3,000 km route: the plan rides it, cheaper than today's corridor's
  route; in calm air, the plan is today's; a long route with the jet on the line is today's.

### Step 5: Measure

The step 1 baseline again: time phase by phase (track, compile, mesh, air, estimate, search) and route cost.
Success: the synthetic Atlantic with the jet off the line finds the detour and is cheaper; every other case the
same route and within today's time (± noise); `bench:route` the same.

### Step 6: Docs

PROGRESS.md, ROUTE_PLANNING_NEXT.md (long routes), this plan's results.

## Risks

- **A narrow gap the track can't see** (between keep-outs, a pass through mountains): the track goes round, the
  tube follows it, and the route is longer than it needs to be. Kept small by only taking the tube when the track
  strays a quarter of today's half-width: a route that stays near the line is planned exactly as today.
- **Where the track is wrong, the tube is wrong.** The track is planned through the same forecast and the same
  cost, at a coarser spacing. A detour it misses at 64 km would be one under ~100 km, which today's corridor
  already holds.
- **The terrain at a coarse sample may miss a peak.** The track's cruise levels may be wrong over mountains; the
  tube's compile reads the terrain at full resolution, so the route itself is never wrong, only where its tube is.

## Results (2026-11-13)

Steps 1–4 built as planned, with these differences from the text above: the track's corridor is two fifths of the
distance (`TRACK_WIDTH_SHARE`), its spacing a fiftieth (`TRACK_PER_LENGTH`), it runs from 800 km (`TRACK_MIN_M`), the
tube is half the straight corridor's first width (`TUBE_SHARE`) and is taken past half its half-width
(`TUBE_FROM_SHARE`). The track pass searches greedy (inflation 3) from the first: it only has to say which way round,
and in wind the exact search never finished in its share (12 s on the Atlantic, then the greedy found the same track
in 47 expansions); now 1.1–2.6 s in all.

The step 4 test (`the_track_pass_finds_a_jet_stream_the_straight_corridor_cannot_reach`) had failed since it was
written: its vehicle wasn't endless (fuel limits are off, and the node makes the model endless then; the delta wing
can't fly 1,000 km on its charge, so neither plan found a route), and its stream (160–280 km north) was mostly outside
the track's ±200 km. Now its stream is 130–230 km north. The tube's route rides it at 160 km, 1.65% cheaper than the
straight corridor's, and as cheap as one straight corridor 500 km wide holding the whole stream (72.045 against
72.058, exact searches both), on 1,730 points against 3,866. A test added for the stream on the line
(`with_the_stream_on_the_line_the_plan_is_the_straight_one`): the track runs, no tube is taken, the same route.

Measured in release, through `replay` (the PC shared with the running demo, so walls are ±30%):

| Case | Track off | Track on |
| ---- | --------- | -------- |
| Synthetic Atlantic (5,866 km), calm | 282.14, 18 s | the same route; track skipped (calm) in 0.1 s |
| Same, 20 m/s tailwind jet 700 km north | 282.14 (the line: the jet is outside), 20 s | **268.71, −4.8%**, rides the jet 704 km north; MINCO a further 4.9%; **160 s** |
| Same, 20 m/s headwind on the line | 375.70, 152 s | the same route, 154 s; track 64 km off, no tube |
| GFS archive, 1,107 km | 54.727 | the same route; track 1.9 s, 64 km off |
| GFS archive, 2,051 km | 96.772 | the same route; track 2.6 s, 32 km off |
| GFS archive, 2,131 km | 100.995 | the same route; track 2.4 s, 96 km off |

The ci 1.0 option over 2,051 km differs between runs with the track off too (200.01, 201.47, 202.32): it runs out of
its budget, so it is noise. A 40 m/s jet is past the delta wing's 25 m/s wind limit (flown only because
`weather_constraints` is off; MINCO refuses to price it), so the benchmark uses 20 m/s.

**Not met: the same planning time where the tube is taken in wind.** Over 5,866 km in wind the exact search runs
out of its budget in any corridor (the headwind case does on the straight one) and the greedy retry answers: 150–160
s. The tailwind case was 20 s before only because the jet lay outside the straight corridor, where the air is calm and
the heuristic tight. That is the heuristic's slack in wind over very long routes (docs/ISSUES.md), not the tube's
size (7,252 points against 12,850). `bench:route` couldn't run: its references (`dev/meshes/bench`) are gone; the
straight tube is checked to be today's corridor point for point by the tests instead.
