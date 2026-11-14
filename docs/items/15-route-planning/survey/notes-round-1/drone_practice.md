# Drone route planning in practice: fielded and near-fielded UAV planners (2020–2026)

Scope note: about 20 search/fetch calls. Primary sources were used where reachable (ArduPilot/PX4 docs, Zipline newsroom, NASA NTRS, DARPA, ASTM store pages). Public detail on commercial and military routing algorithms is thin, and that is a finding in itself. Items marked "[prior knowledge, unverified]" come from background knowledge that I could not re-source in this session. The writer should treat them as leads, not facts.

## UTM / U-space: how planners produce and deconflict 4D volumes

### Takeaway
UTM deconfliction is strategic and volume-based. A planner turns a route into an "operational intent" made of overlapping or contiguous 4D volumes. USSs check intersections in space and time through a discovery service (InterUSS DSS) before flight. Tactical conflicts are explicitly out of scope. NASA's TCL4 tests showed the concept works but is imperfect: an 89.7% aggregate USS pass rate, and roughly 95% of operations strategically deconflicted.

### Cited Findings
- ASTM F3548-21 (UTM USS Interoperability) defines four roles: (1) Strategic Coordination, made up of Strategic Conflict Detection and Aggregate Operational Intent Conformance Monitoring; (2) Conformance Monitoring for Situational Awareness (CMSA); (3) Constraint Management; (4) Constraint Processing. — [ASTM F3548-21](https://store.astm.org/f3548-21.html)
- The F3548-21 safety case (Appendix X4) is limited to strategic deconfliction. The standard claims this cuts midair collision probability by about 2–3 orders of magnitude, with off-nominal event rate and participation as the key variables. It does not address tactical conflicts and takes no position on which strategic conflicts are allowed. — [ASTM F3548-21](https://store.astm.org/f3548-21.html)
- An operational intent is one or more overlapping or contiguous 4D volumes, and a single operational intent may hold many 4D volumes. — [arXiv 2110.02260, drone open-source ecosystem overview](https://arxiv.org/pdf/2110.02260); [DroneUp ADR-0137 on segmenting flight intents](https://droneup-product-docs.pages.dev/docs/adrs/shared/ADR-0137-segmenting-flight-intents/)
- InterUSS is a Linux Foundation project (contributors include Wing, Uber, Airmap), Apache 2.0 licensed. Its DSS implements the Discovery and Synchronization Service from multiple ASTM standards. — [interuss/dss GitHub](https://github.com/interuss/dss)
- The DSS does not store entities' precise 4D volumes. It stores references, and USSs exchange the details peer to peer. Subscriptions to a 4D volume give push notifications when that airspace changes. — [InterUSS DSS concepts (fork)](https://github.com/fmo00/dss/blob/master/concepts.md)
- Trust caveat: the DSS trust model relies on participating USSs behaving correctly. — [arXiv 2511.02171](https://arxiv.org/pdf/2511.02171)
- EU U-space (Implementing Regulation 2021/664): the operator submits a UAS flight authorisation request to its USSP before each flight, then requests activation when ready to fly. USSPs must ensure the operation is free of intersection in space and time with other concurrent operations. — [SKYbrary: Regulation 2021/664](https://skybrary.aero/articles/regulation-2021664-u-space-regulatory-framework)
- A SESAR 2024 paper identifies the resulting trade-off: either authorisation is delayed until close to take-off, or conflicts are handled in ways that raise scalability concerns. — [SESAR SIDs 2024 paper 030](https://sesarju.eu/sites/default/files/documents/sid/2024/papers/SIDs_2024_paper_030%20final.pdf)
- In a research description, a Flight Authorisation Service denies requests whose 4D plans overlap already-authorised ones (first come, first served). The AMC/GM has a section on "arrangements in case of conflicting UAS flight authorisation requests". — [preprints.org U-space FAS paper](https://www.preprints.org/frontend/manuscript/f1d2506fb6e66b63925b6428e4989e50/download_pub); [Drone Alliance Europe comments on NPA 2021-14](https://dronealliance.eu/wp-content/uploads/2023/06/DAE-comments-NPA-2021-14-150322.pdf)
- NASA UTM TCL4 (2019): the aggregate pass rate across all USSs and flight days was 89.70%, which failed the overall minimum success criteria. Twenty Measures of Performance were defined. — [NASA/TM-2020-220462 (Rios et al.)](https://ntrs.nasa.gov/api/citations/20200000531/downloads/20200000531.pdf)
- A NASA strategic deconfliction report from the test-site flights found current UTM protocols could strategically deconflict about 95% of operations. — [Unmanned Airspace](https://www.unmannedairspace.info/?p=9071)
- TCL4 Corpus Christi: more than 419 live and 647 simulated flights. The UTM system handled traffic management well. The main problems were RF interference on UAS control links, GPS errors near tall buildings, and microweather in urban canyons. Nevada TCL4: more than 300 flights with 8 live rotorcraft and 5 USSs. — [Unmanned Airspace TCL4 results](https://www.unmannedairspace.info/uncategorized/utm-can-manage-high-density-drone-operations-results-of-nasa-trials/); [NASA NTRS 20190030786](https://ntrs.nasa.gov/api/citations/20190030786/downloads/20190030786.pdf)

### Inferences
- In practice the planner's output contract is a list of 4D volumes, not a polyline: segment the route, buffer each segment by navigation error plus wind drift, and add a time window. Wider volumes are safer to conform to but more likely to conflict, so volume sizing is the main design lever. This is consistent with DroneUp's ADR on segmenting intents.
- Weather, wind and terrain hazards are not part of the UTM deconfliction core. They enter as constraints (Constraint Management/Processing) or sit with the operator's own planner.
- The TCL4 lessons (urban GPS error, RF, microweather) argue for bigger conformance buffers in urban and terrain-complex areas.

### Gaps
- I could not read the F3548-21 text itself (paywalled), so exact volume-construction rules, accuracy requirements and priority rules are not quoted here.
- FAA UTM ConOps v2.0 and the FAA Part 108 BVLOS NPRM (2025) handling of strategic deconfliction were not fetched.
- InterUSS's "monitoring" test suite (USS qualifier) was not reviewed.

## Commercial operators (Zipline, Wing, Amazon, Matternet, Skydio, DJI, eVTOL)

### Takeaway
Operators publish little about their routing algorithms. What is public points to three patterns. The fleet itself senses wind (Zipline infers it from vehicle dynamics). Go/no-go and availability are weather-gated before the flight (Amazon hides drone delivery at checkout in bad weather). Routes are pre-surveyed corridors and delivery points rather than free-space search (Amazon). Strong-wind behaviour is handled by vehicle margin and avoidance, not by optimisation alone.

### Cited Findings
- Zipline: Zips have no wind vane. Wind is inferred from measured position, velocity, orientation and acceleration. By 2020 the fleet had collected more than a billion data points (wind, temperature, pressure) at about 100 ft AGL, whereas most climatological data is at 10 m. — [Zipline newsroom](https://www.zipline.com/newsroom/how-zipline-turned-its-aircraft-into-flying-weather-stations)
- Zipline improved its flight software, tuned propulsion to climb faster in downdrafts, and upgraded route planning so Zips can fly around or through storms. Avoiding gust fronts (with up- and downdrafts of about 50 mph) became a top priority after meteorologist John Celenza joined in 2020. The stated next step is real-time rerouting: a few kilometres around a gust front, then resuming course. — [Zipline newsroom](https://www.zipline.com/newsroom/how-zipline-turned-its-aircraft-into-flying-weather-stations)
- Zipline mapped satellite imagery against Zip-measured wind to forecast near-ground wind maps from satellite pictures alone. In 2020, 50–100 Zips were persistently airborne across Rwanda, and the company reports more than a million commercial deliveries. — [Zipline newsroom](https://www.zipline.com/newsroom/how-zipline-turned-its-aircraft-into-flying-weather-stations)
- A Zipline weather-team talk (Celenza, 2024, NCAR/RAL) gives an observation frequency of 50 Hz and an average flight under 1 hour. It notes that HRRR cannot "see" the San Bruno Mountain eddy, so standard NWP misses terrain-induced local flows. — [Celenza, Zipline, UCAR RAL](https://ral.ucar.edu/sites/default/files/docs/2_celenza_zipline.pdf)
- Amazon Prime Air MK30: in October 2024 the FAA approved BVLOS using onboard detect-and-avoid, which catches obstacles missing from satellite imagery. The map is built from obstacle-free "delivery zones", split into delivery areas, with pre-validated reachable "delivery points". Real-time weather is integrated at checkout, which hides drone delivery in heavy rain, high wind or poor visibility, using a 75-minute forward-looking weather service. The MK30 can fly in light rain. — [Chain Store Age](https://chainstoreage.com/how-amazon-manages-drone-deliveries); [FreightWaves](https://www.freightwaves.com/news/amazon-deploys-drones-outside-u-s-for-1st-time) (secondary reporting; no official numeric thresholds found)
- Patents on wind-aware routing (assignee not confirmed in my results): a server computes routes using per-link wind factor values from 3D city maps and operator-set wind thresholds, and adjusts speed and altitude. A wind factor of −10 or worse triggers landing at the nearest safe zone or a return to origin, and fragile cargo uses a stricter threshold. — [US 11217104 "Airflow modeling for route optimization"](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/11217104); [Link-level wind factor patent](https://ipiq.io/patents/3124278)
- Research context: a 2025 Physics of Fluids CFD study found existing urban delivery routes are safe only below 7 m/s wind, even though the drones are rated to 12 m/s. — [HIT scholar entry](https://scholar.hit.edu.cn/en/publications/evaluation-of-urban-wind-effects-on-flight-path-planning-of-deliv/)
- WESPR (arXiv 2603.09194, 2026) proposes pre-flight wind-aware planning that combines fast CFD with wind-informed optimisation. — [arXiv 2603.09194](https://arxiv.org/html/2603.09194v1)

### Inferences
- Lesson from Zipline: the fleet is the best weather sensor at flight level, and NWP is weakest exactly where small UAVs fly (low altitude, terrain eddies). A planner should accept in-situ wind from its own aircraft and weight it over the model near terrain.
- Lesson from Amazon: most "route planning" weather handling is a strategic go/no-go with a horizon matched to mission length (75 minutes), plus pre-validated geometry. It is not online optimisation.
- The rated wind limit is not the operational limit. Urban CFD shows margins well below the rating, so planners should derate by terrain and urban context.

### Gaps
- Wing: I found no public numeric wind limit or routing algorithm description. Wing's OpenSky/UTM role and its InterUSS contribution are known, but its internal planner is not public.
- Matternet (M2, hospital networks), Skydio (onboard visual autonomy, Skydio Dock and remote ops), DJI FlightHub 2 / Pilot 2 terrain follow (DSM-based terrain follow on Matrice/Mavic Enterprise) and Joby/Archer/Wisk eVTOL route planning were not sourced in this session. [Prior knowledge, unverified: DJI terrain follow uses the DSM from a prior mapping flight or imported elevation data. Skydio's autonomy is onboard vision-based obstacle avoidance on an NVIDIA Jetson-class computer. Wisk publicly targets fully autonomous operation with ground-based multi-vehicle supervisors.]
- I did not retrieve Zipline's numeric wind limits, model names or the onboard/ground split.

## Autopilot stacks (PX4, ArduPilot, GCS) and integration

### Takeaway
Open autopilots do little global planning. ArduPilot has the only built-in planners: Dijkstra's around fences and stay-out zones, BendyRuler for sensed obstacles, and a combination of the two. Its terrain following uses a 100 m SRTM grid streamed from the GCS over MAVLink and cached on SD. PX4 removed its companion-computer path-planning interface and obstacle avoidance in v1.15 and now points to its ROS 2 Interface Library, where external modes replace or extend flight modes. Wind is estimated onboard (ArduPilot synthetic airspeed and EKF wind) and handled in guidance (TECS/L1), not in route choice.

### Cited Findings
- ArduPilot avoidance options: Simple Object Avoidance, BendyRuler (around obstacles and fences), Dijkstra's (around fences), and Dijkstra's with BendyRuler. They use proximity sensors and GCS-defined fences. Plane supports only ADSB avoidance. — [ArduPilot object avoidance landing page](https://ardupilot.org/copter/docs/common-object-avoidance-landing-page.html)
- ArduPilot Dijkstra's (OA_TYPE=2) works in Copter and Rover, in Auto, Guided and RTL. It builds "safe areas" from fences and stay-out zones and finds the shortest path. OA_MARGIN_MAX sets the clearance. OA_OPTIONS bit 2 adds S-curves at fence corners, which can still breach the fence, so waypoints should be at least 10 m from fences and WP_RADIUS smaller than FENCE_MARGIN. It does not avoid lidar-sensed objects and does not support spline waypoints. — [ArduPilot Dijkstra's docs](https://ardupilot.org/copter/docs/common-oa-dijkstras.html)
- ArduPilot terrain following: TERRAIN_ENABLE=1, mission altitude frame "Terrain". The GCS supplies SRTM over MAVLink TERRAIN_REQUEST/TERRAIN_DATA (Mission Planner, QGC, MAVProxy). The ArduPilot server grid is 100 m, and TERRAIN_SPACING=30 uses about 9x the SD space. Tiles are stored permanently in APM/TERRAIN on microSD and can be pre-downloaded. SRTM accuracy is about 10 m typical, with errors up to 35 m, so it suits flight at 60 m or higher; lower flight needs a rangefinder. If terrain data is missing for 2 s in a mission, the vehicle goes to RTL using altitude above home. — [ArduPilot terrain following](https://ardupilot.org/copter/docs/terrain-following.html)
- ArduPilot Plane wind and airspeed: the AHRS synthetic airspeed combines a wind estimate, GPS ground speed and the aircraft's response in turns. It is reasonable but less accurate than a sensor and decays on long straight legs. TECS can run without airspeed, using throttle for height and relying on sink at low airspeed. Using ARSPD_USE without a real sensor "can result in erratic, or even dangerous, operation". — [ArduPilot airspeed docs](https://ardupilot.org/plane/docs/airspeed.html); [ArduPilot forum, TECS_SYNAIRSPEED](https://discuss.ardupilot.org/t/whats-the-difference-between-arspd-type-0-and-tecs-synairspeed-0/64623)
- Field report: large GPS/DCM/EKF3 speed mismatches and fast-changing wind estimates after takeoff with synthetic airspeed. — [ArduPilot forum](https://discuss.ardupilot.org/t/plane-bad-ekf3-wind-and-airspeed-estimation-during-takeoff-with-synthetic-airspeed-takeoff-problems/102797)
- PX4: the Path Planning Interface (companion computer receives the proposed path and returns safer setpoints), Obstacle Avoidance in Missions and Safe Landing were removed in v1.15. PX4 says these are "no longer supported or maintained", hard to maintain, extend and adopt, and should not be used in any version. The replacement direction is the PX4 ROS 2 Interface Library, which replaces flight modes with ROS 2 versions. Docs also cover Offboard control and Zenoh for ROS 2. — [PX4 path planning interface](https://docs.px4.io/main/en/computer_vision/path_planning_interface)

### Inferences
- For an STM32H743 flight controller plus a companion computer, the fielded pattern is global and wind/weather/energy-aware planning on the companion computer or ground, then upload of a MAVLink mission or streaming of setpoints (PX4 ROS 2 external mode, or MAVLink Guided/offboard). The FC keeps the geofence, terrain failsafe and local avoidance as a safety layer.
- PX4-Avoidance's archival is a lesson learned: tightly coupled companion-computer planning hooks were not sustained. A clean "external mode" boundary is what survived.
- SRTM at 100 m with up to 35 m error is not enough for low-altitude terrain masking or helicopter nap-of-earth flight. Use a finer DEM (Copernicus GLO-30) with explicit vertical error budgets, plus a rangefinder.

### Gaps
- BendyRuler algorithm details (probing bearings at OA_BR_LOOKAHEAD, margin scoring), ArduPilot SmartRTL (breadcrumb path simplification and pruning, a point buffer of about 300 by default) and the MAVLink mission protocol specifics were not fetched. [Prior knowledge, unverified.]
- L1 controller wind handling. ArduPlane has moved from L1 toward a newer controller in recent versions, and I could not confirm this.
- PX4 terrain following/holding (distance sensor based; PX4 has no SRTM terrain database onboard, per prior knowledge) is unverified.
- QGroundControl/Mission Planner survey and terrain-aware mission tools were not reviewed.

## Military UAV mission planning and autonomy

### Takeaway
Publicly, military autonomy emphasises onboard replanning without links or GPS, with one operator supervising many aircraft (DARPA CODE, Shield AI Hivemind). Algorithms are not disclosed. Threat-aware and terrain-masking routing is claimed but not technically described in open sources.

### Cited Findings
- DARPA CODE (complete; page no longer maintained) aimed to let UAS groups work under one person's supervisory control, resilient to bandwidth limits and comms disruption. In the capstone at Yuma, six RQ-23 TigerShark surrogates completed objectives with comms offline and GPS unavailable. Raytheon supplied the autonomy software, JHU APL the test network, and the program transitioned to NAVAIR. — [DARPA CODE](https://www.darpa.mil/research/programs/collaborative-operations-in-denied-environment); [Intelligence Community News](https://intelligencecommunitynews.com/darpa-tests-code-program-for-collaborative-autonomous-systems/)
- Shield AI Hivemind uses path-planning, mapping, state-estimation and computer-vision algorithms for high-threat, degraded environments. Mission planning and replanning happen onboard with stale maps and incomplete sensor coverage, without needing connectivity or human confirmation for tactical execution. — [ExecutiveBiz](https://executivebiz.com/2022/01/shield-ai-secures-air-force-funds-for-aircraft-software/); [Hardware AI Review (less authoritative)](https://hardwareaireview.pages.dev/articles/shield-ai-engineering-autonomy-for-contested-environments)
- In March 2026, Shield AI and Destinus reported Hivemind flights on the Destinus Hornet. Future phases plan to add advanced mission planning, terrain-aware flight profiles and coordinated multi-platform behaviours. — [Inside Unmanned Systems](https://insideunmannedsystems.com/?p=36774)

### Inferences
- The consistent architectural lesson is that contingency (lost link, lost GPS) is a first-class planning mode on board, not a fallback script. For our system this means lost-link routes, rally points and energy reserves should be pre-computed and stored on the vehicle.

### Gaps
- DARPA OFFSET (urban swarms, completed about 2021) and ACE (AI dogfighting, X-62 VISTA flights 2022–2024) were not sourced. Anduril Lattice autonomy, General Atomics mission planning (e.g. Collaborative Combat Aircraft autonomy) and Joint Mission Planning System routing were not sourced. The user has already set Lattice aside, per project direction.
- No open technical sources found on threat-aware or terrain-masking route algorithms used in fielded systems.

## Energy-aware planning for battery aircraft (eVTOL / multirotor / electric helicopter)

### Takeaway
Research since 2024 couples wind fields, battery models and reserve constraints into route search (RL, optimal control, routing MILPs). Fielded practice is mostly reserve policies and go/no-go. Reported reserve sizing ranges from a 4–5% margin that covers most deconfliction cases, with tails up to 44%, to a 20 kWh (about 17%) return margin.

### Cited Findings
- TEeVTOL (arXiv 2403.14877, 2024): RL path planning across city-scale wind fields, balancing energy and time, with remaining energy as a state feature. — [arXiv 2403.14877](https://arxiv.org/pdf/2403.14877)
- EA-TD3 (Drones 2026): an energy-aware eVTOL trajectory planner combining a stochastic urban wind model with a battery-derived energy model and a battery safety-margin penalty. — [Drones 10(5):325](https://doi.org/10.3390/drones10050325)
- An eVTOL routing model treats minimum battery reserve as a hard constraint, with a 20 kWh return safety margin (about 16.7% of capacity). — [MDPI Mathematics 14(16):2940](https://www.mdpi.com/2227-7390/14/16/2940)
- C-rate-constrained path planning (AIAA SciTech 2026-0920) limits discharge rate to reduce battery degradation, alongside SoC constraints. — [AIAA 2026-0920](https://arc.aiaa.org/doi/abs/10.2514/6.2026-0920)
- Energy overhead of conflict resolution: a 4–5% reserve covered most deconfliction scenarios, with right-skewed tails up to 44%. — [arXiv 2604.06093](https://arxiv.org/html/2604.06093v1)
- Wind-uncertain multi-UAV routing work notes that most formulations assume constant conditions and treat wind as a static disturbance. Preplanned routes saw energy increases of up to 70% under moderate wind. — [arXiv 2604.13441](https://arxiv.org/pdf/2604.13441)
- Battery-aware predictive trajectory planning for multirotors under disturbances (arXiv 2609.12188). — [arXiv 2609.12188](https://arxiv.org/pdf/2609.12188)

### Inferences
- Reserves should be computed per route, from wind uncertainty and expected deconfliction or holding, not as a fixed percentage. The tail result (44%) shows fixed small reserves can fail.
- For the electric single-rotor helicopter, hover power rises with density altitude and hot batteries derate. An energy model should take forecast temperature and pressure along the route, which links to the weather layers already built (item 14).

### Gaps
- No sourced data found on battery temperature effects in fielded UAV planners, or on electric helicopter range versus density altitude.
- No sourced public description of Joby/Archer/Wisk operational energy-reserve policy (FAA powered-lift rules, SFAR 2024, were not fetched).

## Soaring and energy-harvesting planners

### Takeaway
Autonomous thermal soaring has been flight-proven since 2005–2007 (NASA Allen and Lin, Edwards ALOFT), at full-stack level with mapping and exploration (Penn State AutoSOAR, JFR 2018), and with RL in the field (Reddy et al., Nature 2018). The lesson is that onboard energy-rate estimation and its latency dominate performance. Relevant mostly to fixed-wing. For a turbofan delta VTOL, the transferable part is the wind-energy-aware route cost, not circling in thermals.

### Cited Findings
- NASA Dryden (Allen, Lin): Cloud Swift motor-glider, 4.27 m span, 6.8 kg, at Edwards AFB. It detected updrafts and circled in them, averaging 172 m of climb across 23 thermal encounters on 17 flights. Latency in energy-rate estimation degraded performance. — [NASA/TM-2007-214611](https://ntrs.nasa.gov/api/citations/20070005019/downloads/20070005019.pdf); [Allen & Lin, NTRS 20070021638](https://ntrs.nasa.gov/archive/nasa/casi.ntrs.nasa.gov/20070021638.pdf)
- Edwards ALOFT: a converted SBXC sailplane flew more than 100 test flights. Best endurance was 5.3 h and best range 70.47 miles. — [Semantic Scholar: ALOFT](https://www.semanticscholar.org/paper/Autonomous-Locator-of-Thermals-(ALOFT)-Autonomous-Edwards/f4b30c22471ea4c2311af5a3204efa283f0f21b8) (figures from secondary summary; verify)
- AutoSOAR (Depenbusch, Bird, Langelaan, JFR 35(6), 2018): energy-state estimation, atmospheric mapping, and an exploration/exploitation FSM using an energy map to decide when to join or leave thermals. At Aberdeen Proving Ground (2015) it logged 7.8 h of engaged flight, about 3 h of it climbing in thermals. — [JFR via zendy](https://zendy.io/title/10.1002/rob.21782); [Penn State news](https://www.psu.edu/news/research/story/programming-autonomous-vehicles-fly-birds)
- Reddy et al., "Glider soaring via reinforcement learning in the field", Nature 562:236–239 (2018): a 2 m glider learned a thermalling policy from field experience, using onboard estimates of vertical wind acceleration and roll-wise torque as cues. It followed the 2016 PNAS simulation work. — [Princeton](https://collaborate.princeton.edu/en/publications/glider-soaring-via-reinforcement-learning-in-the-field/); [Salk release](https://www.salk.edu/news-release/physicists-train-robotic-gliders-to-soar-like-birds/)
- Real-time first-order guidance strategies use wind energy for UAV trajectory optimisation. — [arXiv 1408.6197](https://arxiv.org/pdf/1408.6197)

### Inferences
- Soaring planners all separate a wind/energy map (estimated onboard and shared) from a decision layer. That maps onto our "decision data lives on nodes" principle: each aircraft publishes its in-situ wind and lift estimates to the mesh.
- ArduPlane has a SOAR feature derived from this research lineage [prior knowledge, unverified], which is relevant if a fixed-wing is added. None of our three vehicles is a glider.

### Gaps
- Dynamic soaring field results (Sachs, Bower/Stanford, Bird et al.) and ridge-soaring routing (Langelaan orographic lift planning) were not sourced in this session.

## Open-source tools and onboard integration

### Takeaway
The open, fielded building blocks are InterUSS DSS (strategic coordination), ArduPilot OA (Dijkstra's and BendyRuler) with its SRTM terrain pipeline over MAVLink, and the PX4 ROS 2 Interface Library for companion-computer modes. Global wind- and energy-aware route planning has no dominant open fielded implementation; it remains research code.

### Cited Findings
- InterUSS DSS on GitHub (Apache 2.0). — [interuss/dss](https://github.com/interuss/dss)
- Terrain data flows between the GCS and the autopilot over MAVLink TERRAIN_REQUEST/TERRAIN_DATA and is cached on microSD. — [ArduPilot terrain following](https://ardupilot.org/copter/docs/terrain-following.html)
- PX4 ROS 2 Interface Library is the supported way to put companion-computer logic in the loop. The old path-planning interface was removed in v1.15. — [PX4 docs](https://docs.px4.io/main/en/computer_vision/path_planning_interface)
- A survey of the open-source drone ecosystem covers autopilots, GCS and UTM. — [arXiv 2110.02260](https://arxiv.org/pdf/2110.02260)

### Inferences
- Recommended integration for our STM32H743 plus companion computer: the companion runs the route planner and its 4D volume generator, then pushes a MAVLink mission (MISSION_ITEM_INT with the terrain frame), fences and rally points to the FC. In-flight replans go as mission updates or Guided targets. The FC enforces fences, the terrain failsafe and lost-link actions on its own.

### Gaps
- MAVSDK mission APIs, the MAVLink mission protocol details, and OMPL/other planner libraries' use in fielded drones were not verified this session.
