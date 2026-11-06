# Route and trajectory optimisers in shipping aviation systems (2020–2026): primary-source evidence

Scope: what algorithms actually run inside airline flight-planning engines, FMS and EFB optimisers, and NASA ground and airborne rerouting tools. This builds on `research_notes/Drone route planning state of the art/aviation_industry.md` and does not repeat it. It verifies or corrects that file from full texts, which I read and extracted locally:
- ATMOS 2016 (Blanco et al.), all 15 pages;
- ATMOS 2022 (Blanco, Borndörfer, Maristany de las Casas), all 15 pages;
- AIAA paper on the TAP architecture (Woods, Vivona, Henderson), all 13 pages;
- ICAS 2012 paper on DWR (McNally et al.), full text;
- Boeing patent US11081012B2, description.

Application target: a small turbojet VTOL delta-wing UAV. Its transferable details are marked "Transfer".

Corrections to the earlier background file:
1. The ATMOS 2016 "super-optimal wind" A* minimises *time* at *constant altitude and constant true airspeed*. It does not minimise cost, and it handles no vertical dimension.
2. The 3D problem with weight and fuel is NP-hard (ATMOS 2022). In practice it is solved with a label-setting Dijkstra/A* that is heuristic, not exact.
3. TAP's optimiser is confirmed as the AOP "pattern-based genetic algorithm" with manoeuvre templates.
4. DWR does not use graph search. It searches for one or two auxiliary waypoints with the CTAS autoresolver, then snaps them to named fixes.

## 1. Lufthansa Systems Lido/Flight 4D: the ZIB/Blanco algorithms

### Takeaway
The published ZIB–Lufthansa Systems algorithms are A* searches over the real airway graph. They have hand-built admissible potentials:
- **2D, time-dependent wind:** a backward search to each airport over per-arc travel-time lower bounds derived from "super-optimal wind". About 17–20× faster than Dijkstra.
- **3D, with weight and fuel:** an "idealized vertical profile" (IVP) step-climb potential applied to a lower bound on the remaining distance. 7–10× faster than Dijkstra and 30–40% faster than the earlier best heuristic.

Lufthansa Systems engineers co-authored the work and supplied the networks, weather and performance tables. The 3D problem is NP-hard, so production-style label setting is a heuristic that is near-exact in practice.

