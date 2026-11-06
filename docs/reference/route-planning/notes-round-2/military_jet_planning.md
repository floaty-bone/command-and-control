# Route / mission planning for jet UAVs and cruise missiles (public sources, as of Nov 2026)

Scope: the closest industrial analogue to a small turbojet VTOL delta-wing UAV. Public, unclassified sources only. Older (pre-2010) seminal work is labelled [older]. Budget: ~20 tool calls, so several papers were confirmed from abstracts and bibliographic records rather than full text; this is stated where it applies.

## Q1. Published algorithms for terrain-following / terrain-masking and threat-avoidance routing

### Takeaway
The published canon falls into a handful of families: (a) optimal-control trajectory synthesis for terrain following (Menon/Cheng/Kim, 1988-91); (b) graph search over a threat-weighted grid or Voronoi graph followed by a smoothing/refinement step (Bortoff 2000, Chandler et al. 2000, McLain & Beard 2000, Beard et al. 2002); (c) constrained-shortest-path / network-flow formulations of detection risk (Zabarankin, Uryasev & Murphey 2006); (d) minimax optimal control of radar tracking probability (Kabamba, Meerkov & Zeitz 2006); and (e) heuristic A* variants built for real-time use with mission constraints (Szczerba et al. Sparse A*, 2000), with industry descendants (Rockwell Collins exposure-time A* + GA, 2020 filing). The industrial pattern that recurs is "coarse global graph search on a risk-weighted 3-D/4-D lattice, then a dynamics-aware refinement".

