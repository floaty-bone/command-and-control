# Manned aviation route and trajectory planning: industry practice, 2020–2026

Scope: what airline, ATM, general aviation (GA) and military planning tools actually ship, the operational concepts that shape the problem, the performance models, and measured benefits. Vendor numbers are marked as vendor claims. Statements drawn from background knowledge rather than a fetched source are kept under "Inferences" and labelled that way.

## 1. Commercial flight planning systems: what optimisation they run

### Takeaway
Airline flight planning engines solve a time-dependent shortest-path problem over a graph of airways, free-route points and grid points. They use 4D wind and temperature forecasts and a cost function: fuel × fuel price + time × time cost + overflight (ATC) charges. The search is an A*/Dijkstra-type search, or dynamic programming over a grid, with good heuristics. The vertical profile (step climbs) is optimised either iteratively with the lateral route or in its own pass. The best-documented engine is the Lido/Flight 4D optimiser of Lufthansa Systems ("VOLAR"). It came out of the Zuse Institute Berlin (ZIB) and uses A* with tailor-made potentials. Other vendors publish little beyond marketing material and patents.

### Cited Findings
- **Lido/Flight 4D algorithm.** Marco Blanco's dissertation at FU Berlin / ZIB, "Optimization Algorithms for the Flight Planning Problem", develops A*-type algorithms with tailor-made potentials (heuristics). In the time-dependent 2D case the potential is a "super-optimal wind"; in the time-dependent 3D case it is an "idealized vertical profile". The methods are implemented in the VOLAR engine of Lufthansa Systems' Lido/Flight 4D, which ZIB says plans about 40% of all flights. The 40% is the institute's own claim. — [ZIB news](https://zib.de/news/marco-blanco-defends-thesis-fu-berlin); [Forschungscampus MODAL](https://forschungscampus-modal.de/marco-blanco-verteidigt-dissertation-an-der-fu-berlin?lang=en)
- **Objectives in that work.** The engine computes the most fuel-efficient and/or fastest routes as a function of weather and other conditions. Its objectives include using the jet stream, avoiding turbulence, minimising overflight fees and bypassing zones that must not be overflown. — [ZIB news](https://zib.de/news/marco-blanco-defends-thesis-fu-berlin)
- **Lido/Flight 4D features.** It has an integrated, continuously updated aeronautical database and an "optimizer" that uses flight data, weather and the current airspace situation, including restrictions. Dispatchers weigh flight time, fuel and total cost. The vendor claims that, against competitors over thousands of flight plans, it saves on average 2% fuel, 1.9% flight time and 1.6% ATC charges. — [Times Aerospace (Ethiopian Airlines adoption)](https://www.timesaerospace.aero/news/technology/ethiopian-airlines-introduces-lidoflight-4d-into-its-system); [Aviation Week](https://aviationweek.com/aerospace/emerging-technologies/ethiopian-airlines-introduces-lidoflight-4d-its-system)
- **Lateral path by dynamic programming (patent).** US6266610B1, "Multi-dimensional route optimizer", finds the lateral path with dynamic programming over a rectangular grid that overlays origin and destination. Wind-optimal routing is one of several optimisation modes. — [Google Patents US6266610](https://patents.google.com/patent/US6266610)
- **Vertical path by dynamic programming (patent).** US6148259A optimises the cruise path with dynamic programming on a grid in a vertical plane, stepping through altitudes taken from a preset flight plan. — [Google Patents US6148259](https://patents.google.com/patent/US6148259)
- **Boeing step-climb patent.** US11081012B2 (Boeing), "optimizing vertical profile for cruise phase", first prunes the candidate step-climb locations drastically. It then solves for step locations and altitudes as a shortest path on a weighted graph and generates the predicted trajectory. — [Google Patents US11081012](https://patents.google.com/patent/US11081012); [Justia](https://patents.justia.com/patent/11081012)
- **Limit of current FMS step-climb logic.** The background of Boeing's US11257382 says existing FMS functionality optimises cruise locally: the step-climb benefit is evaluated only over the next 250–500 NM, not globally. — [Google Patents US11257382](https://patents.google.com/patent/US11257382)
- **In-flight vertical re-optimisation (patent).** US10388169B2 has the FMS compute an optimised vertical profile along the predicted trajectory from forecast weather received in flight. — [Google Patents US10388169](https://patents.google.com/patent/US10388169)
- **Lateral and vertical solved separately.** A 2018 academic paper (Cheung, *Meteorological Applications*) says airlines seek the lowest operating cost (fuel, time, overflight charges) without compromising safety. It also says major flight-planning companies optimise horizontal and vertical routing in separate, iterative passes. — [Cheung 2018](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/Cheung-2018-Meteorological_Applications.pdf)
- **Mixed route structures make the grid hard to define.** Static airways, dynamic tracks (for example the North Atlantic Tracks) and random routing all coexist, with regulatory limits on where aircraft may fly. — [Flight Planning lecture deck (Scribd)](https://www.scribd.com/document/605835076/Flight-Planning)
- **Cost model in a 2025 airline deployment.** Air Caraïbes / French Bee minimise time cost × flight time + fuel cost × trip fuel + other costs such as overflight charges. Weather and restrictions are handled separately from cost. — [Aircraft IT OPS, Q2 2025](https://www.aircraftit.com/articles/case-study-air-caraibes-and-french-bee-step-up-to-the-latest-flight-planning)
- **Jeppesen (Boeing).** The JetPlan engine optimises routes for time, cost or fuel and supports multi-scenario analysis in complex airspace. Since 2008 JetPlanner has offered tankering, ETOPS and optimal-scenario analysis. Jeppesen Dispatch v2026-2 adds fuel tankering analysis. — [Jeppesen JetPlanner Pro](https://ww2.jeppesen.com/flight-planning-and-dispatch/jetplanner/jetplanner-pro); [AIN 2008](https://oldain.ainonline.com/aviation-news/business-aviation/2008-06-18/jetplan-has-new-software); [Jeppesen flight planning and dispatch](https://ww2.jeppesen.com/flight-planning-and-dispatch/)
- **Jeppesen's operations research.** Jeppesen's INFORMS case material reports that dynamic route optimisation using the latest forecast winds beat conventional weather routing. That material concerns its marine and general routing products, not JetPlan's airway grid. — [INFORMS: Providing Pilots with Mission-Critical Solutions](https://www.informs.org/Impact/O.R.-Analytics-Success-Stories/Industry-Profiles/Jeppesen)
- **NAVBLUE (Airbus) N-Flight Planning** files FF-ICE eFPLs, so it outputs a 4D trajectory as well as an ICAO 2012 flight plan. — [NAVBLUE FF-ICE user guide for filers](https://n-flightplanning.support.navblue.aero/support/solutions/articles/35000303894-ff-ice-user-guide-for-filers)
- **ForeFlight (GA and business aviation).**
  - Route Advisor runs on the AviationCloud flight-planning engine (AviationCloud is a PPS-family engine; see Inferences). It analyses current and forecast winds and temperatures, aircraft performance and recently cleared ATC routes.
  - The "Recommended Route" comes from a proprietary autorouting engine that weighs wind, altitude and aircraft constraints.
  - Version 12.1 added Route Constraints and an "Altitude Slider Auto Mode", available on Performance plans.
  - Altitude Advisor lists altitudes with their wind effect for the departure time, direction of flight and VFR/IFR cruising rules.
  - Winds shown in the advisors are a net average along the route.
  - Sources: [ForeFlight blog: Recommended Route explained](https://blog.foreflight.com/2018/03/15/foreflight-recommended-route-explained/); [ForeFlight 12.1 release](https://www.foreflight.com/releases/12-1); [iPad Pilot News: Advisors](https://ipadpilotnews.com/2012/10/foreflight-mobile-tip-how-to-use-the-flight-planning-advisors/); [King Air Magazine](https://kingairmagazine.com/?p=2509)
- **Recently cleared routes matter in the US.** The Route Advisor uses routes ATC has actually cleared, which signals that in US airspace "what ATC will clear" is a primary constraint, not just the wind-optimal path. — [ForeFlight blog](https://blog.foreflight.com/2018/03/15/foreflight-recommended-route-explained/)

### Inferences
- The industry pattern is (a) a preprocessed navigation graph: airways, free-route-airspace entry/exit and intermediate points, grid points in oceanic/random-route areas, and restrictions such as Route Availability Document constraints, conditional routes and restricted areas. On it runs (b) a time-dependent label-setting search (A*), where edge cost depends on arrival time because winds vary in time. The search uses an admissible potential, such as great-circle distance at the "super-optimal" best-case wind. (c) The vertical profile is optimised in its own pass, or an idealised profile is used as the heuristic, and the two passes iterate. This matches ZIB/Lido, the Cheung 2018 description and the DP patents.
- Background knowledge, not verified in this session: forecast inputs are typically the WAFS GRIB2 upper-air winds and temperatures (UK Met Office / NOAA GFS-based), increasingly supplemented by ECMWF or vendor blends. Runtimes are seconds per plan, and dispatch re-plans many flights on every new forecast cycle (every 6 h).
- Background knowledge, not verified: PPS Flight Planning (Denmark) and AviationCloud are part of the same group, so ForeFlight's Route Advisor engine has an airline/business-jet lineage.
- **Transfer to drones.** A time-dependent A* over a sparse graph, with a wind-aware admissible heuristic ("super-optimal wind" = best possible tailwind) and a separate vertical-profile pass, transfers directly to a 2–200 kg turbofan VTOL delta wing. Wind is a large fraction of its airspeed, and its cruise altitude choice matters for both fuel and wind. For electric helicopters and quadcopters, the vertical profile matters less for efficiency but more for terrain and obstacles, and "fuel" becomes battery energy (Wh), with state-of-charge limits.

### Gaps
- I found no published algorithm description for Jeppesen JetPlan, NAVBLUE N-Flight Planning, Sabre, SITA or PPS beyond marketing. Their internals (A* vs DP, grid resolution, runtimes) are not public in the sources I reached.
- I could not fetch the full Blanco thesis (the ZIB page was blocked), so grid sizes, runtimes and the exact potential definitions are unconfirmed.
- I found no vendor documentation on how ETOPS, MEL items (for example a ceiling limit from an inoperative pack), re-dispatch or tankering enter the optimiser's constraint set. Tankering and ETOPS exist as features in JetPlanner per the AIN and Jeppesen sources above.
- I found no primary evidence on Garmin Pilot route or altitude advisors.

## 2. Cost index and ECON speed

### Takeaway
The cost index (CI) is the ratio of time-related cost to fuel cost. The FMS turns it into an ECON speed schedule (and an optimum altitude) that minimises total trip cost. CI = 0 gives maximum-range cruise (minimum fuel); maximum CI gives minimum time. Airlines set CI per flight to trade fuel against delay and crew or maintenance cost.

### Cited Findings
- CI = time-related cost / fuel cost. Boeing expresses it as hourly time cost over the cost of 100 lb of fuel; Airbus as cost per minute over the cost per kg of fuel. Time costs include crew, maintenance (hourly) and leasing. — [A320 Knowledge: Airbus cost index](https://a320knowledge.substack.com/p/understanding-the-airbus-cost-index); [IVAO wiki](https://wiki.ivao.aero/en/home/training/documentation/Cost_Index); [Airbus "Getting to Grips with the Cost Index" (Scribd copy)](https://www.scribd.com/doc/81915325/4-Getting-to-Grips-With-the-CI)
- **Extremes.** CI = 0 gives maximum-range airspeed and minimum trip fuel. A high CI makes the FMC fly a minimum-time speed schedule. The ECON speed varies slightly with wind. — [OpenAirlines: cost index facts and myths](https://blog.openairlines.com/top-10-facts-or-myths-about-cost-index); [IVAO wiki](https://wiki.ivao.aero/en/home/training/documentation/Cost_Index)
- **Scale (sources conflict).** Sources give 0–999 for Airbus and 0–99 or 0–999 depending on the FMS vendor; one source gives 0–9999. Not confirmed against an official Airbus document. — [OpenAirlines](https://blog.openairlines.com/top-10-facts-or-myths-about-cost-index); [Migflug](https://migflug.com/afterburner/?p=25752992)
- **FMC limit on degraded aircraft.** Jeppesen argues aircraft do not fly at maximum fuel efficiency because the FMC's nominal model does not reflect the individual tail's degradation. This is the case for tail-specific advisory tools such as FliteDeck Advisor. — [Jeppesen: "Your Aircraft Are Not Flying at Maximum Fuel Efficiency…"](https://news.jeppesen.com/aviator-articles/your-aircraft-are-not-flying-at-maximum-fuel-efficiency/)

### Inferences
- Optimal control view (background knowledge): minimising J = ∫(C_fuel·ṁ_f + C_time) dt gives, at each altitude, a speed that minimises (fuel flow + CI)/ground speed. Headwind therefore raises the ECON speed and tailwind lowers it. The optimum altitude rises as mass falls, hence step climbs.
- **Transfer to drones.** CI is directly reusable as a single scalar weighing energy against time, for example a "mission-urgency" weight per task in the C2 tool. For battery aircraft, the "fuel" term is energy and the dominant constraint is the reserve, not price. For multirotors, a speed that minimises energy per ground distance (adjusted for wind) is the exact analogue of ECON speed with CI = 0.

### Gaps
- I did not obtain the primary Airbus or Boeing document text, only secondary copies.

## 3. In-flight optimisation: FMS trajectory prediction, TASAR, FliteDeck Advisor

### Takeaway
On-board optimisation is advisory. The certified FMS predicts the trajectory with a nominal performance model and the cost index, and optimises only locally (step climb over 250–500 NM). Electronic flight bag (EFB) apps add a global, tail-specific, traffic-aware re-optimisation that suggests "requests" the crew makes to ATC. Measured benefits are about 1–2% fuel. NASA's TASAR/TAP, flown on Alaska Airlines 737-900ERs in 2018–19, measured about 39 gal saved per flight on average across all operators, and about 74 gal when trained pilots ran it.

### Cited Findings
- **The TASAR concept.**
  - TASAR puts on-board automation on an EFB that advises the crew of en-route trajectory changes that serve the airline's business objectives and are more likely to be approved by ATC.
  - Inputs: aircraft state, the current route, winds, weather, airspace (special-use airspace) and ADS-B traffic.
  - It offers lateral, vertical or combined options, with fuel and time outcomes for each.
  - It is used above 10,000 ft in climb and cruise.
  - To ATC it is simply a normal user request.
  - It is advisory, with no safety-critical function, which is why it can be hosted on an EFB.
  - Source: [NASA TM-20210015876, Underwood and Ballard, June 2021](https://ntrs.nasa.gov/api/citations/20210015876/downloads/NASA-TM-20210015876%20FINAL.pdf)
- **Why it is needed.** Crew requests are otherwise rules of thumb ("direct to" a downstream waypoint, or climb higher as weight falls) made with limited awareness of traffic and airspace. ATC denies them when they conflict with traffic, airspace or convection, and repeated denials discourage future requests. TAP can also evaluate an ATC-offered direct, which may not pay off depending on the wind. — [NASA TM-20210015876](https://ntrs.nasa.gov/api/citations/20210015876/downloads/NASA-TM-20210015876%20FINAL.pdf)
- **Operational evaluation.**
  - Flown on three TASAR-equipped Alaska Airlines Boeing 737-900ERs, July 2018 – April 2019. Virgin America had committed in 2016, but work continued only with Alaska after the merger.
  - Method: TASAR flights were paired with baseline flights on which TAP ran unseen.
  - Mean observed fuel reduction was 29.29 gal per flight for 2–4 h flights and 57.07 gal for flights over 4 h (38.90 gal/flight overall, all operators).
  - With an Alaska technical pilot in the front seat it was 67.84 gal, 130.96 gal and 74.48 gal respectively.
  - Only 24% of evaluated flights had a trained pilot operating from the front seat, so the authors call the figures conservative.
  - Extrapolated to the top 10 US airlines: 3,046 candidate aircraft and about 55.7 million gal/year.
  - Source: [NASA TM-20210015876](https://ntrs.nasa.gov/api/citations/20210015876/downloads/NASA-TM-20210015876%20FINAL.pdf)
- **Earlier simulation-based estimates** were over $5 million a year for Alaska Airlines (fuel, maintenance, depreciation). The Virgin America study notes TASAR requests would peak at 2–4 per hour per sector in high-altitude Oakland and Salt Lake City Center sectors. — [NTRS 20140012787 (Alaska)](https://ntrs.nasa.gov/api/citations/20140012787/downloads/20140012787.pdf); [NTRS 20150017049 (Virgin America)](https://ntrs.nasa.gov/api/citations/20150017049/downloads/20150017049.pdf)
- **Commercial version.** The commercial successor is called "Digital Winglets". A secondary source reports Alaska testing at about 2% fuel, or about 28,000 lb per 100 flights. TAP received a Federal Laboratory Consortium award. — [NASA Spinoff](https://spinoff.nasa.gov/node/11505); [FLC award: Traffic Aware Planner](https://federallabs.org/flc-highlights/awards/traffic-aware-planner)
- **FliteDeck Advisor (Boeing/Jeppesen).**
  - An EFB app giving tail-specific in-flight advice on profile (altitude and speed), fuel burn and schedule. It compares route-specific data against the existing flight plan, accounting for aircraft-specific degradation.
  - Needs no aircraft hardware or connectivity, and works on Airbus and Boeing fleets.
  - Claimed 1–2% fuel reduction in climb and cruise.
  - Trials: Etihad 787, 1.4% cruise fuel (about 350 kg fuel and 1,100 kg CO₂ per flight); Virgin Atlantic 787 over three months, 1.7% cruise fuel (about 1,900 kg CO₂ per flight).
  - 17 airlines were operating it by mid-2022.
  - All figures are vendor or airline reported.
  - Sources: [Jeppesen FliteDeck Advisor 6.0 product sheet](https://ww2.jeppesen.com/wp-content/uploads/2019/02/Product-Sheet_Jeppesen-FliteDeck-Advisor-6.0.pdf); [Aviation Today 2022 (Etihad)](https://www.aviationtoday.com/2022/03/04/etihad-bringing-jeppesen-flitedeck-advisor-boeing-787-fleet/); [UK Aviation News (Virgin Atlantic)](https://ukaviation.aero/fia22-virgin-atlantic-selects-boeing-jeppsen-flightdeck-advisor-to-reduce-fuel-costs/amp/); [Aviation Today, Farnborough 2022](https://www.aviationtoday.com/2022/07/22/boeing-digital-apps-and-services-farnborough-air-show/)
- **FMS step-climb horizon.** Current FMS cruise optimisation evaluates step-climb benefit only over the next 250–500 NM (Boeing patent background). — [US11257382](https://patents.google.com/patent/US11257382)

### Inferences
- Architecture lesson: the certified (safety-critical) path stays simple and deterministic. Optimisation runs as an uncertified advisor that proposes changes, and an authority (ATC) approves them. This maps cleanly onto a drone C2 design where a node's local agent proposes a re-route and the operator or airspace system (UTM/USS) approves it.
- Background knowledge: TAP's optimiser is reported in NASA literature as a pattern-search / genetic-algorithm style search over lateral and vertical candidates, with conflict probing against ADS-B traffic and special-use airspace. I could not confirm this from the fetched pages.
- **Transfer to drones.** Continuous en-route re-optimisation with fresh winds and traffic, with each option showing its fuel or time delta, is cheap and high-value for long-endurance turbofan VTOL. For short quadcopter missions the benefit is in avoiding re-planned obstacles and airspace, not fuel percentages.

### Gaps
- Airbus' in-flight optimisation tools (NAVBLUE/Airbus apps and Skywise-based fuel efficiency tools) are not covered by sources I reached.
- I found no public detail on Honeywell, GE or Thales FMS trajectory-prediction algorithms (integration step, wind blending) beyond patents.

## 4. ATM concepts: TBO, FF-ICE, SESAR free route, NextGen, NASA ATD and DWR/MFCR

### Takeaway
The ATM direction is trajectory-based operations. The flight plan becomes a negotiated 4D trajectory: FF-ICE eFPL now, post-departure negotiation from FF-ICE Release 2. In Europe, free route airspace (FRA) has replaced most fixed upper-airspace routes, so airline planners optimise point-to-point within constraints. In the US, NASA tools (DWR, MFCR, TASAR, ATD-2) add ground-based or airborne "find a better reroute" automation inside the existing clearance system. Measured benefits are minutes per flight. Routes are planned against hard constraints (airspace availability, restrictions, slots, time windows), then accepted or rejected by a central authority.

### Cited Findings
- **FF-ICE.**
  - An ICAO initiative to replace the 2012 ICAO flight plan by 2034 and move toward trajectory-based operations.
  - In the EU, FF-ICE Release 1 is mandated under Implementing Regulation (EU) 2021/116 (Common Project 1), with a target date of 31 Dec 2025.
  - The eFPL becomes the primary flight-plan data source after 2025, with full provision and usage in 2032.
  - The EUROCONTROL Network Manager has been the first and only FF-ICE services unit since 2022.
  - Air France finished its implementation in December 2025.
  - FPL2012 and eFPL coexist during the transition, and one may be accepted while the other is rejected because the trajectories differ.
  - Release 2 will cover post-departure trajectory negotiation.
  - Sources: [EUROCONTROL Flight Dispatcher Days 2025: FF-ICE regulatory requirements](https://www.eurocontrol.int/sites/default/files/2025-03/eurocontrol-flight-dispatcher-days-2025-ff-ice-regulatory-requirements.pdf); [EUROCONTROL FF-ICE concept](https://www.eurocontrol.int/concept/flight-and-flow-information-collaborative-environment); [SESAR JU: transforming flight planning](https://www.sesarju.eu/node/5434)
- **Free route airspace (FRA).**
  - Enhanced FRA operations (CP1 family 3.2.2) are implemented in most applicable areas, with completion expected by 2026.
  - The June 2024 CP1 cost-benefit update expects cross-border FRA to give the largest CO₂ savings in its airspace package by 2030.
  - MUAC's round-the-clock (H24) FRA is estimated to save 40 t fuel and 150 t CO₂ per day if all flights use it.
  - Borealis FRA (Nordic and Baltic states, 2018–2020) reports more than 151,281 t of CO₂ saved.
  - FRAMaK (Maastricht–Karlsruhe) estimated 1.5 million NM, about 9,000 t fuel and 30,000 t CO₂ per year.
  - SECSI FRA estimated up to 1,940 NM, 285 min and 8,000 kg fuel per day.
  - All of these are projections or self-reported.
  - Sources: [EUROCONTROL Showcase Summit: CP1 and cleaner skies (2025)](https://www.eurocontrol.int/sites/default/files/2025-11/eurocontrol-showcase-summit-cp1-contributing-to-cleaner-european-skies.pdf); [EUROCONTROL MUAC H24 FRA](https://www.eurocontrol.int/news/muac-implements-h24-fra); [Borealis](https://www.borealis.aero/Initiatives.49.aspx); [SESAR cross-border free routes](https://www.sesarju.eu/node/3247); [SESAR: free route, direct routing](https://www.sesarju.eu/sesar-solutions/free-route-through-use-direct-routing-flights-both-cruise-and-vertically-evolving); [SESAR user-preferred routing](https://www.sesarju.eu/sesar-solutions/user-preferred-routing)
- **NASA Dynamic Weather Routes (DWR).** A ground-based tool trialled with American Airlines at Fort Worth Center that finds time-saving corrections to convective-weather reroutes.
  - January 2013 – September 2014: an estimated 3,290 flying minutes saved on 526 AA revenue flights, 48 of which saved 15 minutes or more.
  - Other NASA papers give about 10 min per flight overall, or 6.2 min per flight over 538 flights from July 2012 to September 2014. The figures differ by sample.
  - Examples: a DFW–Buenos Aires 777 saved 26 min; a DFW–New Orleans MD-82 saved 31 min and about 3,600 lb fuel.
  - The 2013 potential at Fort Worth Center was 148,922 min over 15,096 flights (9.9 min/flight), against about 3.2 min/flight from route changes made without DWR.
  - Many DWR advisories were never followed by a recorded amendment.
  - Sources: [NTRS 20140010350](https://ntrs.nasa.gov/api/citations/20140010350/downloads/20140010350.pdf); [NTRS 20140013224](https://ntrs.nasa.gov/api/citations/20140013224/downloads/20140013224.pdf); [NASA Ames: tool helps airliners minimise weather delays](https://www.nasa.gov/centers-and-facilities/ames/nasa-tool-helps-airliners-minimize-weather-delays); [DWR webinar, April 2014](https://aviationsystems.arc.nasa.gov/research/strategic/DWR%20Webinar_29April2014_Final_20140428.pdf)
- **NASA Multi-Flight Common Route (MFCR, part of ATD-3).**
  - Helps traffic managers update weather-avoidance reroutes that have gone stale as convection evolves.
  - Groups flights that share a downstream segment into one common reroute, which cuts the number of advisories controllers must evaluate.
  - Inputs: flight plans, wind fields and the predicted evolution of convective weather.
  - Users: traffic management coordinators at Air Route Traffic Control Centers and specialists at the ATC System Command Center.
  - It is the ground half of ATD-3's air/ground integration; TASAR is the airborne half.
  - Sources: [NTRS 20170011345](https://ntrs.nasa.gov/api/citations/20170011345/downloads/20170011345.pdf); [MFCR ConOps NASA/TM-2018-219714](https://ntrs.nasa.gov/api/citations/20180004053/downloads/20180004053.pdf); [NASA ATD-3](https://aviationsystems.arc.nasa.gov/research/strategic/atd3.shtml); [NTRS 20210021215](https://ntrs.nasa.gov/citations/20210021215)
- **NASA ATD-2.** An integrated arrival/departure/surface (IADS) system. Phase 3 was evaluated in the North Texas Metroplex (November 2020 – September 2021) with American, Southwest and Envoy, and used trajectory option sets (TOS) for departures. — [Coupe, DASC 2022 (NTRS)](https://ntrs.nasa.gov/api/citations/20220009868/downloads/20220009868%20Coupe%20DASC%202022.pdf); [ATD-2 Phase 3 ConUse](https://aviationsystems.arc.nasa.gov/publications/atd2/tech-transfers/1_High-Level_and_Project_Documents/1.1-08%20ATD2_1001b_Phase_3_ConUse_Final_20200716_update.pdf)

### Inferences
- What this means for route planning: (1) the planner must output a 4D trajectory (positions with times) that another authority checks against constraints. (2) The user can supply alternatives ranked by preference (trajectory option sets), and the authority picks a feasible one. (3) In flight, optimisation means proposing amendments, not acting unilaterally. (4) Grouping flights on a common reroute (MFCR) cuts controller workload. That fits drone fleets, where many assets share corridors.
- Background knowledge, not fetched: ICAO's TBO concept and the Global Air Navigation Plan (GANP) define "4D trajectory" with controlled times of arrival (CTAs) at merge points. The FAA's NextGen TBO uses time-based flow management (TBFM) and metering. Drone UTM (FAA UTM ConOps, EU U-space) adopts the same shape: operational intent volumes in 4D, strategic deconfliction among service providers, and conformance monitoring.
- **Transfer to drones.** The FF-ICE pattern (file a 4D trajectory, receive accept/reject plus reasons, renegotiate) is the same as U-space flight authorisation. The C2 route planner should produce time-stamped 4D intent with tolerance volumes, not just waypoint lists.

### Gaps
- I did not retrieve ATD-1 (interval management / terminal sequencing and spacing) results, the measured ATD-2 delay savings, FAA TBO deployment status for 2025–26, or US FF-ICE status.
- I did not fetch ICAO Doc 9854 or the GANP text directly.

## 5. Aircraft performance models: BADA 3/4, OpenAP, Poll–Schumann, airline performance factors

### Takeaway
Trajectory predictors use a point-mass total-energy model: (Thrust − Drag)·V = m·g·dh/dt + m·V·dV/dt. They combine it with drag polar, thrust and fuel-flow models that depend on mass, altitude, Mach and ISA deviation.
- BADA 3 (EUROCONTROL, under 20 coefficients per type, nominal envelope) is the ATM workhorse.
- BADA 4 (over 50 coefficients, full envelope including non-clean configurations) is more accurate.
- OpenAP and Poll–Schumann are open alternatives.
- Airlines correct manufacturer data per tail with a performance factor from Aircraft Performance Monitoring (APM), refreshed monthly or more often.

### Cited Findings
- **Total energy model.** BADA's total energy model equates the work done by forces on the aircraft to the rate of change of potential and kinetic energy. Fuel consumption is a separate model. The BADA 3 user manual gives thrust, drag and fuel coefficients for each type. — [EUROCONTROL BADA 3 user manual](https://www.eurocontrol.int/sites/default/files/library/007_User_Manual_BADA_3_4.pdf); [Overview of the BADA aircraft performance model](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/overview-bada-apm.pdf)
- **BADA 4 vs BADA 3.** BADA 4 covers the complete flight envelope; BADA 3 only the nominal envelope. A BADA 4 type has more than 50 coefficients against fewer than 20 for BADA 3. BADA 4 is validated including non-clean configurations, and EUROCONTROL concludes it can be used with complex instructions and operating regimes where BADA 3 is limited. BADA 3's mean RMS vertical-speed error is under 100 fpm across ISA+0 to ISA+20, adequate for many ATC/ATM uses when weight and speed are known. A secondary copy gives BADA 4 conditions from ISA−20 to ISA+30 (not confirmed in an official source). — [EUROCONTROL: Advanced aircraft performance model for ATM](https://www.eurocontrol.int/publication/advanced-aircraft-performance-model-atm-analysis-bada-model-capabilities); [ICAO NACC BADA workshop 2023](https://www.icao.int/NACC/Documents/Meetings/2023/BADA/BADA-P02.pdf); [UPC: trajectory prediction with BADA family 4](https://upcommons.upc.edu/entities/publication/3c216e0a-291b-4d60-bc1e-3eb4984c1fb1/full)
- **Licence and ageing.** BADA is licensed by EUROCONTROL, and wrappers such as pycontrails clip fuel flow to BADA's nominal, high and low tabulated ranges per phase. BADA does not model fleet-ageing engine degradation, so it tends to underestimate absolute fuel burn. — [pycontrails BADA 4](https://py.contrails.org/api/pycontrails.ext.bada.BADA4.html); [arXiv 2509.23307 (Neural ODE flight dynamics)](https://arxiv.org/pdf/2509.23307)
- **OpenAP (TU Delft, open source).** Engine data comes mainly from the ICAO engine emissions databank. Fuel flow uses polynomials adapted from the Acropole model. It includes a BADA wrapper for licence holders. — [OpenAP on PyPI](https://pypi.org/project/openap/); [OpenAP README](https://cocalc.com/github/junzis/openap/blob/master/README.md)
- **Poll–Schumann (*The Aeronautical Journal*, 2021).** Given type, altitude, mass, temperature and Mach, it estimates theoretical overall engine efficiency and fuel flow in cruise. It is implemented in pycontrails. — [pycontrails Aircraft Performance](https://py.contrails.org/notebooks/AircraftPerformance.html)
- **Airline performance factor.** Airbus APM compares measured parameters with the manufacturer's nominal values to give a measured specific range (NM/kg). From that it computes a fuel factor (the difference in specific range), which feeds the flight-planning fuel policy, and a performance factor, which pilots enter into the FMS (MCDU/CDU). NAVBLUE's Performance Factor Optimizer on Skywise automates the delta-specific-range calculation and the resulting FMS and flight-planning factors. Vendors claim degradation can vary by up to about 1% month to month while traditional APM updates come monthly at best (vendor marketing). — [Zagreb thesis on Airbus APM](https://repozitorij.fpz.unizg.hr/islandora/object/fpz:2706/datastream/PDF/view); [Airbus: Skywise and the Performance Factor Optimizer](https://www.aircraft.airbus.com/en/newsroom/news/2020-04-skywise-leverages-performance-factor-optimizer-app-from-navblue); [OpenAirlines: monitoring degradation](https://blog.openairlines.com/how-to-monitor-aircraft-performance-degradation-with-accuracy); [Aircraft IT: why tail-specific models matter](https://www.aircraftit.com/articles/why-tail-specific-performance-models-matter)

### Inferences
- **Transfer to drones.**
  - The point-mass total-energy model with per-airframe correction factors is the right structure for a 2–200 kg turbofan VTOL delta wing. Use a drag polar CD = CD0 + k·CL², thrust and TSFC tables against altitude, Mach and ISA deviation, and mass decreasing with fuel burn.
  - For electric aircraft, fuel flow becomes battery power: P = (D·V + m·g·ḣ)/η for fixed wing. For rotors, use momentum-theory hover power plus parasite power, with mass constant.
  - The airline practice of a learned per-tail "performance factor", updated from flight logs, transfers directly. Each drone node can keep its own factor, updated after each flight, consistent with the project's "on-board decision data" direction.
- Data-driven refinement is moving from monthly APM factors toward tail-specific models (Jeppesen's tail-specific FliteDeck Advisor, NAVBLUE PFO, and research such as neural ODEs).

### Gaps
- I did not retrieve the BADA 4 equations (thrust and fuel coefficient forms) from a primary EUROCONTROL source, or published BADA 4 error statistics (for example Gallo et al., DASC 2006).

## 6. Weather hazards in dispatch: SIGMET, convection, turbulence (GTG), icing (CIP/FIP)

### Takeaway
In practice, hazards enter the planner two ways. Forbidden areas (severe SIGMETs, convective areas, operator-chosen avoidances) are hard constraints. Graded hazards (turbulence and icing by severity) are a cost or an operator-selectable avoid/ignore. GTG and similar gridded products are mainly strategic route-planning inputs. Avoidance costs time, and dispatchers historically picked the first pre-defined company route that avoided weather, with little optimisation.

### Cited Findings
- **Avoidance traversal patent.** It describes graded avoidances: a turbulence avoidance carries a severity of light, moderate or severe, and the operator decides whether each avoidance is avoided or disregarded in routing. — [US10490091](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/10490091)
- **GTG (NCAR).** GTG is derived from numerical weather prediction forecasts and is most useful for strategic route planning to avoid turbulence. — [NCAR RAL: Avoiding Turbulence](https://ral.ucar.edu/node/2315)
- **Cost of avoidance.** A NASA study found turbulence avoidance requires additional flight time. — [NTRS 20180004159](https://ntrs.nasa.gov/api/citations/20180004159/downloads/20180004159.pdf)
- **Avoidance alongside cost optimisation.** Node-based trajectory prediction with turbulence avoidance has been studied alongside airline cost optimisation (fuel, time, overflight). — [Cheung 2018](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/Cheung-2018-Meteorological_Applications.pdf)
- **Dispatcher practice (2002 study, historical).** Dispatchers often chose the first pre-defined company route that avoided weather, with little regard for fuel or time, and avoidance criteria varied between dispatchers. — [Dorneich et al. 2002](https://www.imse.iastate.edu/dorneich/files/2013/02/2002-06-20_SMC_AWIN.pdf)
- **Convective weather in ATM.** Convective weather is handled by ground automation that reroutes around predicted cell evolution using winds (NASA DWR and MFCR; see section 4). — [NASA ATD-3](https://aviationsystems.arc.nasa.gov/research/strategic/atd3.shtml)
- **In-flight alerting.** SITAONAIR and DTN added weather alerting to AIRCOM FlightTracker, alerting dispatch to hazards along active routes. — [African Aerospace](https://www.africanaerospace.aero/sitaonair-and-dtn-launches-weather-alerting-to-aircom-flighttracker.html)

### Inferences
- A sensible drone design copies this: forbidden polygons (SIGMET, convective cells, temporary flight restrictions) as hard constraints. Graded fields (turbulence or eddy dissipation rate, icing probability, wind gust, precipitation) are edge costs whose weights depend on the airframe. Small UAS are far more sensitive to turbulence, icing and gusts, so the thresholds that become hard limits are much lower. Each forbidden area should carry a time window: SIGMETs and convective forecasts are valid for a time, so a 4D search can pass an area after it expires or before it forms.
- Background knowledge, not verified in this session: CIP/FIP (current/forecast icing products) and GTG are US Aviation Weather Center gridded products. Commercial dispatch systems ingest them, along with WAFS gridded turbulence, icing and cumulonimbus products, as overlays and as optimiser avoidance layers.

### Gaps
- I found no vendor documentation of how a commercial optimiser turns GTG severity or icing probability into numeric costs or thresholds, or of SIGMET-to-constraint mapping rules.

## 7. Military mission planning (JMPS, PFPS; terrain following and threat-aware routing)

### Takeaway
I found no public algorithmic description of JMPS or PFPS (PFPS is historical; JMPS is its successor). Public sources describe the classic techniques behind military route planners:
- dynamic programming or graph search over a terrain grid, with a cost combining fuel/time and threat exposure;
- terrain masking, using line-of-sight from threat radars over a digital elevation model;
- path trees that respect aircraft dynamics (NASA Dynapath, historical);
- patents with exposure-time-based cost functions.

### Cited Findings
- **NASA DP route planner (historical).** A NASA evaluation of a dynamic-programming route planner for preflight and in-flight replanning when new threats appear. It meets most route-planning requirements and uses terrain masking of threats, based on the threat model and the terrain near the threat, to maximise the probability of avoiding them. — [NTRS 19920024365](https://ntrs.nasa.gov/api/citations/19920024365/downloads/19920024365.pdf)
- **Dynapath and Dynaplan (historical).** Dynapath builds a tree of feasible flight paths that includes aircraft dynamics, with navigation and manoeuvring handled separately. Dynaplan software covers threat masking and route optimisation. — [NTRS 19870011549](https://ntrs.nasa.gov/api/citations/19870011549/downloads/19870011549.pdf); [NTRS 19890014957](https://ntrs.nasa.gov/api/citations/19890014957/downloads/19890014957.pdf)
- **Exposure-time-based cost function patent.** Route planning that minimises a cost built from time exposed to threats. — [US11640765](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/11640765)
- **Patent: optimising aircraft flight path (historical).** — [US4812990](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/4812990)
- **ICAS 2000 paper** on terrain-following / terrain-avoidance and threat route planning. — [ICAS 2000 paper ICA1113](https://icas.org/ICAS_ARCHIVE/ICAS2000/PAPERS/ICA1113.PDF)
- **Aggressive aircraft manoeuvre planning** for low-altitude flight. — [Stottler Henke, AIAA Infotech 2012](https://stottlerhenke.com/wp-content/uploads/2014/12/aiaa_infotech_2012_aggressive_aircraft_maneuvers1.pdf)
- **BAE Systems terrain avoidance** evaluates thousands of candidate routes in a fraction of the time of manual planning. — [Search result summary; see ICAS/NTRS sources above]
- **3D-terrain threat routing (2022).** A *Drones* paper plans attack-UAV missions with threats in 3D terrain, using terrain flight paths for ingress and egress. — [Drones, January 2022 (DOAJ)](https://doaj.org/article/c08a1c3690794fae9d851048c57ca9c5)

### Inferences
- **Transfer to drones.** Threat-exposure and visibility costs computed from a digital elevation model (line-of-sight masking) transfer directly to low-altitude drones. They can serve as "detectability" or "radio-link-shadow" costs, and as terrain clearance for terrain following and terrain avoidance on a fixed wing. Path trees that respect dynamics (turn radius, climb gradient) are the military analogue of kinodynamic planners, and matter most for the turbofan delta wing.

### Gaps
- No public JMPS or PFPS algorithm documentation was found. The BAE claim came from a search snippet without a confirmed primary URL, so treat it as unverified.