### Cited Findings
**Authorship and data**
- The ATMOS 2016 authors include two Lufthansa Systems GmbH staff, Anton Kaier and Swen Schlobach (Kelsterbach), alongside the ZIB authors Blanco, Borndörfer, Hoang, Schienle and Schlechte. Lufthansa Systems provided the graphs and weather prognoses; the 18,644 OD pairs are all flights recorded on flightradar24 in June 2015. — [Blanco et al., ATMOS 2016, OASIcs 54:12 (PDF)](https://drops.dagstuhl.de/storage/01oasics/oasics-vol054_atmos2016/OASIcs.ATMOS.2016.12/OASIcs.ATMOS.2016.12.pdf)

**ATMOS 2016 problem formulation (horizontal problem, HFPP)**
- **Objective:** minimise total flight time at constant altitude, which the paper says is then equivalent to fuel. The paper notes this variant "is often used in practice as a subroutine in sequential approaches for computing 4-dimensional routes". — [ATMOS 2016](https://drops.dagstuhl.de/storage/01oasics/oasics-vol054_atmos2016/OASIcs.ATMOS.2016.12/OASIcs.ATMOS.2016.12.pdf)
- **Network:** about 53,000 nodes and 330,000 arcs (2016), after contracting nodes with in-degree and out-degree of one. Average degree is above 6, against 2–3 for road networks. Optimal paths have fewer than 100 nodes and lie close to the great circle. Only about 1,300 airports are used commercially, so the set of possible targets is small. — [ATMOS 2016](https://drops.dagstuhl.de/storage/01oasics/oasics-vol054_atmos2016/OASIcs.ATMOS.2016.12/OASIcs.ATMOS.2016.12.pdf)
- **Wind model (exact travel-time function):**
  - Ground speed is vG = √(vA² − wC²) + wT, with crosswind wC = r·sin θ and tailwind wT = r·cos θ.
  - Arc time is T(a,τ) = d_GCD(a)/vG(a,τ), with wind held constant over the arc at its entry time τ.
  - Wind speed and direction are interpolated linearly between prognosis times, which are 3 h apart and cover a 30–45 h horizon.
  - The paper calls this "the industrial state-of-the-art in aeronautical computations".
  - FIFO is assumed.
  - Source: [ATMOS 2016](https://drops.dagstuhl.de/storage/01oasics/oasics-vol054_atmos2016/OASIcs.ATMOS.2016.12/OASIcs.ATMOS.2016.12.pdf)
- **Super-optimal wind:**
  - Split [t0, tN] into intervals of length Δ.
  - On each interval take the minimum |crosswind| and the maximum tailwind separately. The resulting imaginary vector gives a ground speed above any real one in that interval.
  - The arc lower bound is T̲(a) = d/max_k v̄G_k.
  - The extrema of (aλ+b)·sin(αλ+β) are found by case analysis on quadrants, with Newton's method for inflection points and roots.
  - Theorem 2: if airspeed ≥ 2 × the maximum wind, the ground-speed error is ≤ C_v·Δ, with C_v = vA(1+2π)/L, so the time error is linear in Δ.
  - Validation with Δ = 3 h: mean relative error 0.434×10⁻³ against brute force; less than 1 ms per arc; 5.61 s for the whole network on 20 threads; exact in about one third of cases.
  - Source: [ATMOS 2016](https://drops.dagstuhl.de/storage/01oasics/oasics-vol054_atmos2016/OASIcs.ATMOS.2016.12/OASIcs.ATMOS.2016.12.pdf)
- **Potential:** π_t(v) is the shortest path from v to airport t using the arc lower bounds T̲. It comes from all-to-one trees precomputed for every airport, which the paper notes is ALT with every airport as a landmark. In the static case the great-circle distance is used on the fly, with no preprocessing. — [ATMOS 2016](https://drops.dagstuhl.de/storage/01oasics/oasics-vol054_atmos2016/OASIcs.ATMOS.2016.12/OASIcs.ATMOS.2016.12.pdf)

**ATMOS 2016 results** (Xeon E5-2660 v3, single-thread queries, layers at FL290, FL340 and FL390)

| Case | Dijkstra | A* | Speedup | Comparison |
|---|---|---|---|---|
| Static | ~2.0 ms | 0.32–0.34 ms | ≈6× | CH 0.37–0.39 ms, but about 21 min preprocessing |
| Piecewise-linear time-dependent | 4.55 ms | 0.18 ms | 25.9× | Time-dependent CH (KaTCH): 2.94 ms query, 1.6× speedup, 97–467 min preprocessing |
| Exact time-dependent, super-optimal wind | ~101 ms | ~5.8–6.1 ms | ≈17× | — |

- Piecewise-linear approximations of the travel-time functions gave mean errors of 0.06–0.09% but up to 8.8–10.9% on individual paths, with 2.7–5% "bad paths".
- Contraction hierarchies are reported as performing poorly on airway networks.
- Source: [ATMOS 2016](https://drops.dagstuhl.de/storage/01oasics/oasics-vol054_atmos2016/OASIcs.ATMOS.2016.12/OASIcs.ATMOS.2016.12.pdf)

**ATMOS 2022 3D model**
- Each waypoint has one node per flight level. Each segment gives a cruise arc per level and a climb or descent arc for every pair of levels.
- A climb or descent must start at a waypoint and may end inside a segment.
- A propagation function τ(weight, time, arc) → (weight′, time′) carries the aircraft performance tables and the wind.
- The objective is to minimise fuel, w0 − wn.
- Source: [Blanco, Borndörfer, Maristany de las Casas, ATMOS 2022, OASIcs 106:1 (PDF)](https://drops.dagstuhl.de/storage/01oasics/oasics-vol106-atmos2022/OASIcs.ATMOS.2022.1/OASIcs.ATMOS.2022.1.pdf)

**ATMOS 2022 NP-hardness**
- A climb arc is flyable only below a weight threshold, because a heavy aircraft cannot reach the upper level within the segment. Example: an A340 at about 200 t needs about 150 km to climb from 5,000 m to 10,000 m, and each extra kg adds about 1 m.
- This one jump discontinuity is enough for a reduction from Exact Path Length.
- Consequence: Dijkstra-type label setting is heuristic, "but as this approach is efficient and produces excellent results, it is commonly used in practice".
- Source: [ATMOS 2022](https://drops.dagstuhl.de/storage/01oasics/oasics-vol106-atmos2022/OASIcs.ATMOS.2022.1/OASIcs.ATMOS.2022.1.pdf)

**ATMOS 2022 idealized vertical profile (IVP) potential**
- The potential is c_IVP(w, h, d, h0): the minimum fuel to fly distance d with no wind, starting at level h with weight w. The profile is a step climb (climb, cruise just long enough to become light enough for the next climb, repeat) up to the highest level that still allows a direct descent, then cruise, then descent.
- d is a backward-search lower bound on the remaining air distance using super-optimal wind.
- Proposition 4 proves it admissible and consistent under monotonicity assumptions on performance. Assumption 2 (the step-climb shape) "is prevalent, but not always satisfied" in the real tables.
- Speed comes from precomputation per aircraft only, independent of weather and OD:
  - for each pair of levels, the step-climb fuel, distance and start weight;
  - for each level, the maximum descent distance and the cruise-plus-descent fuel on a 1,000 kg weight grid, interpolated at query time.
- Source: [ATMOS 2022](https://drops.dagstuhl.de/storage/01oasics/oasics-vol106-atmos2022/OASIcs.ATMOS.2022.1/OASIcs.ATMOS.2022.1.pdf)

**ATMOS 2022 instances and results**
- Lufthansa Systems data: 410,387 waypoints, 878,884 segments and 232 flight levels. A naive graph would have over 95 M nodes and 47 G arcs, so it is generated dynamically.
- A320 tables were used for short haul (294 European OD pairs, 500–4,000 km) and A340 tables for long haul (202 pairs, 4,000–11,000 km).
- Take-off fuel is 1.2 × the Dijkstra burn.
- IVP was on average 7–10× faster than Dijkstra and 30–40% faster than "Single Descent", with a small consistency gap.
- Source: [ATMOS 2022](https://drops.dagstuhl.de/storage/01oasics/oasics-vol106-atmos2022/OASIcs.ATMOS.2022.1/OASIcs.ATMOS.2022.1.pdf)

**Prior state of the art: Knudsen, Chiarandini and Larsen (Univ. of Southern Denmark)**
- ECAI 2016: vertical optimisation of a fixed 2D route by A*. It also showed that FIFO fails under wind but Dijkstra is nearly always optimal in practice.
- CP 2017: traffic restrictions handled with multiple labels per node and altitude.
- CPAIOR 2018: "All Descents" and "Single Descent" 3D A*.
- In Single Descent, the per-segment bound is cruise at the optimal level with optimal wind and minimum weight. A backward 2D Dijkstra is corrected by a descent computed on the fly. It is neither admissible nor consistent but works very well in practice.
- Jensen, Chiarandini and Larsen, ATMOS 2017: free-route airspace.
- Source: [ATMOS 2022 related-work section and references 11, 13–15](https://drops.dagstuhl.de/storage/01oasics/oasics-vol106-atmos2022/OASIcs.ATMOS.2022.1/OASIcs.ATMOS.2022.1.pdf)

**ATMOS 2017 crossing costs**
- Blanco et al., "Cost projection methods for the shortest path problem with crossing costs". It handles complex overflight charges (per-country charges that depend on entry and exit) by reducing them to arc costs through a linear program. It "can be trivially combined" with the IVP A*. A ZIB report version exists, ZR 17-48.
- I saw only the summary in the 2022 paper, not the full 2017 text.
- Sources: [ATMOS 2022 ref. 3](https://drops.dagstuhl.de/storage/01oasics/oasics-vol106-atmos2022/OASIcs.ATMOS.2022.1/OASIcs.ATMOS.2022.1.pdf); [ZIB member page](https://www.zib.de/members/blanco)

**Thesis**
- Blanco Sandoval, "Optimization Algorithms for the Flight Planning Problem", FU Berlin, defended 13 Sep 2023, open access, DOI 10.17169/refubium-40665.
- ZIB says the methods are implemented in Lufthansa Systems' Lido/Flight 4D.
- Sources: [Refubium record](https://refubium.fu-berlin.de/handle/fub188/40944?show=full); [ZIB news](https://zib.de/news/marco-blanco-defends-thesis-fu-berlin)

**Scale (vendor)**
- About 120 airlines and more than 6,000 aircraft use Lufthansa Systems' flight planning.
- Philippine Airlines adopted Lido Flight 4D in September 2025.
- The Lido optimiser's internals are described in press only as "the so-called optimizer".
- Sources: [Runway Girl Network, Sep 2025](https://runwaygirlnetwork.com/2025/09/philippine-airlines-lufthansa-systems/); [Times Aerospace](https://www.timesaerospace.aero/news/technology/ethiopian-airlines-introduces-lidoflight-4d-into-its-system)

### Inferences
- The Lido pipeline is likely sequential: a 2D wind-optimal horizontal search, then a vertical pass, then iteration, in line with the HFPP "subroutine" remark. Over time it is moving toward a direct 3D label-setting A* with IVP potentials. The papers say only "used in practice as a subroutine"; they do not say Lido's production configuration is the IVP algorithm.
- Runtimes of milliseconds (2D) to sub-second (3D) on a global network let a dispatch system re-plan every flight on every forecast cycle.
- **Transfer to the turbojet delta-wing UAV:**
  - The super-optimal-wind bound carries over directly. Its error bound needs airspeed ≥ 2 × wind, which holds for a turbojet cruising at about 100–200 m/s but not for slow VTOL transition phases.
  - The IVP idea applies too. Precompute, per airframe and offline, a 1D table of "best possible fuel from (mass, altitude) over distance d". Use it as the A* heuristic in a 3D (lat, lon, level) graph with mass as a label resource.
  - A small turbojet's optimum altitude rises quickly as fuel burns (fuel can be a large fraction of take-off mass). That makes the step-climb or cruise-climb structure, and the NP-hard weight-dependent climb feasibility, even more pronounced than for airliners.

### Gaps
- I could not download the thesis PDF (Refubium returned HTTP 429), so its chapters on cost index, 4D speed and production details are unread.
- I did not read the 2017 crossing-costs paper in full.
- Citation counts were not retrieved; Google Scholar and Semantic Scholar were not reached.

## 2. Vertical-profile optimisation: DP and graph methods in patents and FMS

### Takeaway
The vertical profile is optimised by a shortest path on a small graph of candidate step points × flight levels. Boeing patents this with Dijkstra or Bellman-Ford over cost-curve intersections, and older patents use DP on a vertical grid. Certified FMS step-climb logic remains local, looking only 250–500 NM ahead.

### Cited Findings
**Boeing US11081012B2** (inventors Figlar, Garrido-Lopez and De Prins; priority 15 Oct 2018; granted 3 Aug 2021)
- It computes a cost curve per legal flight level along the route. The curves depend on weight, airspeed, wind and temperature.
- Candidate step points are the intersections of the curves. The route is split into segments, and the lowest-fuel level in each sets the weight carried into the next.
- Airspace restrictions are modelled by artificially raising cost, which creates more intersections.
- Graph nodes are the intersections. Level edges carry cruise cost. Vertical edges carry climb or descent cost from the performance model, minus the level cost not flown.
- It is solved with "Dijkstra's algorithm or Bellman-Ford", or by brute force.
- A trajectory-prediction engine supplies time and fuel per segment and level and returns the full predicted trajectory for display.
- The cost index sets the time/fuel weight in ECON mode, and long-range cruise mode minimises fuel. It uses actual and blended winds and temperatures and can be recomputed in cruise.
- No runtime or benefit figures are given.
- Source: [Google Patents US11081012B2](https://patents.google.com/patent/US11081012B2/en)

**Other patents and academic DP**
- US6148259A (DP on a vertical-plane grid) and US11257382 (the FMS 250–500 NM local horizon) are covered in the background file. — [US6148259](https://patents.google.com/patent/US6148259); [US11257382](https://patents.google.com/patent/US11257382)
- Hagelauer and Mora-Camino (EJOR 1998) used "soft" dynamic programming for on-line 4D trajectory optimisation in cruise on a fixed route, which is historical. De Jong (KNMI 1974) presented the first DP on a 3D graph, also historical. — cited in [ATMOS 2022 refs 6, 9](https://drops.dagstuhl.de/storage/01oasics/oasics-vol106-atmos2022/OASIcs.ATMOS.2022.1/OASIcs.ATMOS.2022.1.pdf)

### Inferences
- The Boeing method is effectively the IVP idea run in reverse. It prunes candidate step points with crossover points of the specific-range curves, then runs an exact shortest path on a graph of a few hundred nodes, which is trivial at run time. This design is attractive for on-board UAV use: compute fuel-flow per ground distance curves for each altitude from the wind and temperature forecast, intersect them, then run Dijkstra.

### Gaps
- I did not read the claims of US11081012 (the page was truncated).
- I found no primary Airbus, Honeywell, Thales, GE or Collins document on their FMS optimum-altitude or step-climb algorithm.

## 3. FMS ECON speed and optimum altitude given wind and temperature

### Takeaway
I obtained no primary FMS vendor documentation in this session. From patents, the FMS uses a performance model plus a cost index. ECON is a speed schedule that minimises cost per ground distance and is corrected for wind and temperature.

### Cited Findings
- **Boeing patent:** ECON mode uses the cost index to trade time against fuel, and LRC minimises trip fuel. The cost curves depend on weight, airspeed, wind and air temperature. — [US11081012B2](https://patents.google.com/patent/US11081012B2/en)
- **TAP:** it uses the host aircraft type's own performance tables in airline formats. There is "no pervasive industry standard format for cruise-phase performance data", so each installation needs adaptation. It optimises fuel, time or trip cost "according to a given Cost Index". — [Woods, Vivona, Henderson, AIAA (NTRS 20160010012)](https://ntrs.nasa.gov/archive/nasa/casi.ntrs.nasa.gov/20160010012.pdf)

### Inferences
- These come from optimal control and background knowledge; I did not verify them from a vendor source.
  - In cruise, ECON Mach minimises (fuel flow + CI′)/ground speed, where ground speed = TAS + along-track wind.
  - A headwind raises ECON Mach and a tailwind lowers it.
  - The optimum altitude maximises cost-adjusted specific range for the current mass. It rises about 1,000–2,000 ft per few percent of mass burned.
  - The FMS caps it with buffet margin and thrust limits, and the step climb is constrained to available flight levels.
- **Transfer:** for the UAV, compute an ECON schedule from its TSFC(Mach, altitude) and drag polar as a table indexed by (mass, altitude, wind component). This is one scalar CI per mission.

### Gaps
- I did not reach the Airbus "Getting to Grips with the Cost Index" or any Honeywell or Thales primary text in this session.

## 4. NASA TASAR / Traffic Aware Planner (TAP), and NASA Dynamic Weather Routes (DWR)

### Takeaway
- **TAP** is NASA's AOP engine repurposed. A trajectory generator plus a pattern-based genetic algorithm with manoeuvre templates searches once a minute for lateral, vertical and combined route changes that are free of conflicts with traffic, weather and special-use airspace. The changes use named waypoints only. Winds and temperatures come from NOAA RAP.
- **DWR** is a ground tool. It takes the CTAS Direct-To route as a reference, fixes weather and traffic conflicts by inserting up to two auxiliary waypoints with the CTAS autoresolver (minimum delay), snaps them to named fixes, and posts the result if it saves more than about 5 min. It runs on a 12 s cycle.

### Cited Findings
**TAP**
- **Architecture:** "The internal architecture and algorithms of TAP's main processor were derived from the NASA Autonomous Operations Planner (AOP)".
- **Search:** TAP adds "maneuver templates to the pattern-based genetic algorithm [refs 19, 20] to create the optimized route changes". It limits route changes to named waypoints, whereas AOP could use arbitrary latitude/longitude.
- **Objective:** it continuously probes candidate route changes, including altitude changes, that optimise fuel, time or trip cost (cost index) across the whole route, without creating conflicts with traffic, weather or special-use airspace.
- **Outputs:**
  - Lateral: up to two off-route named waypoints, then rejoining the route.
  - Vertical: a cruise-altitude change only.
  - Combo: an independent joint solution.
  - The pilot can set the maximum number of off-route waypoints (0, 1 or 2) and the objective.
  - A solution is never returned if it is in conflict or shows no saving.
- **Cadence:** Auto Mode searches once a minute. Outcomes are refreshed every 10 s, and a frozen solution is re-checked every 10 s.
- **Inputs:**
  - Avionics via the STAP feed.
  - ADS-B In traffic.
  - An External Data Server that downloads winds and temperatures aloft from NOAA's Rapid Refresh (RAP), FAA special-use-airspace schedules, and WSI convective polygons.
  - An ARINC 424 navigation database matched to the FMS cycle.
- **Operation:** above 10,000 ft only.
- Source: [Woods, Vivona, Henderson, "Traffic Aware Planner for Cockpit-based Trajectory Optimization", AIAA (NTRS 20160010012)](https://ntrs.nasa.gov/archive/nasa/casi.ntrs.nasa.gov/20160010012.pdf)
- **Unverified throughput:** a search summary says TAP processes about 400–800 candidates per minute and combines exhaustive search with the GA. I could not verify this in the full text. — [NASA CSAOB TASAR page](https://csaob.larc.nasa.gov/projects/tasar)

**DWR (ICAS 2012)**
- **Authors and title:** McNally, Sheth, Gong, Love, Lee, Sahlman, Cheng, "Dynamic Weather Routes: a weather avoidance system for near-term trajectory-based operations".
- **Built on:** CTAS 4D trajectory prediction, which uses 12 s Host radar tracks, flight-plan intent, NOAA Rapid Refresh winds (hourly) and aircraft performance models.
- **Weather:** MIT/Lincoln Lab CIWS (VIL and echo tops, a 2 h forecast at 5 min steps, refreshed every 5 min). CWAM converts it into 60%, 70% and 80% weather-avoidance-field polygons, each with a look-ahead time.
- **Step 1:** find flights where Direct-To to a downstream fix saves more than a trigger (for example 5 min, wind-corrected). The capture fix is the furthest flight-plan fix inside a 700 × 1,000 nmi limit rectangle, before the STAR, and at least 100 nmi from the destination.
- **Step 2:** probe the reference route against weather and traffic.
- **Step 3:** the CTAS autoresolver finds a minimum-delay reroute by inserting up to two auxiliary waypoints. Each candidate goes through the trajectory engine. Weather conflicts are resolved over a 60 min horizon and traffic over 12 min. The waypoints are expressed as fix-radial-distance.
- **Step 4:** snap the waypoints to named fixes within 25 nmi, keeping the minimum-delay conflict-free combination.
- **Step 5:** keep the route only if it saves more than the parameter (for example 5 min).
- **Step 6:** probe sector congestion.
- **Step 7:** post to a list ranked by savings, updated every 12 s.
- **Result:** about 10 min potential saving per flight for 171 flights (14 h over 5 convective days at Fort Worth Center).
- **Prior art:** the paper says related prior work used simulated annealing for weather reroutes.
- Source: [McNally et al., ICAS 2012 paper 366](https://icas.org/ICAS_ARCHIVE/ICAS2012/PAPERS/366.PDF)
- **Patent:** US9171473 covers DWR, keeping candidates that save more than a parameter number of minutes. — [Google Patents US9171473](https://patents.google.com/patent/US9171473)

### Inferences
- Neither NASA tool uses global graph search. Both use a local search over a few inserted waypoints, evaluated by a high-fidelity trajectory predictor and pruned by conflict probes. That suits tactical in-flight re-planning, where the existing route is a good seed and the solution must be easy to clear with ATC.
- The CTAS autoresolver is Erzberger's algorithm (an ICAS 2010 paper on conflict resolution and weather avoidance). This is background knowledge, not verified here.
- **Transfer:** a UAV node agent can run a TAP-like loop. Every minute, generate templated candidates (up to two waypoint inserts, a level change, or both) and evaluate each with its own trajectory predictor against fresh winds and keep-out volumes. Propose only those that are conflict-free and show a saving. This matches the project's "agent proposes, operator approves" design.

### Gaps
- I did not obtain the AOP genetic-algorithm papers (refs 19 and 20 of TAP; likely Vivona/Karr et al., AIAA 2006–2009), so the population, encoding and fitness function are unverified.

## 5. Ng, Sridhar and Grabbe (JACIC/JAIS 2014): wind-optimal routes with multiple cruise altitudes

### Takeaway
Citation: H. K. Ng, B. Sridhar, S. Grabbe, "Optimizing aircraft trajectories with multiple cruise altitudes in the presence of winds", *Journal of Aerospace Information Systems* 11(1):35–47, 2014. From the abstract as quoted in a patent, it computes minimum-time wind-optimal horizontal routes on several altitude planes and combines them with a fuel-burn model to produce fuel-optimal vertical profiles, trading time against fuel.

### Cited Findings
- The citation and the abstract's paraphrased content come from a patent document quoting it. A NASA preprint, JAIS_Ng_2014_01_Preprint.pdf, is listed on the Ames aviation systems site. — [USPTO patent 10037704 citing it](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/10037704)

### Inferences
- From background knowledge, not verified: the horizontal wind-optimal routes come from the Zermelo-type optimal-control heading law (calculus of variations, as in Jardin and Bryson's neighbouring-optimal wind routing). Dynamic programming then selects altitude changes between the precomputed planes. Related NASA Sridhar work combines calculus of variations and DP.
- **Transfer:** for a free-flying UAV off airways, "Zermelo per altitude plane + DP over planes" is a cheap alternative to grid A*.

### Gaps
- I did not read the full text and have no citation count.

## 6. Other vendors and "AI" claims (2024–2026)

### Takeaway
I found no primary evidence that any airline flight-planning engine replaced graph search or DP with machine learning. AI and ML appear in adjacent products (crew rostering, EFB plans) and in tail-specific performance models. Vendors describe their optimisers only as "optimization engine".

### Cited Findings
- **Lufthansa Systems:** the machine-learning claim attaches to its crew-management product ("machine learning and superior optimization" for rostering), not to Lido Flight 4D's optimiser. — [Runway Girl Network, Sep 2025](https://runwaygirlnetwork.com/2025/09/philippine-airlines-lufthansa-systems/)
- **NAVBLUE N-Flight Planning (Dec 2022):** it integrates EUROCONTROL NM services, and planning and filing can run automatically "with NAVBLUE's optimization engine working in the background" to find the optimal compliant route. No algorithm is disclosed. — [Airbus press release, Dec 2022](https://www.aircraft.airbus.com/en/newsroom/press-releases/2022-12-navblues-n-flight-planning-boosts-accuracy-and-efficiency-with)
- **Jeppesen ForeFlight (2026):** a report says the newly separate business plans to embed AI into EFBs for route calculation, weather interpretation and fuel. It is a plan, not a shipped capability, and the source is secondary. — [Pulse report, 2026](https://www.pulse.bot/aerospace/news/untangled-from-boeing-jeppesen-foreflight-bets-big-on-ai-c9f12484-f399-4a5a-82e5-0c9a445127ba/)
- **Jeppesen JetPlan:** enhancements to route optimisation for EUROCONTROL routing requirements (undated article). — [Aviation Week](https://aviationweek.com/business-aviation/jeppesen-upgrades-jetplan-flight-planning-engine)

### Inferences
- The likely real-world role of ML is to predict inputs: tail-specific fuel factors, ATC-acceptable routes, taxi and holding times. The optimiser stays an exact or near-exact graph search over the airway network.

### Gaps
- I found no primary algorithm documentation for Sabre, PPS, SITA, NAVBLUE, Jeppesen JetPlan, Boeing FliteDeck Advisor, Airbus OptiFlight or Skywise, or military mission planners (JMPS) in this session.
- I retrieved no citation counts.