### Cited Findings
**Terrain following (optimal control) [older]**
- Menon, Cheng & Kim, "Optimal trajectory synthesis for terrain-following flight," JGCD 14(4):807-813, 1991, DOI 10.2514/3.20716 (full text not retrieved) — [Scilit record](https://scilit.com/publications/994507efac27284e72132b55a14b7315)
- Companion NASA CR-177607 (Menon & Kim, Georgia Tech, 1990), "Optimal Helicopter Trajectory Planning for Terrain Following Flight": methods are based on optimal control theory and "appear to be implementable onboard in realtime"; the 1988 ACC paper uses an adjoint-control transformation plus a one-dimensional search for nap-of-the-earth guidance — [NASA NTRS](https://ntrs.nasa.gov/citations/19900014060)
- US patent 5,706,011 ("Method for determining terrain following and terrain avoidance trajectories") uses dynamic programming: the DP procedure chooses the accelerations that minimise a total cost function over the terrain profile — [USPTO PDF](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/5706011)
- US 7,321,812 "Method of terrain following" also exists (not read in detail) — [USPTO PDF](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/7321812)

**Sparse A* (real-time route planning with mission constraints) [older, seminal]**
- Szczerba, Galkowski, Glickstein & Ternullo, "Robust algorithm for real-time route planning," IEEE TAES 36(3):869-878, 2000. Sparse A* Search (SAS) computes routes in real time while honouring minimum leg length, maximum turn angle, route-distance limit and fixed approach direction; the authors note grid planners converge in real time but struggle when combining metrics and route constraints — [dblp](https://dblp.dagstuhl.de/pid/49/5862.html); [IEEE abstract via search](https://users.cs.fiu.edu/~cpoellab/teaching/cse40463/rconnaug1.pdf)
- The associated patent US 6,259,988 ("Real-time mission adaptable route planner", Lockheed Martin lineage) describes SAS as a hybrid of grid- and graph-based search with a sparse expansion limited to high-probability candidate nodes — [USPTO](https://uspto.report/patent/grant/6259988)
- SAS remains the base of a large Chinese literature (bidirectional SAS, SAS+GA patents, hypersonic SAS) reporting that plain SAS can produce winding paths — [NWPU bidirectional SAS](https://pure.nwpu.edu.cn/en/publications/uav-path-planning-based-on-bidirectional-sparse-a-search-algorith/); [CN102880186A](https://patents.google.com/patent/CN102880186A/zh); [NWPU hypersonic](https://pure.nwpu.edu.cn/zh/publications/exploring-trajectory-planning-for-hypersonic-vehicle-using-improv)

**Voronoi + refinement (AFRL / BYU line) [older, seminal]**
- Bortoff, "Path planning for UAVs," ACC 2000: a rough path is found by graph search over Voronoi polygons around radar sites, then used as initial condition for nonlinear ODEs modelling the path as a chain of virtual masses pushed away from radars and attracted to each other; the equilibrium is the final path. (Venue/pages from a citing reference list; full text not retrieved.) — [abstract listing](https://synapsesocial.com/papers/W2118425327); [citing paper](https://sc01.tci-thaijo.org/index.php/dtaj/article/view/240508)
- Chandler et al. (2000) use the same two-step pattern but refine the polygonal path with UAV manoeuvrability constraints instead of virtual forces — [2005 review](https://typeset.io/pdf/path-planning-for-unmanned-aerial-vehicles-in-uncertain-and-3df55slqij.pdf)
- McLain & Beard (AIAA GNC 2000): threat-avoiding trajectories giving simultaneous arrival of multiple UAVs (chain analogy) — i.e. time-on-target coordination — [BYU paper refs](https://faculty.cs.byu.edu/~mike/mikeg/papers/BeardMcLainGoodrichAnderson2002.pdf)
- Beard, McLain, Goodrich & Anderson, "Coordinated target assignment and intercept for UAVs," IEEE Trans. Robotics & Automation, 2002: decomposition into cooperative target assignment, coordinated intercept, then trajectory generation; paths from a modified Voronoi diagram searched with Eppstein's k-best paths, then converted to flyable trajectories. (Widely cited; exact count not verified here.) — [BYU PDF](https://faculty.cs.byu.edu/~mike/mikeg/papers/BeardMcLainGoodrichAnderson2002.pdf)
- Modern continuation: BYU 2025 arXiv on weighted Voronoi diagrams for radar detection risk and generalized Voronoi for uncertain radar parameters — [arXiv 2509.02483](https://arxiv.org/html/2509.02483v1)

**Detection-risk as constrained shortest path / calculus of variations [older, seminal]**
- Zabarankin, Uryasev & Murphey, "Aircraft routing under the risk of detection," Naval Research Logistics 53(8):728-747, 2006, DOI 10.1002/nav.20165 (Stevens/AFRL). Analytical: calculus of variations, closed form for a single radar. Network: constrained shortest path on a 3-D grid with a path-length limit, solved for several radars and aircraft RCS shapes. 68 Scopus citations per Stevens listing — [Stevens](https://researchwith.stevens.edu/en/publications/aircraft-routing-under-the-risk-of-detection/); [RePEc](https://ideas.repec.org/a/wly/navres/v53y2006i8p728-747.html)
- A related "Routing military aircraft with a constrained shortest path" paper argues continuous routing models are unsuitable for autorouters, and cites Pfeiffer et al. (2005) as a continuous bi-objective risk-vs-travel-time model — [typeset](https://typeset.io/pdf/routing-military-aircraft-with-a-constrained-shortest-path-4badzlsag4.pdf)

**Minimax radar-tracking optimal control [older, seminal]**
- Kabamba, Meerkov & Zeitz, "Optimal path planning for unmanned combat aerial vehicles to defeat radar tracking," JGCD 29(2):279-288, 2006: models aircraft, radar and SAM together; the cost is probability of being tracked averaged over missile flyout time; posed as minimax optimal control with lateral acceleration as control. Companion IFAC 2005 paper; Zeitz 2005 U. Michigan dissertation — [Deep Blue](https://deepblue.lib.umich.edu/handle/2027.42/76140?show=full); [IFAC 2005 full paper](https://skoge.folk.ntnu.no/prost/proceedings/ifac2005/Fullpapers/03419.pdf); [UM event](https://eecs.engin.umich.edu/event/ucav-path-planning-in-the-presence-of-radar-guided-surface-to-air-missile-threats)
- MILP under radar detection risk (UCM) is another recognised formulation — [UCM eprint](https://eprints.ucm.es/23768/)

**Cruise-missile specific (academic)**
- Pelosi & Honeycutt, "Cruise Missile IADS Penetration: Modeling the S-400 System," IJAAA 4(3), 2017: 3-D constrained optimisation solved with A* over high-resolution DEMs, with terrain masking, radar-horizon masking, all-aspect RCS of a TLAM-class missile vs S-400/Pantsir, and launch-timing constraints — [ERAU Commons](https://commons.erau.edu/ijaaa/vol4/iss3/2)
- Taiwan MND paper: risk field + 3-D grid + dynamic programming for land-attack cruise missile routes — [mnd.gov.tw](https://www.mnd.gov.tw/File/9075)
- 2022 Robotica paper: RRT* for a fleet of missiles with predefined flight times in high-risk areas (time-on-target) — [Cambridge](https://core-prod.cambridgecore.org/core/services/aop-cambridge-core/content/view/E0A3F7E77597BD5B7DC384C3655B1BCA/S0263574722001886a.pdf/coordinated_flight_path_planning_for_a_fleet_of_missiles_in_highrisk_areas.pdf)

**Industry patents (threat + terrain masking)**
- Rockwell Collins US 11,640,765 B2 "Exposure-time-based cost function for route planning" (filed 10 Dec 2020, granted 2 May 2023): extends the "Airborne E*" autorouter; 4-D (3-D + time) state tree "ELDETREE" carrying risk/lethality; cost = baseline threat-region cost + exposure-time term (e.g. zero cost for first 30 s in a zone, then high once a missile can launch; resettable by dropping below an altitude); states in threat zones flagged "needs terrain mask check" and reclassified by line-of-sight; a RiskFactor for threat, fuel, time-on-target and restricted airspace; A* global planner then a genetic algorithm refines to meet fuel and time constraints; runs on a limited mission computer in flight and hands the route to the FMS — [Google Patents](https://patents.google.com/patent/US11640765)
- Lockheed Martin US 6,672,534 / US 6,997,097 "Autonomous mission profile planning" (real-time onboard planning; claims not read in detail) — [US6672534](https://patents.google.com/patent/US6672534); [US6997097](https://patents.google.com/patent/US6997097)
- US 6,529,821 "Route planner with area avoidance capability" — [Google Patents](https://patents.google.com/patent/US6529821)
- EP 3130877 describes a cruise missile arriving at a target at a designated time, with waypoints tied to specific times (applicant not shown in result) — [EPO](https://data.epo.org/publication-server/rest/v1.2/publication-dates/20170215/patents/EP3130877NWA1/document.html)

### Inferences
- For our vehicle the proven, cheap recipe is: precompute a terrain-masking/visibility layer per known threat; run A*/Sparse A* on a 3-D (or 4-D with time) lattice with costs = distance/fuel + exposure; enforce turn/leg/climb limits in the expansion (SAS style); then smooth/refine (Chandler/Bortoff style or GA as in Collins). Optimal-control methods (Menon, Kabamba) are best used as the vertical-profile/TF layer or for local refinement, not the global search.
- Collins' "exposure time, not presence" cost is a practical model for SAM engagement timelines and maps well to a small fast jet that can dash through brief exposure windows.

### Gaps
- Citation counts: only Zabarankin et al. (68 Scopus) was verified. Counts for Beard et al. 2002, Bortoff 2000, Szczerba 2000, Kabamba 2006, Menon 1991 not retrieved (Google Scholar not queried).
- "Pfeiffer et al." identity unconfirmed — only cited secondhand as a 2005 continuous bi-objective risk/time model. "Denton et al." and Mitchell's weighted-region work were not located in this pass.
- Full texts of Menon 1991 and Bortoff 2000 not read.

## Q2. Industry/public description of CCA / loyal-wingman autonomy planning

### Takeaway
Public material describes architecture and test milestones, not algorithms. The USAF has standardised on a government-owned Autonomy Government Reference Architecture (A-GRA, a MOSA framework) with competing vendor "mission autonomy" stacks (Collins Sidekick on GA YFQ-42A; Shield AI Hivemind on Anduril YFQ-44A, production award mid-2026). No vendor has published its route-planning algorithm.

### Cited Findings
- Feb 2026: USAF integrated A-GRA with mission autonomy on YFQ-42A (Collins Aerospace "Sidekick") and YFQ-44A (Shield AI Hivemind) — [The Aviationist](https://theaviationist.com/2026/02/14/usaf-integrates-a-gra-architecture-mission-autonomy-ccas/)
- USAF describes A-GRA as a Modular Open Systems Approach framework to onboard software from more vendors; Shield AI says Hivemind is A-GRA compliant and platform-agnostic — [Military Embedded Systems](https://militaryembedded.com/ai/machine-learning/mission-autonomy-software-from-shield-ai-to-support-us-air-force-collaborative-combat-aircraft-program)
- June 2026: Shield AI production contract to deploy Hivemind across CCA, focused on multi-aircraft collaborative behaviours under human supervision — [Defence Leaders](https://defenceleaders.com/?p=26837)
- Conflict: one Shephard report names RTX (Collins' parent) rather than Collins as the second autonomy vendor — consistent at corporate level — [Shephard](https://shephardmedia.com/news/air-warfare/ai-mission-autonomy-software-integration-and-partnerships-see-progress-across-cca-programmes/)
- Skyborg Autonomy Core System (ACS) first flew 29 Apr 2021 on a Kratos UTAP-22 Mako at Tyndall AFB (~2 h 10 min), aim: safely fly basic manoeuvres within a defined area; three flights 29 Apr-5 May (AAAx Milestone 1) — [Aviation Today](https://www.aviationtoday.com/2021/05/10/air-force-research-lab-conducts-first-flight-test-skyborg-autonomy-core-system); [Janes](https://www.janes.com/defence-news/news-detail/skyborg-acs-starts-aaax-flight-testing)
- June 2021: ACS flew GA MQ-20 Avenger, showing portability across airframes — [Defense News](https://www.defensenews.com/unmanned/2021/06/30/skyborg-makes-its-second-flight-this-time-autonomously-piloting-general-atomics-avenger-drone/)
- Kratos got $37.7M (Dec 2020) for Skyborg Delivery Order 2 to integrate XQ-58A — [Air & Space Forces](https://www.airandspaceforces.com/after-successful-flight-tests-for-skyborg-xq-58-continuing-to-evolve/)
- Northrop Grumman to provide autonomy for USMC CCA (XQ-58 lineage) — [Aviation Week](https://aviationweek.com/defense/aircraft-propulsion/northrop-grumman-provide-autonomy-usmcs-cca)
- MQ-28 Ghost Bat: RAAF/Boeing operational viability demos (2025) including data fusion and sharing among multiple MQ-28s and to a crewed platform; detailed autonomy architecture and lost-link procedures are not public — [Australian Aviation](https://australianaviation.com.au/2025/09/raaf-boeing-complete-ghost-bat-operational-viability-demonstrations/); [explainer](https://flyawaysimulation.com/ask/answers/boeing-mq-28-ghost-bat-autonomous-aircraft/)

### Inferences
- The industry design to copy is the separation of a government-owned reference architecture / vehicle interface from swappable mission-autonomy "skills" (behaviours issued as high-level tasks), with human supervision at the task level. This matches our node-agent + bounded-authority direction.

### Gaps
- No public algorithmic detail for Hivemind, Sidekick, Skyborg ACS, Anduril Lattice-for-Mission-Autonomy, or Ghost Bat planning. DARPA ACE / AlphaDogfight (RL dogfighting, not route planning) not researched in this pass. BQM-167 and MQ-28 route-programming specifics not found.

## Q3. Public material on Tomahawk / JASSM / Storm Shadow route planning

### Takeaway
Public sources describe the planning system structure and constraints but not the search algorithm. Tomahawk planning (TMPC/APS/TAPS, now TMPC sustained by Peraton) historically was constrained by the need to route over terrain that yields usable TERCOM maps and DSMAC scenes, plus range, obstacles and air defences; GPS removed most of the terrain-route constraint and cut planning time. JASSM is planned in JMPS via weapon planning components linked to the aircraft route. MBDA's 2026 "FastTrack" is the first openly described AI-assisted cruise-missile route planner, ranking candidate routes by a terrain-masking "stealthiness" metric.

### Cited Findings
- TMPC components: DIWS (imagery, evaluates DSMAC map areas), TLAM Planning System (generates/displays routes, assembles mission data, QC), Precision Targeting Workstation, Mission Distribution System; APS afloat and TAPS portable versions; route data includes TERCOM maps and DSMAC data used by the Operational Flight Program from the first preplanned waypoint to target [older, 1990s] — [FAS TMPC/APS](https://man.fas.org/dod-101/sys/ship/weaps/tmpc-aps.htm)
- Route constraints: stay within range, avoid obstacles and air defences, and overfly terrain that allows usable TERCOM maps and DSMAC images; Desert Storm planning up to 72 h; later 24-80 h when TERCOM/DSMAC data available; with GPS, TLAM route planning not constrained by terrain features; GPS-only with one terminal DSMAC scene cuts planning time by >60% [older] — [FAS BGM-109](https://man.fas.org/dod-101/sys/smart/bgm-109.htm); [GlobalSecurity](https://www.globalsecurity.org/military/systems/munitions/bgm-109.htm)
- Cruise Missile Support Activities (CMSA) Atlantic/Pacific perform planning — [FAS CMSA](https://irp.fas.org/agency/dod/usjfcom/cmsa/index.html)
- Boeing (2003) delivered a new Tomahawk planning system supporting low-level terrain following, threat avoidance and comprehensive route analysis [older] — [Boeing release](https://boeing.mediaroom.com/2003-11-17-Boeing-Delivers-New-Mission-Planning-System-for-Tomahawk-to-Navy?asPDF=1)
- Nov 2025: Navy contract to Peraton for Tomahawk mission planning/precise targeting (TMPC) — [Military & Aerospace Electronics](https://www.militaryaerospace.com/computers/article/55331399/navy-asks-peraton-for-mission-planning-and-precise-targeting-system-for-tomahawk-cruise-missiles)
- TERCOM compares radar-altimeter readings with stored terrain elevation maps — [Wikipedia TERCOM](https://en.wikipedia.org/wiki/TERCOM)
- JMPS: common framework + platform Unique Planning Component (UPC) + common components (e.g. GPS-guided weapon planning); v1.2 added Air Force PGM planning and tying weapon routes to aircraft routes; JASSM listed among weapons migrated to JMPS; DOT&E FY2006 found early JMPS environments had mixed OT&E results with stability problems [older] — [USAF PE 0208006F FY2007](https://www.globalsecurity.org/military/library/budget/fy2007/usaf-peds/0208006f.pdf); [DOT&E FY2006](https://www.globalsecurity.org/military/library/budget/fy2006/dot-e/af/2006jmps.pdf)
- Storm Shadow/SCALP: weapon system includes a Mission Planning Infrastructure and Data Programming System; squadron prepares mission data file after the ATO with latest intelligence; multiple waypoints to skirt known defences; INS/GPS + terrain-referenced navigation; terminal bunt pre-selected in planning — [GlobalSecurity Storm Shadow](https://www.globalsecurity.org/military/world/europe/storm-shadow.htm); claim that the planner is "SPEM" is uncorroborated
- MBDA FastTrack (Eurosatory, June 2026): AI-assisted cruise-missile route planning from target + parameters, fusing air-defence intel, terrain and weather; ranks candidate routes; cuts planning "from hours to just a few minutes"; "stealthiness" indicator = share of flight hidden by terrain masking/low altitude (75-85% in simulations); algorithm not disclosed — [Interesting Engineering](https://interestingengineering.com/military/mbda-fasttrack-cruise-missile-route-planning); [Defense Post](https://thedefensepost.com/2026/06/30/mbda-ai-cruise-missile/amp/)
- LRASM: reported to switch from pre-planned route to autonomous guidance mid-flight in a DARPA/ONR test and to avoid threats using onboard passive RF sensing (forum/explainer sources, lower reliability) — [Military & Aerospace Electronics](https://www.militaryaerospace.com/sensors/article/14294380/anti-ship-missiles-sensors-artificial-intelligence-ai); [Defense Post](https://thedefensepost.com/2026/03/13/lrasm-missile-guide/)

### Inferences
- Navigation-aid constraints shape routes: a GNSS-denied small jet relying on terrain-referenced navigation would again need the planner to prefer terrain with good TRN observability (rough terrain) at fix points, as with TERCOM. A "navigation observability" cost term is worth having.
- The FastTrack "fraction hidden" metric is a good operator-facing summary number for a ranked-route UI.

### Gaps
- No public description of the TPS search algorithm (DP vs A*), JASSM UPC route optimisation, or Storm Shadow planner internals.

## Q4. Fuel-limited routing for turbojets

### Takeaway
For turbojets, range is dominated by altitude/speed choice: small turbojet SFC is high (~1.1-1.5 kg/kgf/h) and varies only slightly with altitude, so the range gain at altitude comes mainly from lower drag at the optimal lift coefficient and higher true airspeed. Low-level terrain-masked legs are therefore very expensive and should be priced explicitly in the planner's fuel cost.

### Cited Findings
- UEC small turbojets for UAVs/cruise missiles: SFC 1.2 kg/kgf·h (R1, R40), 1.1-1.2 (R500) — [EDR Magazine, Dubai Airshow 2025](https://www.edrmagazine.eu/dubai-airshow-2025-uec-unveils-its-first-small-size-turbojet-engines-for-uavs-and-cruise-missiles)
- A VTOL-UAV patent cites ~1.5 lb/hr per lbf as typical for small turbojets (patent text, unverified) — [USPTO 10464668](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/10464668)
- 2021 Ukrainian paper on turbojet UAVs: SFC shows slight dependence on flight speed and altitude; gives max-range/endurance formulas from minimum SFC — [NAU journal](https://jrnl.nau.edu.ua/index.php/SBT/article/view/16377/23673)
- Mini-jet engine study: SFC analysed sea level to 15,000 m; depends on inlet Mach and compressor pressure ratio; small engines' low pressure ratios imply higher fuel consumption — [Academia.edu](https://www.academia.edu/104632523/Performance_Optimization_of_Mini_Jet_Engine)
- Collins autorouter GA stage refines A* paths to meet fuel and time constraints (fuel as a hard/risk-weighted constraint) — [US11640765](https://patents.google.com/patent/US11640765)
- Szczerba SAS treats a route-distance limit as a search constraint; Zabarankin network model uses a path-length bound (proxy for fuel) — [dblp](https://dblp.dagstuhl.de/pid/49/5862.html); [Stevens](https://researchwith.stevens.edu/en/publications/aircraft-routing-under-the-risk-of-detection/)

### Inferences
- Standard jet-range reasoning (Breguet: range ∝ (V/SFC)(L/D) ln(W0/W1)) explains why altitude dominates: V·(L/D)max rises with altitude at near-constant SFC. Planner implication: model fuel per edge as a function of altitude band and speed, and give the search the option of high cruise transit + low masked ingress, with a fuel reserve for VTOL landing (hover on a turbojet is extremely fuel-hungry).

### Gaps
- No public source found with an optimum cruise altitude for small turbojet target drones (BQM-167 etc.) or explicit fuel-optimal routing algorithms for cruise missiles. The Breguet relationship above is textbook knowledge, not sourced in this pass.

## Q5. Onboard re-planning on jet UAVs (lost link, dynamic retasking, compute)

### Takeaway
Public evidence shows onboard re-planning exists (Collins autorouter on limited mission computers; Lockheed onboard mission-profile patents; LRASM switching to autonomous routing; Skyborg/XQ-58 continuing semi-autonomously after link loss) but lost-link logic and compute specs for CCAs are not public.

### Cited Findings
- Collins planner runs on lightweight avionics with limited processing/memory, re-plans contingency routes in flight when threats pop up, ranks 4-D routes showing threat, time and fuel, and passes the chosen one to the FMS; decision maker may be onboard pilot or offboard operator — [US11640765](https://patents.google.com/patent/US11640765)
- Szczerba et al. designed SAS explicitly for real-time (re)planning with mission constraints [older] — [USPTO 6259988](https://uspto.report/patent/grant/6259988)
- Menon & Kim: TF optimal-control methods judged implementable onboard in real time (1990) [older] — [NASA NTRS](https://ntrs.nasa.gov/citations/19900014060)
- XQ-58A gatewayONE test: comms payload lost connectivity after takeoff, aircraft still carried out semi-autonomous flight with the fighters; 9 of 18 objectives incomplete — [Defense Post 2022](https://www.thedefensepost.com/2022/11/10/radio-silent-usaf-valkyrie-drone/)
- LRASM reported to swap from pre-planned route to autonomous guidance about halfway to target — [Military & Aerospace Electronics](https://www.militaryaerospace.com/sensors/article/14294380/anti-ship-missiles-sensors-artificial-intelligence-ai)

### Inferences
- The industrial shape is: offboard (ground) planner produces the full mission with contingencies; onboard planner is a lightweight, bounded local re-router (A*-class on a coarse 4-D lattice + refinement) that can only re-route within operator-approved limits (fuel, time-on-target, no-fly areas). That fits our design of per-node agents with bounded authority.

### Gaps
- No public compute figures (CPU/GPU, latency) for CCA autonomy cores or cruise-missile mission computers; no public lost-link behaviour specs for MQ-28, XQ-58, YFQ-42A/44A. Loitering munitions planning (e.g. Harop, Switchblade 600) not covered in this pass.
