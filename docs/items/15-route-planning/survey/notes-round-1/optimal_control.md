# Continuous trajectory optimisation / optimal control for A-to-B flight through wind, weather and terrain

Scope note: research done 2026-11-06 with about 15 web searches and fetches. Many findings come from abstracts or search snippets, not full texts; these are marked. Claims marked "background (not verified this session)" come from the researcher's prior knowledge and have no fetched source. The report writer should treat them as lower confidence or leave them out.

## 1. Zermelo's navigation problem and its extensions; wind-optimal routing in practice

### Takeaway
Minimum-time flight through a known wind field is Zermelo's problem. Pontryagin's principle gives a closed-form heading law, and a full route then needs a two-point boundary-value problem (TPBVP) solved by shooting. NASA's Sridhar, Ng, Grabbe and colleagues built practical wind-optimal routing on this for airliners, and Jardin and Bryson added neighbouring-optimal feedback. Reported gains are about 1–3% of fuel on most flights and up to about 10% on long oceanic ones. On short urban eVTOL flights the gain is below 2.5%.

### Cited Findings
- Techy (2011) revisits Zermelo's problem for a planar, time-varying flow with a vortical singularity. Zermelo's formula is a differential equation for heading that depends on the partial derivatives of the flow, and the route problem reduces to a TPBVP solved by shooting. The paper notes that direct trajectory optimisation has been explored as an alternative. — [Techy, Intelligent Service Robotics 2011](https://unpaywall.org/10.1007%2FS11370-011-0092-9)
- Techy and Woolsey (JGCD 2009) did minimum-time UAV path planning in steady uniform wind (cited by the 2011 paper; content not seen). — [Techy 2011](https://unpaywall.org/10.1007%2FS11370-011-0092-9)
- Chakrabarty and Langelaan (2013) plan for a small UAV in a 4D (space and time) wind field and target minimum-energy paths for a glider, not minimum time. They note that earlier work considered only steady uniform wind and minimum time. — [Chakrabarty & Langelaan, Penn State](https://www.aero.psu.edu/avia/pubs/ChaLan13.pdf)
- "Constrained Path Planning and Guidance in General Wind Fields" (ICRA 2021) applies Pontryagin's Minimum Principle to 2D point-to-point UAV flight with a desired airspeed profile. It derives an analytical expression for the minimum-time optimal heading. — [AMiner record](https://www.aminer.org/pub/6179332391e01121e96167dd/constrained-path-planning-and-guidance-in-general-wind-fields)
- Markvorsen and Pendás-Recondo (arXiv 2025) treat time- and position-dependent Zermelo navigation with Lorentz–Finsler geometry. This is the modern theory line. — [arXiv 2508.07274](https://web3.arxiv.org/pdf/2508.07274)
- Jardin and Bryson, "Neighboring Optimal Aircraft Guidance in Winds", JGCD 24(4):710–715 (2001), seminal. It extends neighbouring-optimal control to changes in the dynamic model, optimises horizontal trajectories in general wind fields with time-varying linear feedback gains, and treats winds as extra states. — [JGCD record](https://bvbvf1.bib-bvb.de/vufind/PrimoRecord/cdi_aiaa_journals_2_4798_pdf_fulltext); [US patent 6600991](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/6600991)
- Jardin's NASA patent US 6600991: on 2,500 and 6,000 nmi example flights, the flight time of the optimal solution differed from the nominal by 3.4–5%. — [Justia patent](https://patents.justia.com/patent/6600991)
- Grabbe, Sridhar and Cheng (ATC Quarterly 2007), Central East Pacific routes: wind-optimal routing saves an estimated 192–347 kg of fuel and 4.8–9.9 min per flight. — [TRID](https://trid.trb.org/view.aspx?id=840686)
- Ng, Sridhar and Grabbe (IEEE/AIAA DASC 2012) combine minimum-time horizontal routes in winds with a fuel-optimal vertical profile, tested on cargo flights from Anchorage. Single-altitude international flights saved about 1–3% of fuel, trans-oceanic routes up to about 10%, and domestic routes up to about 3%. Savings grow with trip length and depend on winds and aircraft type (abstract only). — [catalogue abstract](https://vufind-test.katalog.k.utb.cz/SummonRecord/FETCH-LOGICAL-c223t-3944f99cbf4aeae6b52b52b151dd06ffc297fee06123afa4eea242710295d6403)
- Sridhar et al. (AIAA 2014, North Atlantic): savings depend on how inefficient the existing flight plans are, on the weather and on the city pair. — [AIAA 2014-2583](https://zendy.io/pdf-viewer/10.2514/6.2014-2583)
- Rodionova and Sridhar, NASA TM (2017), on trajectory optimisation with contrail avoidance in winds: cites up to 10% fuel savings from wind-optimal routes. — [NTRS 20180002629](https://ntrs.nasa.gov/api/citations/20180002629/downloads/20180002629.pdf)
- NASA (2022), short urban eVTOL flights: wind-optimal benefit below 2.5%, judged a small operational advantage. — [NTRS 20220015149](https://ntrs.nasa.gov/citations/20220015149)
- Kakavitsas and Wolek, quadrotor take-off in an uncertain 1D wind field. Gaussian-process regression estimates the wind from shared sensors, and the estimate is fed as a known disturbance into a minimum-time optimal control problem solved with GPOPS-II. — [review summary](https://themoonlight.io/review/quadrotor-takeoff-trajectory-planning-in-a-one-dimensional-uncertain-wind-field-aided-by-wind-sensing-infrastructure)
- Guerrero, Escareno and Bestaoui (ICRA 2013): a time-optimal quadrotor that uses the wind to reach its next waypoint can save both time and energy. — [search summary of related literature](https://ar5iv.labs.arxiv.org/html/2004.00182)
- Yacef, Rizoug and Degaa (arXiv 2004.00182) pose energy-efficient quadrotor flight in wind as an optimal control problem. Their model covers rotor efficiency, actuator and battery losses, and on-board computing power. Validation is in simulation only. — [arXiv 2004.00182](https://ar5iv.labs.arxiv.org/html/2004.00182)
- The COMP4DRONES Mission Design and Optimization Tool computes energy-optimal trajectories in stationary wind fields with 6-DoF dynamics, battery state-of-charge constraints and battery-mass optimisation, for example in a rotating wind field. — [VUT tool sheet](https://www.fit.vut.cz/research/product-file/775/Mission_Design_and_Optimization_Tool.pdf)
- European free-route airspace (mostly a structural change rather than wind optimisation, given for context): the MUAC review reports 3–6 NM and 28–37 kg of fuel saved per flight, and free-route deployments are reported to save about 25,000 NM per day (2–3.5% of flight distance). — [aviation24.be on MUAC](https://www.aviation24.be/air-traffic-control/eurocontrol/aircraft-operators-reap-rewards-of-muac-airspace-changes-designed-to-optimise-free-route-airspace/amp/); [UPC study](https://upcommons.upc.edu/entities/publication/1fe1f5b3-e1af-40ee-9fed-cdc5591f43f8/full)

### Inferences
- The closed-form part of Zermelo is only the local heading law. A whole route still needs an iterative solve (shooting, or direct transcription). The analytic results are useful as a guidance law and as a check, not as a planner on their own.
- How much there is to gain scales with trip length relative to wind speed. Airliners at 450–500 kt over 5,000+ nmi gain a few percent. A small UAV at 15–25 m/s in 10 m/s winds has a much larger wind-to-airspeed ratio, so for the same trip the relative gain, and the risk of not being able to reach B at all, is larger. The NASA eVTOL figure (below 2.5%) applies only to short urban legs. This is an inference; I found no direct UAV-scale percentage.
- For an electric quadcopter or helicopter, the objective that matters is energy (battery state of charge). Minimum energy and minimum time differ because hover and forward-flight power curves are non-monotonic in airspeed. This follows from the energy-optimal papers cited above.
- Background (not verified this session): Zermelo (1931) is the seminal source. Airline flight-planning systems (Lido, Jeppesen, and similar) do wind-optimal routing in practice, usually on a graph of waypoints or tracks with a cost index (time cost vs fuel cost) rather than with continuous optimal control.

### Gaps
- I found no fetched source giving percentage gains from wind-optimal routing for small fixed-wing UAVs or quadcopters on real flights.
- I could not confirm how commercial airline flight-planning engines solve the problem internally (graph-based vs continuous). Vendors do not publish this.
- No Bakolas paper on Zermelo came up in the search, although his work on Zermelo–Voronoi problems is known to exist.

## 2. Direct methods (collocation, multiple shooting, pseudospectral) and tools; problem sizes, solve times, path constraints

### Takeaway
Direct transcription (collocation or multiple shooting) solved by an NLP solver (IPOPT, SNOPT) is the workhorse framing in research. It takes general nonlinear dynamics and path constraints: wind as a time-varying input, density as a function of altitude, obstacles as inequalities. Its limits are that it converges only to local optima, it depends heavily on the initial guess, non-convex obstacles are hard to handle (mixed-integer formulations or a seeded path), and solve times for whole routes run from seconds to minutes. Embedded real-time use is limited to short-horizon tracking with acados and similar tools.

### Cited Findings
- Soler et al. cast aircraft trajectory planning (with conflict avoidance) as a multiphase mixed-integer optimal control problem, using detailed nonlinear A320 dynamics and flight-envelope limits. Collocation transcribes it into a mixed-integer NLP, which is solved by a MINLP solver (CDC 2012, DOI 10.1109/CDC.2012.6426709). — [URJC record](https://burjcdigital.urjc.es/items/609ccf16-44eb-0c23-e053-6f19a8c0ba23/full); [UC3M e-archivo](https://e-archivo.uc3m.es/handle/10016/21070)
- González-Arribas, Soler, Sanjurjo-Rivo et al., "Robust Aircraft Trajectory Planning Under Wind Uncertainty Using Optimal Control", JGCD 41(3):673–688 (2018). Wind uncertainty comes from ensemble prediction system forecasts, the uncertainty in trajectory predictability is both quantified and reduced, and an ad-hoc optimal control method is used. — [UC3M e-archivo](https://e-archivo.uc3m.es/entities/publication/aee4c0f0-30ba-40e1-ab20-79a7f38e7844/full)
- The same group extended this to convective risk (Transportation Research Part C 2020), producing Pareto sets that trade predictability, convective risk and cost index on a North Atlantic crossing. They also wrote "Robust aircraft trajectory planning under uncertain convective environments with optimal control and rapidly developing thunderstorms" (Aerospace Science and Technology 2019). — [UC3M e-archivo](https://e-archivo.uc3m.es/entities/publication/5bb47b6d-c4dd-49a4-afae-8650483824cd/full); [search result](https://core.ac.uk/download/387840005.pdf)
- Telling evidence on cost: Andres, González-Arribas and Soler (2022) moved to an iterative graph-deformation method, and they needed parallel GPU programming to bring computation down to near-real-time. — [UC3M e-archivo](https://e-archivo.uc3m.es/entities/publication/0f5c4f8a-7e2f-49d7-b1fe-de79b8a2c2c2/full)
- Dymos (NASA, on OpenMDAO) is a collocation-based optimal-control library. It has been coupled with OpenAeroStruct aerostructural analysis for UAV design and trajectory co-optimisation (Bakhshi et al., AIAA Aviation 2025). This is mainly a design/MDO tool, not an operational planner. — [MDO Lab](https://mdolab.engin.umich.edu/bibliography/Bakhshi2025)
- GPOPS-II with an SQP solver is used for multi-UAS minimum-time trajectories with obstacle avoidance, seeded with Dubins paths to cut computation time. — [arXiv 2303.16951](https://arxiv.org/pdf/2303.16951)
- A 2024 Acta Astronautica paper (Chinese) reports a mixed-integer SOCP method for no-fly-zone trajectories that needs about 20% of GPOPS's solve time and has stronger global search. Its average solve time is about 10 s on random scenarios. — [Acta Astronautica 45(5) 2024](https://search.napstic.cn/literature/periodical/010yhxb202405008)
- Bouček, Flídr and Straka (Lazy Theta* + Chebyshev pseudospectral, UAV): an initial guess from boundary conditions only, with no path information, failed to find trajectories in scenarios with one or two obstacles. — [ZČU repository](https://dspace.zcu.cz/items/d74726a2-c3d5-4882-a32a-c04e154c1356/full)
- Handling non-convex obstacles: Zhang, Liniger and Borrelli's optimisation-based collision avoidance (OBCA) reformulates obstacle avoidance with duality into smooth constraints. A* produces an obstacle-free path that initialises the position states, and the optimiser then fixes the dynamics violations. — [arXiv 1711.03449](https://arxiv.org/pdf/1711.03449)
- Safe-flight-corridor SCP for fixed-wing UAVs: convex polyhedral corridors are built around a front-end path, so the back-end optimisation only sees convex constraints. — [BIT record](https://pure.bit.edu.cn/en/publications/safe-flight-corridor-constrained-sequential-convex-programming-fo/fingerprints)

### Inferences
- How wind, temperature and density enter: as known, time-varying inputs to the dynamics (wind in the kinematics, density in the aero and propulsion models). They have to be smooth (interpolated, differentiable) for gradient-based NLP solvers, so gridded NWP data (GRIB) has to be splined. This is a standard modelling requirement inferred from the methods; no source in this session states it directly.
- Hard weather areas (convective cells, icing) and terrain are non-convex. The approaches in the literature are (a) mixed-integer formulations (Soler; MISOCP), which are costly; (b) soft penalty or risk costs (González-Arribas convective risk); (c) a corridor or seed path from a global search, so the optimiser stays in one homotopy class (SFC-SCP, OBCA + A*, Lazy Theta*). In practice (c) dominates.
- For an onboard (ARM SoC) planner, a whole-flight direct-collocation solve of seconds to minutes is acceptable for pre-flight or occasional re-planning. It is not a control-loop technique.
- Background (not verified this session): GPOPS-II (Patterson & Rao, ACM TOMS 2014) is commercial MATLAB software using hp-adaptive Radau collocation. PSOPT is open-source C++. CasADi (Andersson et al. 2019, Math. Prog. Comp.) plus IPOPT (Wächter & Biegler 2006) is the de facto open-source stack. FORCESPRO (Embotech) is commercial with embedded code generation. Betts' "Practical Methods for Optimal Control Using Nonlinear Programming" (SIAM, 2nd ed. 2010) is the standard reference and reports problems with tens of thousands of NLP variables. Typical full-flight aircraft transcriptions have hundreds to a few thousand nodes and solve in seconds to minutes on a desktop.

### Gaps
- I found no fetched benchmark giving absolute GPOPS-II or CasADi/IPOPT solve times for a whole flight with a gridded NWP wind field and terrain.
- No source quantified the cost of terrain-clearance constraints from a DEM inside a collocation NLP (for example, how smooth the terrain has to be made).
- No fetched source covered the Rodionova/Sbayti/Delahaye survey or Betts' book directly.

## 3. Convex and sequential convex programming (lossless convexification, SCvx, GuSTO) for UAV, eVTOL and fixed-wing

### Takeaway
SCP is mature for rocket landing and spacecraft. For aircraft and UAVs it is an active research area: quadrotor and fixed-wing motion planning, perching, and corridor-constrained planning. It is fast and embeddable, but its convergence guarantees are local and it needs a seed path for non-convex obstacles. I found no SCP paper that explicitly optimises through a time-varying wind field for fixed-wing UAVs.

### Cited Findings
- Malyuta, Reynolds, Szmuk, Lew, Bonalli, Pavone and Açıkmeşe, "Convex Optimization for Trajectory Generation" (arXiv 2106.09125, 2021; tutorial later in IEEE Control Systems Magazine): a tutorial on lossless convexification (LCvx), SCvx and GuSTO. Applications listed include rocket landing, hypersonic re-entry, rendezvous, fixed-wing and quadrotor motion planning. It mentions flights by NASA, Masten, SpaceX and Blue Origin. — [arXiv 2106.09125](https://arxiv.org/abs/2106.09125)
- Song et al. (Aerospace Science and Technology, Oct 2023) use SCP with Chebyshev collocation for a fixed-wing UAV perching manoeuvre (snippet only; no wind). — [NWPU record](https://pure.nwpu.edu.cn/en/publications/a-computationally-efficient-sequential-convex-programming-using-c/)
- Miao et al.: hierarchical SCP for UAVs, with sparse A* making the initial path and SCP refining it (snippet only). — [BIT record](https://pure.bit.edu.cn/en/publications/hierarchical-trajectory-sequential-convex-programming-method-for-/)
- Adajania et al. (arXiv 2109.12609, 2021) reformulate 3D fixed-wing trajectory optimisation as a multi-convex problem and report faster solves than SQP in ACADO on embedded hardware. — [arXiv 2109.12609](https://arxiv.org/pdf/2109.12609)
- Li, Zhu and Elahi (Algorithms, July 2024): SCP for UAV nonlinear optimal control, with approximated collision-avoidance constraints. — [DOAJ](https://doaj.org/article/174e8bcb9bbf4bf3b39add3931fd600a)
- A wind-aware gliding planner (Morando et al., arXiv 2605.15619, 2026) uses Bernstein-polynomial optimisation, not SCP. It was the only wind-explicit result in this search. — [arXiv 2605.15619](https://arxiv.org/pdf/2605.15619)

### Inferences
- SCP's guarantees (SCvx, GuSTO) are convergence to a stationary point or local optimum of the non-convex problem, given trust regions and penalty handling. They are not global optimality guarantees. Lossless convexification is exact only for specific problem classes, such as powered descent with certain control constraints. Fixed-wing aerodynamics with wind generally do not fall in those classes. This is inferred from the tutorial's framing; the abstract alone does not state it.
- Because each SCP iteration is a convex QP or SOCP with predictable cost, SCP suits embedded companion computers better than general NLP. This is why it fits on-board re-planning.

### Gaps
- No source gave SCvx or GuSTO solve times on ARM hardware for UAV-scale problems.
- No eVTOL-specific SCP study turned up.

## 4. Indirect methods (Pontryagin), dynamic programming, HJB and level-set reachability for minimum time in flows

### Takeaway
Indirect methods give exact optimality conditions but are fragile, because the costate needs a good guess and inequality constraints are hard to handle. The level-set (HJ) approach of Lolla and Lermusiaux is the rigorous global method for minimum time in time-varying flows. It gives the globally time-optimal path and the reachable set without heuristics, but it is grid-based, so its cost grows exponentially with state dimension. It is practical for 2D/3D position plus time, with a point-mass vehicle model, and not for full dynamics.

### Cited Findings
- Lolla, Lermusiaux, Ueckermann and Haley, "Time-optimal path planning in dynamic flows using level set equations: theory and schemes", Ocean Dynamics 64(10), 2014 (DOI 10.1007/s10236-014-0757-y). They derive a modified level-set equation whose solution gives the time-optimal path in any continuous flow. It is validated on a Rankine vortex with an analytic solution, unsteady double gyres, and flow past an island. — [MIT DSpace](https://dspace.mit.edu/handle/1721.1/98278)
- Lolla, Haley and Lermusiaux, "…realistic applications", Ocean Dynamics 64(10), 2014 (DOI 10.1007/s10236-014-0760-3). It applies the method to swarms of underwater vehicles in the Philippine Archipelago using data-assimilative ocean forecasts, and covers reachability and fastest glider pick-up. — [MIT DSpace](https://dspace.mit.edu/handle/1721.1/98288)
- Lolla's 2012 MIT S.M. thesis: the PDE framework removes the need for heuristic control approaches. — [MIT DSpace](https://dspace.mit.edu/handle/1721.1/78212)
- Hamilton-Jacobi reachability (Bansal, Chen, Herbert, Tomlin overview, arXiv 1709.07523) solves the HJ PDE on a grid, so computation grows exponentially with state dimension. The toolboxes are ToolboxLS and helperOC, and the worked example is a 3D Dubins car. Mitigations include decomposition, linearisation, Hopf-Lax formulas and learned approximations (for example physics-informed neural networks). — [arXiv 1709.07523](https://arxiv.org/pdf/1709.07523)
- Other sources describe grid-based HJ as often intractable for high-dimensional coupled systems, an obstacle to real-time deployment, and limited to moderate dimension. — [arXiv 2210.13779](https://arxiv.org/abs/2210.13779); [Stanford CS224R report](https://cs224r.stanford.edu/projects/pdfs/Zeyuan%20Feng%20submission_416287718/CS224R_final_project_report_zf.pdf)
- Techy (2011) solves the Zermelo TPBVP by shooting, the classic indirect approach. — [Techy 2011](https://unpaywall.org/10.1007%2FS11370-011-0092-9)

### Inferences
- The level-set method fits A-to-B routing for a point-mass aircraft or drone in a forecast wind field well. The state is (x, y) or (x, y, z) plus time, for example 4D. It gives a global, not local, optimum and the whole reachable set (which also answers "can B be reached before the battery runs out?"). Its cost is a 2D/3D grid PDE solve: suited to a companion computer or ground station, not an MCU.
- The method came from ocean robotics (AUVs, gliders). I found no fetched paper applying it operationally to aircraft. The transfer is direct mathematically, but it is unproven in aviation use.
- Indirect or shooting methods are rarely used alone for routes with constraints. Their main use is the heading law (Zermelo) inside guidance, and verifying direct solutions.

### Gaps
- No measured runtime for level-set minimum-time planning at UAV mission scale (for example 100 km × 100 km × 3 km × 2 h) was found.
- No fetched source covered the 2016–2024 follow-ups (Subramani and Lermusiaux energy-optimal and stochastic versions) in detail, although they are believed to exist.

## 5. Receding-horizon / MPC for tracking and re-planning in wind; the global-route vs local-trajectory split

### Takeaway
NMPC with acados (SQP-RTI) runs on companion computers at 10–100 Hz for short horizons, and has been flight-tested on fixed-wing small UAS in wind. It is the local layer: it tracks a path and treats wind as a measured disturbance held constant over a few seconds of horizon. It does not plan the A-to-B route. On a Cortex-M7 MCU (STM32H743) acados NMPC is possible but slow (about 180 ms for a small pendulum example).

### Cited Findings
- Hirst, Reale and Frew (arXiv 2512.24326, 2025): two 3D path-following NMPC guidance laws (MPCC and CR-MPC) for fixed-wing small UAS, flight-tested at up to 36 m/s ground speed.
  - Hardware: NVIDIA Jetson Xavier NX companion computer over serial to a Cube Orange running PX4 v1.13.1.
  - Solver: acados with CasADi AD, SQP-RTI (one SQP iteration per control output), Gauss-Newton Hessian.
  - Horizon and rate: 5 s at Δt = 0.1 s (N = 50), running at 10 Hz.
  - Feedback times: MPCC mean about 20.5–23.2 ms (max 59 ms), CR-MPC mean about 15.7–17.4 ms (max 55 ms), lookahead baseline about 4.7 ms.
  - Wind: a disturbance input held constant over the horizon at the EKF's north/east estimate, with vertical wind assumed zero. Flight tests were in a 2–5 m/s gusty breeze.
  — [arXiv 2512.24326](https://arxiv.org/html/2512.24326v1)
- Earlier flight-tested fixed-wing NMPC in wind: Stastny et al. 2018 (ETH), Oettershagen et al. (explicit MPC + L1), and Yang et al., IEEE TCST 2021 (optimal path following with wind disturbance observers, flight tested). — [arXiv 2512.24326](https://arxiv.org/abs/2512.24326v1); [UCL Discovery](https://discovery.ucl.ac.uk/10188634/1/Optimal_Path_Following_for_Small_Fixed-Wing_UAVs_Under_Wind_Disturbances.pdf)
- acados on an STM32H743 (forum report, 400 MHz, pendulum NMPC example): 1.27 s at -O0 with no cache, 463 ms at -O3, and 182 ms at -O3 with D-cache, vs 19.2 ms on x64. — [acados forum](https://discourse.acados.org/t/working-example-for-stm32h7-cortex-m7-32-bit/406)
- Crazyflie 2.1 NMPC with acados (Barros et al. 2020) uses an off-board architecture because of the limited on-board compute: RTI SQP with Gauss-Newton and HPIPM partial condensing. — [arXiv 2010.11264](https://arxiv.org/abs/2010.11264)
- NMPCM (arXiv 2507.21259, 2025) claims faster solves than embedded ACADO and CasADi for quadrotor NMPC on resource-constrained microcontrollers. The abstract gives no numbers. — [arXiv 2507.21259](https://arxiv.org/abs/2507.21259)
- The acados project list includes a public STM32 example and embedded quadrotor deployments. — [acados docs](https://docs.acados.org/list_of_projects)

### Inferences
- The split that works in fielded systems: a global route (graph search or offline optimisation over the forecast field, minutes of horizon) feeds a local NMPC or path follower (seconds of horizon, measured wind). The local layer cannot see forecast wind beyond its horizon and assumes the wind is constant.
- On the hardware in question: an ARM SoC companion computer can run acados NMPC at 10–50 Hz and occasional whole-route re-optimisation in seconds. An STM32H743 is suited to a small NMPC at about 5 Hz at best, or to a pure-pursuit/L1-type path follower. Whole-route optimal control on the MCU is not realistic. This scales from the 182 ms pendulum figure; a 12-state aircraft model will be slower.

### Gaps
- No fetched paper gave NMPC solve times on a Raspberry Pi-class ARM SoC, or measured MCU times for a fixed-wing, VTOL or quadrotor model.
- No source specific to the turbofan VTOL delta-wing or the electric helicopter was found.

## 6. Non-convexity, local minima, initialisation: evidence for global search plus local optimiser

### Takeaway
The literature agrees: trajectory NLPs in obstacle and weather fields are non-convex, a solver converges to the local optimum near its seed, and a naive seed often fails outright. The standard remedy is a global discrete search (A*, Theta*, a dense graph, Dubins paths) that picks the homotopy class, followed by a local continuous optimiser (collocation, SCP, pseudospectral). Learned warm starts are an emerging extra.

### Cited Findings
- Lazy Theta* seeding of Chebyshev pseudospectral collocation for UAVs: guess quality directly affects convergence, and a guess from boundary conditions only failed with one or two obstacles. — [ZČU](https://dspace.zcu.cz/items/d74726a2-c3d5-4882-a32a-c04e154c1356/full)
- OBCA: an A* path initialises the position states and the NLP corrects the dynamics. — [arXiv 1711.03449](https://arxiv.org/pdf/1711.03449)
- Free-flight routing: a dense graph's shortest paths seed a locally convergent continuous optimiser. Efficiency depends on how dense the graph must be for a candidate to lie within the optimiser's domain of convergence. — [search result (ZČU proceedings)](https://dspace5.zcu.cz/bitstream/11025/55606/2/proceedings_svk_2024-24-25.pdf)
- A learning-based warm start cut optimiser iterations by about 36%, and solve time from 4.38 s to 1.44 s (3.04×), in an aerial-ground handover planner (2026). — [arXiv 2605.19562](https://arxiv.org/pdf/2605.19562)
- GPOPS-II seeded with Dubins paths reduces computation time for multi-UAS obstacle problems. — [arXiv 2303.16951](https://arxiv.org/pdf/2303.16951)
- Hierarchical A* + SCP (Miao et al.), and SFC-SCP with a front-end corridor. — [BIT](https://pure.bit.edu.cn/en/publications/hierarchical-trajectory-sequential-convex-programming-method-for-/); [BIT SFC](https://pure.bit.edu.cn/en/publications/safe-flight-corridor-constrained-sequential-convex-programming-fo/fingerprints)
- The Soler group's move from collocation optimal control to GPU graph deformation for near-real-time robust planning is indirect evidence that pure optimal control was too slow and too local for operational use. — [UC3M](https://e-archivo.uc3m.es/entities/publication/0f5c4f8a-7e2f-49d7-b1fe-de79b8a2c2c2/full)

### Inferences
- Optimisation is not by itself the right framing for the global A-to-B problem in a field with non-convex hazards and terrain. A global method (graph search over a 4D grid, or level-set/HJ for minimum time) has to choose which side of each hazard to pass. Continuous optimal control then adds value as a refinement: smooth, dynamically feasible, energy-optimal speed and altitude profiles within that corridor.
- The extra value of the local refinement over a good graph route is often small in percentage terms (the airline figures are a few percent overall, and most of that comes from choosing the route through the wind). The case for it is strongest where dynamics matter: climb/descent profiles, airspeed scheduling for battery energy, and tight terrain following.

### Gaps
- I found no controlled study isolating how much a local continuous optimiser improves on a fine-grid graph-search route for the same wind field.

## 7. Quantified gains (wind-optimal vs great-circle or fixed routes)

### Takeaway
Airliners: about 1–3% fuel on typical international flights, up to about 10% on long trans-oceanic flights, about 192–347 kg and 5–10 min per Central East Pacific flight, and 3.4–5% flight time in Jardin's long-haul examples. Urban eVTOL: below 2.5%. Small UAV: no reliable quantified figure found.

### Cited Findings
- Ng, Sridhar and Grabbe 2012: 1–3% fuel (single-altitude international), up to about 10% (trans-oceanic), up to about 3% (domestic). — [abstract](https://vufind-test.katalog.k.utb.cz/SummonRecord/FETCH-LOGICAL-c223t-3944f99cbf4aeae6b52b52b151dd06ffc297fee06123afa4eea242710295d6403)
- Grabbe, Sridhar and Cheng 2007: 192–347 kg of fuel and 4.8–9.9 min per Central East Pacific flight. — [TRID](https://trid.trb.org/view.aspx?id=840686)
- Jardin patent: 3.4–5% flight-time difference, nominal vs optimal, on 2,500–6,000 nmi flights. — [Justia](https://patents.justia.com/patent/6600991)
- NASA 2022, urban eVTOL: benefit below 2.5%. — [NTRS](https://ntrs.nasa.gov/citations/20220015149)
- Rodionova and Sridhar 2017: up to 10% fuel. — [NTRS](https://ntrs.nasa.gov/api/citations/20180002629/downloads/20180002629.pdf)
- Free-route airspace (structural, not wind-specific): 28–37 kg of fuel per flight at MUAC, and 2–3.5% of flight distance in some deployments. — [aviation24.be](https://www.aviation24.be/air-traffic-control/eurocontrol/aircraft-operators-reap-rewards-of-muac-airspace-changes-designed-to-optimise-free-route-airspace/amp/); [UPC](https://upcommons.upc.edu/entities/publication/1fe1f5b3-e1af-40ee-9fed-cdc5591f43f8/full)

### Inferences
- The "up to 10%" figures are best cases on long oceanic legs, not averages. The gain also depends on the baseline: against a great circle it is larger, and against an airline's existing flight plan (which already accounts for wind) it is smaller (Sridhar 2014).
- For drones, the main value of wind-aware planning may be feasibility and safety (reaching B with reserve, avoiding headwind legs that exceed the battery) rather than a percentage saving. This is an inference, not sourced.

### Gaps
- No measured UAV/quadcopter flight data comparing wind-optimal and direct routes was found.
- Many airline figures come from abstracts; the full papers were not read.
