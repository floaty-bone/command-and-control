# Search-based and sampling-based route planners for aircraft and UAVs in wind, weather, terrain and airspace

Scope note: about 20 tool calls. Primary sources were read for the ENRI airline graph-search paper (Brown et al. 2019, full text), Chakrabarty & Langelaan 2013 (full text), Duan et al. 2024 (HTML), the OMPL planner list, and the Börndorfer et al. 2026 abstract. Everything else comes from search snippets of the named papers. Items marked "background knowledge" were not checked against a source in this session. The report writer should treat them as standard textbook facts that still need a citation, or drop them.

## 1. Graph search (A*, anytime and incremental variants, any-angle, time-dependent, airline 4D grids)

### Takeaway
On a fixed grid or graph, wind and time-varying cost go straight into the edge weights. Airline wind-optimal routing has done exactly this for decades, using dynamic programming or Dijkstra over a lat/lon mesh. Exact time-dependent search stays polynomial only when the FIFO ("no overtaking") property holds, and wind on a forward-only mesh normally respects it. Head-to-head UAV benchmarks in 3D consistently find A* beating RRT and RRT* on runtime and path length at moderate scale.

### Cited Findings
- ENRI (Japan) built a dynamic-programming wind-optimal trajectory optimiser. It searches lateral profile (downrange and cross-track), altitude and airspeed, takes its costs from BADA 3 and gridded NWP data (wind, temperature, geopotential), and minimises a cost-index blend of fuel and time. It can take "several hours for long duration flights" and makes ATM constraints hard to apply, so it is not used for operational plans — [Brown, Hirabayashi, Wickramasinghe, APISAT 2018 / LNEE 459, 2019](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/Brown2019_Chapter_AGraphSearch-BasedTrajectoryOp.pdf)
- ENRI's practical alternative models the north-Pacific free-route area as a mesh of nodes 1° in latitude by 5° in longitude, bounded by a polygon:
  - Each node connects only to nodes in the two adjacent longitude columns, so the route only moves forward and there are no direct N/S edges.
  - Restricted airspace is a polygon in which no mesh is generated.
  - Gateway points join the mesh to ATS routes.
  - Dijkstra runs with fuel or flight time as the edge "distance", and the aircraft state is integrated at 10 points along each edge.
  - Weather is JMA GSM data at 0.5°. Only a single forecast time is used, with no time interpolation yet — [Brown et al. 2019](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/Brown2019_Chapter_AGraphSearch-BasedTrajectoryOp.pdf)
- Runtime of that prototype, in Python/numpy on a Mac Mini (i5 2.8 GHz): mesh generation takes about 2 minutes, and each minimum-fuel or minimum-time search takes under 6 s. Planned next steps were time interpolation across forecasts, climb and descent, time constraints at nodes, and "heuristically-guided A*" to speed things up — [Brown et al. 2019](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/Brown2019_Chapter_AGraphSearch-BasedTrajectoryOp.pdf)
- Operational oceanic tracks (PACOTS, user-preferred routes) are built on a grid of points at 1° latitude by 5° or 10° longitude — [Brown et al. 2019](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/Brown2019_Chapter_AGraphSearch-BasedTrajectoryOp.pdf)
- A patent for a "multi-dimensional route optimizer" describes lateral-route optimisation by DP over a rectangular grid laid over origin and destination. It notes that grid size trades computation time against the range of routes considered, and that a grid that is too small forces the route onto its boundary — [US patent 6266610](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/6266610)
- A NASA study uses a minimum-travel-time wind-optimal DP on a lat/lon grid tailored to each flight — [NASA NTRS 20060021457](https://ntrs.nasa.gov/api/citations/20060021457/downloads/20060021457.pdf)
- The University of Reading solves fuel-minimal, free-time routing with the Hamilton–Jacobi–Bellman equation on a discretised state space, varying heading and airspeed — [Transportation Research Part D, 2023, Reading repository](https://centaur.reading.ac.uk/110952/8/1-s2.0-S1361920923000573-main.pdf)
- A 4D (Haneda–Fukuoka) DP trajectory optimisation was presented at ICAS 2012 — [ICAS 2012 paper 910](https://icas.org/ICAS_ARCHIVE/ICAS2012/PAPERS/910.PDF)
- Time-dependent shortest paths:
  - A thesis on airway-network routing turns no-wind routing into an ordinary shortest-path problem and time-varying wind into a time-dependent shortest-path problem (TDSPP). It also checks whether wind instances satisfy FIFO — [ZIB thesis (opus4.kobv.de)](https://opus4.kobv.de/opus4-zib/frontdoor/deliver/index/docId/6404/file/main.pdf)
  - FIFO means arrival time at an arc's head never decreases as departure time from its tail increases. Under FIFO, waiting at a node never helps, and the time-dependent shortest-path problem can be solved in polynomial time. In non-FIFO networks it is NP-hard, unless unrestricted waiting is allowed, in which case the network converts to an equivalent FIFO one — [search-result summaries of TDSP literature, e.g. Carleton (Dehne et al.)](https://people.scs.carleton.ca/~dehne/papers/1-61.pdf), [optimization-online 2019](https://optimization-online.org/wp-content/uploads/2019/02/7083.pdf)
  - In one flight-route data study, assuming FIFO "remains a good heuristic choice" — [ZIB / flight TDSP literature as above](https://opus4.kobv.de/opus4-zib/frontdoor/deliver/index/docId/6404/file/main.pdf)
- Wind-aware A* variants for UAVs:
  - Selecký et al. (2013) use "Accelerated A*" with wind so that only states the UAV can reach are generated. The wind appears constant — [IJARS 2013](https://doaj.org/article/096cd3e0a0bd4754ad7f66a17fdd0433)
  - WA-LPA* (Drones, Dec 2025) poses time-varying wind plus obstacles that appear during flight as energy-optimal planning on a time-varying graph. It uses a wind-informed cost and heuristic inside Lifelong Planning A* (incremental replanning) — [MDPI Drones 9(12):850](https://www.mdpi.com/2504-446X/9/12/850)
  - Multi-Step A* (Wu et al., IEEE TSMC-B 2010) is 4D (x, y, z, t) A* with segments of variable length, angle and speed. The authors argue that geometric any-angle methods such as Theta* do not find optimal paths in that setting — [search summary, TSMC-B 2010](https://search.isc.ac/inventory/49/2905752.htm)
  - Multi-objective 4D planning notes that under wind a fine track-angle resolution matters, because coarse angle sets give suboptimal paths with spurious turns — [multi-objective 4D vehicle motion planning (QUT)](https://typeset.io/pdf/multi-objective-four-dimensional-vehicle-motion-planning-in-3addmp9zaj.pdf)
- Benchmarks of A* against sampling planners:
  - Zammit & van Kampen (AIAA SciTech 2020), real-time 3D UAV planning: A* gave shorter paths and faster computation than RRT in all scenarios, and the gap widened as complexity grew. Both reached 100% success with suitable parameters — [TU Delft repository](https://research.tudelft.nl/en/publications/comparison-of-a-and-rrt-in-realtime-3d-path-planning-of-uavs)
  - Cheriet et al. (arXiv 2508.16515, 2025), cluttered 3D urban maps: A* led on computational efficiency and path quality, and RRT* was the most balanced. The study is simulation-only and has no wind — [arXiv 2508.16515](https://arxiv.org/html/2508.16515v2)

### Inferences
- For a C2 tool planning A to B over tens to hundreds of km, the airline pattern transfers directly: a forward-only mesh along the great circle, NWP wind and forecast time on the edges, and Dijkstra or A* in seconds. Restricted zones become removed nodes or edges, and hazards become edge penalties. Because the edges only go forward and the vehicle's airspeed is fixed, FIFO normally holds, so a time-dependent label-setting search (Dijkstra/A* with arrival time as the label) stays exact.
- Time-dependent wind adds no state dimension if speed is fixed and FIFO holds: time is simply carried along as the label. A true 4D state (with speed or loiter choices) is only needed when waiting or speed control is allowed.
- Background knowledge, not verified this session:
  - ARA* (Likhachev et al. 2003) gives anytime, bounded-suboptimal solutions.
  - D* Lite (Koenig & Likhachev 2002) repairs plans incrementally when edge costs change, which suits a forecast update or a new NOTAM.
  - Theta* and Lazy Theta* (Nash et al. 2007/2010) give any-angle paths on grids, which avoids grid-aligned zigzags.
  - Jump Point Search (Harabor & Grastien 2011) speeds up only uniform-cost grids, so it does not apply once wind makes the cost anisotropic.

### Gaps
- I found no public description of the algorithms inside commercial airline flight planners (Lido/Lufthansa Systems, Jeppesen, Boeing, SITA). Only academic and patent DP and graph formulations were found.
- I found no primary benchmark that measures ARA*, D* Lite, Theta* or JPS on wind-field UAV problems.

## 2. State lattices, hybrid A*, motion primitives, Dubins and Dubins-in-wind

### Takeaway
For fixed-wing aircraft, the minimum-time path in steady wind is made of straight segments and trochoidal (max-rate turn) arcs. This is the McGee–Hedrick and Techy line of work. Closed-form and classification-based solvers for it now exist (2023–2024). These local planners serve as steering functions or edges inside lattice, tree or RRT* planners. Time-varying wind breaks the closed forms.

### Cited Findings
- Minimum-time paths in steady wind consist only of straight lines and trochoidal segments (Techy et al.). Rysdyk earlier showed that a constant-rate turn in steady wind is a trochoid in the inertial frame — [summaries in arXiv 2306.11845 / 2412.04797](https://ar5iv.labs.arxiv.org/html/2306.11845), [arXiv 2412.04797](https://arxiv.org/html/2412.04797v1)
- Techy, Woolsey and Morgansen: "Planar path planning for flight vehicles in wind with turn rate and acceleration bounds" is a simple way to generate candidate minimum-time paths between given start and end points and headings — [IEEE listing](https://search.isc.ac/inventory/49/3026969.htm)
- McGee, Spry and Hedrick addressed trajectory planning in wind. A Texas Tech paper generalises their work to minimum-time Dubins paths in a time-varying wind field — [TTU paper](https://www.math.ttu.edu/~rvenkata/Papers/controlpaper_1.pdf)
- Existing methods iterate over every candidate trochoidal path type and pick the fastest, which "can be computationally slow". A 2023 paper classifies the Dubins set to avoid this — [arXiv 2306.11845](https://ar5iv.labs.arxiv.org/html/2306.11845)
- A 2024 paper gives closed-form solutions for minimum-time Dubins airplane (3D) paths in steady wind — [arXiv 2412.04797](https://arxiv.org/html/2412.04797v1)
- Chakrabarty & Langelaan (ACC 2013) built a kinematic tree with explicit time for planning in 4D (time- and space-varying) wind:
  - Nodes hold position, time, heading, airspeed and cost. Motion primitives are precomputed and use Δt = 120 s.
  - A continuous-turn primitive lets the aircraft gain altitude with little horizontal motion.
  - The tree is shown to be resolution complete, inheriting the property from RC-RRT. The authors explain resolution completeness as "if a path exists then a tree of sufficient resolution will find it".
  - The wind field is a 0.44 km horizontal reanalysis at 15-minute intervals over central Pennsylvania, with ridge lift and mountain wave, for a glider.
  - Node selection is greedy (energy altitude divided by distance to goal). It is fast, but it can hit dead ends.
  - The authors note that arrival-time fields cannot be used here because there is no guarantee of reaching the goal from a given start time — [Chakrabarty & Langelaan, ACC 2013](https://www.aero.psu.edu/avia/pubs/ChaLan13.pdf)
- Motion primitives in an SST planner have been used for energy-harvesting fixed-wing aircraft in 3D. They run faster at some cost in solution quality — [arXiv 2311.10915](https://arxiv.deeppaper.ai/papers/2311.10915v1)

### Inferences
- A lattice or hybrid A* with heading-discretised primitives (straight, max-rate turn, climb, descend) suits the turbofan VTOL delta in cruise and the helicopter, with the wind-corrected (trochoidal) primitive as each edge. For hundreds of km, Dubins-level detail is only needed near the endpoints and around obstacles. The en-route part can stay on a coarse point-mass graph (see section 5).
- Background knowledge, not verified: hybrid A* (Dolgov et al., DARPA Urban Challenge, 2008/2010) and state lattices (Pivtoraiko & Kelly 2009) are resolution complete and resolution optimal with respect to the primitive set.

### Gaps
- I found no closed-form minimum-time Dubins solution for time-varying wind. The TTU paper addresses the problem, but I did not read its method in detail.

## 3. Eikonal, fast marching and ordered upwind methods (anisotropic cost)

### Takeaway
Wind makes travel cost depend on direction, so plain (isotropic) fast marching is not exact. Ordered upwind methods solve the anisotropic static HJB equation in a single pass with a proof of optimality. They have been applied to wind-optimal aircraft paths, including on the sphere for long routes. A March 2026 paper adds error control near cut loci. These methods assume a stationary (time-invariant) wind field.

### Cited Findings
- Ordered upwind methods (Sethian & Vladimirsky) approximate the viscosity solution of static HJB equations and are tailored to anisotropic optimal control, where running cost depends on position and velocity direction — [Girardet et al., ICARCV 2014 (HAL)](https://hal-enac.archives-ouvertes.fr/hal-01129968/file/ICARV.pdf)
- Girardet, Lapasset, Delahaye & Rabut (ICARCV 2014) apply OUM to wind-optimal aircraft paths with obstacles. The method carries an optimality proof. The model is 2D, steered by heading at constant airspeed. It uses an Eulerian discretisation to avoid the per-node local minimisation of Alton's semi-Lagrangian scheme, and it is extended to spherical coordinates for long paths — [HAL 01129968](https://hal-univ-tlse3.archives-ouvertes.fr/hal-01129968)
- Alton & Mitchell, MAOUM (J. Sci. Comput. 2012), is a single-pass method with precomputed stencils for static convex HJ equations. It was tested on robot navigation with wind and obstacles — [Springer s10915-011-9512-4](https://springerlink.bibliotecabuap.elogim.com/content/pdf/10.1007/s10915-011-9512-4.pdf)
- A DSTO (Australia) report reviews OUM with a view to routing military aircraft through hostile environments — [DSTO / DTIC ADA582449](https://apps.dtic.mil/sti/pdfs/ADA582449.pdf)
- Börndorfer, Jocas & Weiser (arXiv 2603.11830, March 2026) use an eikonal/HJB approach to find a continuous globally optimal free-flight trajectory in a stationary wind field. Discretisation error near cut loci can make the solver pick a merely locally optimal route. The authors use finite-element error estimates to build a trust region around cut loci, which guarantees uniqueness for destinations far enough from them — [arXiv 2603.11830](https://arxiv.org/abs/2603.11830)
- Anisotropic fast marching combined with currents and wind has been used for unmanned surface vessels (Song et al., OCEANS 2015; Ocean Engineering 2017) — [UCL Discovery](https://discovery-pp.ucl.ac.uk/id/eprint/1534628)
- Anisotropic FMM has been used in 3D for Mars rovers and beats isotropic FMM there — [UC3M](https://roboticslab.uc3m.es/journal_publication/anisotropic-fast-marching-method-applied-path-planning-mars-rovers/)
- Fast Marching Square (FM²) has been used for UAV missions with a flight-level constraint over terrain. It handles terrain and obstacles but not wind — [UC3M e-archivo](https://e-archivo.uc3m.es/entities/publication/f27120aa-eba0-481d-a641-8fd0e843bbaf/full)
- When wind speed is of the same order as airspeed, the space is strongly anisotropic. CEAS GNC 2022 extends FMT* to high anisotropy and nonlinear kinodynamic constraints for soaring aircraft — [CEAS-GNC-2022-032](https://eurognc.ceas.org/archive/EuroGNC2022/pdf/CEAS-GNC-2022-032.pdf)

### Inferences
- The eikonal family gives a whole value function (cost-to-go from every point) in one pass. This makes an excellent admissible heuristic for A* or an optimiser warm start, and allows instant re-query from any position. Its weaknesses are the stationary-wind assumption, no turn-radius constraints, and memory proportional to the grid size. For a quadcopter whose airspeed is comparable to the wind, anisotropy is extreme, which favours OUM over isotropic FMM.

### Gaps
- I found no fielded UAV system that uses OUM or FMM for wind routing. I also found no runtime figures for OUM on aircraft-scale grids.

## 4. Sampling-based planners (RRT family, BIT*/AIT*/EIT*, FMT*, SST, OMPL) in wind, 3D/4D and dynamic hazards

### Takeaway
OMPL is the standard implementation, and its planners carry asymptotic-optimality or near-optimality guarantees for path-length costs only. Wind-aware fixed-wing work (ETH ASL group) uses RRT* or informed RRT* in OMPL with Dubins-airplane edges and WRF wind. It reports 30–60 s planning budgets on a laptop CPU and 11–13% energy savings. Sampling planners handle time-varying wind awkwardly: time becomes a state dimension, or a space-time planner such as ST-RRT* is needed.

### Cited Findings
- OMPL's guarantees, as stated on its planners page:
  - Asymptotically optimal: RRT*, BIT*, AIT* and EIT*. BIT*, AIT* and EIT* are also anytime.
  - Asymptotically optimal with the number of samples fixed in advance: FMT*.
  - Asymptotically near-optimal: SST, LBTRRT, SPARS and SPARS2.
  - ST-RRT* is a bidirectional time-optimal planner for space-time.
  - Multilevel planners (QRRT*, QMP*) are probabilistically complete if their abstractions are admissible.
  - Control-based (kinodynamic) planners: RRT, SST, EST, KPIECE, PDST and Syclop.
  - The page warns that optimality is not guaranteed for objectives other than path length — [OMPL planners](https://ompl.kavrakilab.org/planners.html)
- Duan et al. (arXiv 2404.02077, 2024): energy-optimised planning in non-uniform wind with fixed-wing UAVs.
  - The planner is RRT*, in OMPL inside ROS, with a modified cost and motion model. It follows a ground-relative Dubins airplane path and solves for air-relative velocity; a path is infeasible if ground speed goes negative or the air-relative flight-path angle exceeds its limits.
  - Real wind fields come from WRF with 5 nested domains, from 9 km (ERA5-driven) down to 111 m.
  - Planning budget is 30 s for synthetic fields and 60 s for real ones, on an Intel i7-8565U, which the authors describe as comparable to onboard computers.
  - Results: 11–13% less energy than time-optimal plans, with 12–30% longer flights. Shortest-distance paths had infinite cost in both real cases because they flew into unsafe downdrafts — [arXiv 2404.02077](https://ar5iv.labs.arxiv.org/html/2404.02077)
- Earlier work by the same group (arXiv 1712.03608) is an OMPL framework running RRT* and informed RRT* with Dubins-airplane primitives over octomaps or 2.5D height maps, with online 3D wind prediction in complex terrain. The wind-aware planner always produced collision-free paths, while shortest paths often hit terrain once wind was accounted for — [arXiv 1712.03608](https://arxiv.org/pdf/1712.03608)
- An ETH master's thesis (2016) on kinodynamic Dubins-airplane planning in OMPL found that RRT* beat batch-sampling planners on its test cases. This rests on snippet-level evidence only — [summary](https://n.gst.elementfx.com/dl/path-planning-for-fixed-wing-unmanned-aerial-vehicles)
- Informed RRT* behaves like RRT* until it has a first solution. It then samples only inside the prolate hyperspheroid defined by start, goal and the current cost, and prunes the tree — [arXiv 1712.03608 description](https://arxiv.org/pdf/1712.03608)
- FMT* has been used to compute wind-aware travel costs between task locations for multi-UAV informative planning in 2D wind fields. The resulting paths line up with the wind — [arXiv 1610.01303](https://arxiv.org/pdf/1610.01303)
- Chakrabarty & Langelaan: RRT is probabilistically complete with no optimality guarantee, and RRT* was designed for static environments. Their time-explicit tree avoids the costly nearest-neighbour sorting of RC-RRT — [ACC 2013](https://www.aero.psu.edu/avia/pubs/ChaLan13.pdf)
- A 2026 wind-aware gliding paper notes that kinodynamic RRT* ensures feasible descent paths but is computationally heavy for real-time use — [arXiv 2605.15619](https://arxiv.org/pdf/2605.15619)
- Earlier fixed-wing work near terrain mostly assumed no wind or uniform wind — [Duan et al. 2024](https://arxiv.org/abs/2404.02077)

### Inferences
- In 2D or 2.5D cruise routing, deterministic graph search usually wins over sampling: it is fast, repeatable, exact on its graph, and simple for time-dependent costs. Sampling pays off in high-dimensional kinodynamic or terrain-hugging 3D problems, such as low-level fixed-wing flight through mountains or soaring. Repeatability matters for a C2 operator, because the same inputs should give the same route, and RRT-family planners are random unless seeded.
- Background knowledge, not verified: BIT* (Gammell 2015/2020), ABIT* (Strub & Gammell 2020), AIT* and EIT* (Strub & Gammell 2020–2022), and FMT* (Janson et al. 2015) are the 2015–2022 state of the art for optimising sampling. SST (Li, Littlefield & Bekris 2016) is asymptotically near-optimal without a steering function, which matters when no Dubins-in-wind closed form exists.

### Gaps
- I found no benchmark comparing BIT*, AIT* or EIT* against grid A* on wind-field UAV routes of hundreds of km.
- I found no fielded long-range UAV that uses RRT* for en-route planning.

## 5. Multi-resolution and hierarchical planning for long routes

### Takeaway
The standard approach is coarse global search followed by local refinement. Wavelet multi-resolution cell decompositions (Tsiotras group) and wind-adaptive cell resolution (Gao et al.) are the main published variants. Airline practice is itself hierarchical: a coarse 1°×5° mesh with gateways joining ATS routes.

### Cited Findings
- Tsiotras and Bakolas use wavelet decomposition to build multi-resolution cells and search hierarchically. The online variant keeps high resolution near the vehicle. They argue that plain "coarse path then refine" does not fully exploit the hierarchy — [Georgia Tech DCSL ECC 2007](https://dcsl.gatech.edu/papers/ecc07c.pdf), [ECC 2007b](https://dcsl.gatech.edu/papers/ecc07b.pdf)
- Gao et al.: a multi-resolution planner for miniature air vehicles in which wind distribution and distance to obstacles set the cell resolution, finest where wind changes sharply — [BUAA / search summary](https://search.isc.ac/inventory/49/569572.htm)
- Hierarchical MAV planning with 3D local multi-resolution obstacle avoidance plans globally on a coarse map and refines on board as sensors gather data — [VDE ISR 2014](https://www.vde-verlag.de/proceedings-en/453601087.html)
- The ENRI mesh uses 1° by 5° nodes (roughly 20–30 NM spacing, depending on latitude) for trans-Pacific routes — [Brown et al. 2019](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/Brown2019_Chapter_AGraphSearch-BasedTrajectoryOp.pdf)

### Inferences
- A suitable pattern for routes of hundreds of km:
  1. Run a coarse time-dependent A* on a corridor mesh (a few km spacing), with wind, hazard-cost and no-fly masks.
  2. Refine near hazards, terrain and endpoints with a lattice or Dubins-in-wind, or hand off to a local optimiser.
  3. Repair with D* Lite or LPA* when forecasts or zones change.

  The wind's own resolution, for example a GFS grid of about 25 km (background knowledge), means a finer global grid gains little en route.

### Gaps
- I found no recent (2022–2026) paper that evaluates hierarchical, wind-aware UAV routing at the 100+ km scale.

## 6. Search seeding continuous optimisers (quadrotor and fixed-wing)

### Takeaway
Fielded quadrotor planners (HKUST Fast-Planner, ZJU EGO-Planner and GCOPTER/MINCO) all pair a search front end with a gradient-based trajectory optimiser. For example, Fast-Planner uses kinodynamic A* followed by B-spline optimisation. Planning takes milliseconds, and mapping dominates the onboard compute. These planners are local, sensing-range systems, not A-to-B routing over hundreds of km.

### Cited Findings
- EGO-Planner reported 0.81 ms planning time against Fast-Planner's 3.29 ms plus 4.01 ms for its ESDF, because it drops ESDF maintenance. That is more than an order of magnitude less computation at comparable smoothness — [EGO-Planner, arXiv 2008.08835](https://arxiv.org/pdf/2008.08835)
- In Loquercio et al. ("Learning High-Speed Flight in the Wild"), Fast-Planner took 65.2 ms per frame in total, the highest latency among the baselines. The authors' own method took 41.6 ms sensor-to-plan on a Jetson TX2 — [arXiv 2110.05113](https://arxiv.org/pdf/2110.05113)
- FlightBench (2024) found that mapping is the most expensive stage for optimisation-based planners, especially onboard, and that Fast-Planner's mapping is longest because it builds an ESDF. Computation time limits maximum flight speed — [arXiv 2406.05687](https://arxiv.org/pdf/2406.05687)
- ENRI considered genetic algorithms or other metaheuristics as a hybrid to cope with search-space size when adding vertical and speed dimensions — [Brown et al. 2019](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/Brown2019_Chapter_AGraphSearch-BasedTrajectoryOp.pdf)

### Inferences
- The search-then-optimise pattern carries over to long routes: graph search finds the corridor (the topology, such as which side of a storm cell to pass) and an optimiser smooths speed, altitude and timing within it. This keeps the global-optimality benefit of search and the dynamic feasibility of optimisation. For the quadcopter, an EGO-style local planner would sit under the route planner for obstacle avoidance near the ground.

### Gaps
- I found no fixed-wing long-range example in this session of an A* seed followed by NLP or optimal control in wind. Such work exists in airline TBO research, but I did not retrieve it.
- GCOPTER/MINCO timing on embedded hardware was not found.

## 7. Memory and runtime on embedded hardware

### Takeaway
Sparse evidence. Laptop-class CPUs are described as "comparable to onboard" for 30–60 s RRT* wind plans. A Jetson TX2 runs local quadrotor planning in tens of ms. A Python Dijkstra over an oceanic mesh takes under 6 s on a desktop.

### Cited Findings
- RRT* in wind, 30–60 s on an i7-8565U, described as comparable to onboard computers — [Duan et al. 2024](https://ar5iv.labs.arxiv.org/html/2404.02077)
- Jetson TX2: 41.6 ms sensor-to-plan for a learned planner, and 65.2 ms per frame for Fast-Planner (the hardware for that figure is not stated in the snippet) — [arXiv 2110.05113](https://arxiv.org/pdf/2110.05113)
- Python Dijkstra on the Pacific mesh: under 6 s per search, and about 2 minutes to generate the mesh — [Brown et al. 2019](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/Brown2019_Chapter_AGraphSearch-BasedTrajectoryOp.pdf)
- Chakrabarty & Langelaan precompute motion primitives specifically to cut tree-expansion cost — [ACC 2013](https://www.aero.psu.edu/avia/pubs/ChaLan13.pdf)

### Inferences
- A compiled A* over a corridor graph of 10^5–10^6 nodes fits comfortably in the memory of a Raspberry Pi or Jetson (on the order of tens of MB) and should run in sub-second to seconds time. This is inference, not measured. The NWP wind cube, not the graph, is likely the larger memory item. MCUs (autopilots) are suited only to following waypoints and Dubins-in-wind path segments, not to global search.

### Gaps
- I found no published measurements of A*, D* Lite or BIT* runtime and memory on a Raspberry Pi or Jetson for UAV route problems with wind.
