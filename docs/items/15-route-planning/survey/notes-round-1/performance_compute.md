# Vehicle performance models and onboard compute for UAV route planning (2020–2026)

Scope: (a) how a route planner should model the performance of a turbofan VTOL delta wing, an electric single-rotor helicopter and a quadcopter against air density, temperature, mass and wind, and how flight data refines those models; (b) which solvers and planners run on a companion computer and on an STM32H743-class flight controller, with measured timings; (c) how work is split between flight controller, companion computer and ground.

Method note: I used about 20 search and fetch calls. Two papers (TinyMPC, Muli et al.) were read in full text. The rest come from abstracts and search snippets, and are marked where the detail is thin. Lines under "Inferences" are standard flight-mechanics reasoning, not something a source stated.

## Q1. Performance models per vehicle (turbofan VTOL delta, electric helicopter, quadcopter): what fidelity do planners use?

### Takeaway
Routing and planning work mostly uses point-mass, steady-flight energy models: power as a function of airspeed, mass and density, with wind added as a ground-speed correction. These models disagree badly with one another and with flight data. On one delivery-drone dataset their errors differed about 6x, and a fitted regression or learned model beat every physics-only one. The practical answer is a physics-shaped model (momentum theory or drag polar) whose few coefficients are fitted to each airframe's own logs. For micro turbines, published altitude data is scarce. The tools are component-map scaling, or fits of thrust and fuel flow against RPM, with standard corrected-parameter scaling for altitude.

### Cited Findings
**Multirotor energy models and their accuracy**
- Muli, Park and Liu benchmarked the "five fundamental models for drone energy consumption of steady level flight" (D'Andrea, Dorling et al., Stolaroff et al., Kirschstein, Tseng) on held-out flight 276 of the DJI Matrice 100 delivery dataset. Avg RMSE / MAE: D'Andrea 745.95 / 21.77; D'Andrea with headwind 919.20 / 23.75; Dorling 365.17 / 18.34; Stolaroff 291.66 / 16.24; Kirschstein 275.82 / 13.87; Tseng 131.38 / 9.53; their LSTM 36.28 / 4.91. — [Muli et al., arXiv 2206.01609](https://arxiv.org/pdf/2206.01609)
- The best physics-family model, Tseng's, is really a nine-term nonlinear regression fitted to empirical DJI Matrice 100 data. Its inputs are horizontal and vertical speeds and accelerations, payload, mass and wind, with payloads of 0, 0.3 and 0.6 kg. — [Muli et al.](https://arxiv.org/pdf/2206.01609)
- The D'Andrea model treats the drone through a lift-to-drag ratio, the way a fixed wing is treated. It scored worst on multirotor data, and adding headwind made it worse. — [Muli et al.](https://arxiv.org/pdf/2206.01609)
- Dorling's model covers hover only and is derived from helicopter momentum theory. It uses mass, g, air density, number of rotors and propeller area. Dorling et al. found that power is "approximately linear" in battery plus payload mass (P = α·m + β), which allowed MILP routing formulations. — [Muli et al.](https://arxiv.org/pdf/2206.01609); [Dorling et al., arXiv 1608.02305](https://arxiv.org/pdf/1608.02305.pdf)
- A later CIRRELT working paper reported that the linear approximation can produce routes that are infeasible under the exact energy constraint, with a "significant gap" between linear and exact energy. — [CIRRELT 2018-31](https://www.cirrelt.ca/DocumentsTravail/CIRRELT-2018-31.pdf)
- A survey cited by the Matrice 100 dataset paper found that, even with common parameters, the energy rate (J/m) predicted by different models varies by a factor of 3–5. — [Rodrigues et al., arXiv 2103.13313](https://arxiv.org/pdf/2103.13313)
- Zhang et al. (Transportation Research Part D, 2021) conclude that "great care must be taken" in choosing a drone energy model and that more empirical research is needed. — [Zhang et al. via AMiner](https://aminer.org/pub/600fe7edd4150a363c23361f/energy-consumption-models-for-delivery-drones-a-comparison-and-assessment)
- In the LSTM sensitivity analysis, payload had the biggest effect on power, then speed, then altitude. Speed was negatively correlated with power over the dataset's range, which matches the falling side of the power curve where induced power drops. — [Muli et al.](https://arxiv.org/pdf/2206.01609)
- Physics-based multirotor model reference: Liu, Sengupta and Kurzhanskiy, "A power consumption model for multi-rotor small unmanned aircraft systems," ICUAS 2017, pp. 310–315 (cited in) — [arXiv 2209.04128](https://arxiv.org/pdf/2209.04128)

**Power-versus-airspeed curve (rotorcraft)**
- A rotary-wing power curve has its minimum at a non-zero airspeed: induced power falls with speed while parasitic power rises, and the best-endurance and best-range speeds sit around that minimum. Best range is the tangent drawn from the origin. Wind acts as a change of coordinates that shifts the curve, and so moves the tangency point. — [arXiv 2604.00343](https://arxiv.org/pdf/2604.00343)
- A University of Manchester PhD thesis (wind-tunnel trim curves) found that quadrotors need large negative vehicle angles of attack to trim in forward flight. That causes a steep rise in power and limits forward speed. — [Manchester thesis](https://research.manchester.ac.uk/en/studentTheses/quadrotor-flight-performance/)
- A wind-tunnel test of a quadrotor in a patent measured about 160 W at about 11.3 m/s with 30° pitch. Maximum range came at 24° pitch, less than the theoretical 30°. — [US patent 9061558](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/9061558)
- Quad-rotor edgewise cruise uses about 2.5 times the energy of winged designs (quad-rotor biplane, tailsitter) for the same delivery mission. — [SAE F-0075-2019](https://saemobilus.sae.org/papers/vtol-concepts-unmanned-payload-delivery-applications-f-0075-2019-14535)

**Helicopter (single rotor)**
- Momentum theory is the simplest standard hover model. Induced power is the main share of hover power. Figure of merit = ideal induced power / (induced + profile power), and about 0.75 is "good." — [Manipal lecture notes](https://libportal.manipal.edu/RootFolder/2019/Dec%202018-Jan%202019/VII%20Sem/Aeronautical/Helicopter%20Aerodynamics%20(AAE%204102)%20RCS%20(Makeup).pdf); [Scribd momentum-theory notes](https://www.scribd.com/document/485408070/LecturaMomentumTheory)
- Flight tests show real induced power departs from ideal momentum theory. An empirical induced-power factor is applied, fixed at 1.30 for hover in one US Army program. — [DTIC ADA173707](https://apps.dtic.mil/sti/tr/pdf/ADA173707.pdf)
- Leishman's *Principles of Helicopter Aerodynamics* (ISBN 9780521858601) has sections on the effects of gross weight and density altitude. Only the table of contents was seen. — [textbookrush listing](https://www.textbookrush.com/browse/books/9780521858601)

**VTOL transition**
- In a quad-plane study, vertical-to-horizontal transition is the phase that uses the most electric energy. An optimized transition cut energy by 70% against a simple zero-pitch reference trajectory. — [ICAS 2022-0576](https://www.icas.org/ICAS_ARCHIVE/ICAS2022/data/papers/ICAS2022_0576_paper.pdf); [Emerald AEAT 97(9)](https://www.emerald.com/aeat/article/97/9/1085/1300509/VTOL-UAV-optimal-control-in-the-transition-phase)
- With an experimentally validated QuadPlane model, a 500 m traversal in transition/wing-borne flight saved 71% energy against pure vertical flight in a 4 m/s crosswind. — [arXiv 2411.08661](https://arxiv.org/abs/2411.08661v1)
- On tailsitters, PX4's standard linear transition can cause a large altitude gain, which costs extra energy and time. An optimized transition reduces both. — [Li, PolyU](https://ira.lib.polyu.edu.hk/bitstream/10397/88249/1/Li_Transition_Optimization_VTOL.pdf)

**Micro turbojet / turbofan**
- JetCat P80 test data (930 points, static): net thrust 4–78 N; TSFC 0.2095–0.9537 kg/(N·h) from maximum to minimum power. Thrust, fuel flow, airflow and EGT were related to RPM by regression. — [Firat University P80 study](https://openaccess.firat.edu.tr/items/004b1a0d-2f6d-4194-be5e-2f4c73f61b5a/full)
- A JetCat P80 was tested at 11 °C and 22 °C ambient, with and without an ejector, measuring thrust, fuel flow, airflow, pressure ratio and combustor temperature. This was the only ambient-temperature dataset found. — [Case Studies in Thermal Engineering 2025 via DOAJ](https://doaj.org/article/13c672d39a3f408dabc81be7b09c1f63)
- A JetCat P300-RX (300 N) model was validated against tests, with errors under 5% for most metrics except EGT and fuel flow. — [Applied Sciences 14(15) 6754](https://www.mdpi.com/2076-3417/14/15/6754)
- Off-design small-UAV turbojet performance over altitude and Mach is computed by scaling compressor and turbine maps. One study reports about 0.25% thrust difference against commercial software at design point, and another covers 0–5,000 m and Mach 0–0.8 with real maps. A GSP micro-turbojet model scaled maps by least squares from four test-rig operating points. A neural net fitted to ground tests predicted thrust and fuel flow with R² = 0.994. — [Emerald AEAT](https://emerald.com/insight/content/doi/10.1108/AEAT-04-2020-0064/full/html); [Performance of a microjet using component map scaling](https://www.sciencegate.app/document/10.1108/aeat-02-2021-0056); [Preprints 202112.0281](https://www.preprints.org/manuscript/202112.0281/v1/download); [Processes 13 03200](https://mdpi-res.com/d_attachment/processes/processes-13-03200/article_deploy/processes-13-03200.pdf)
- A data library exists that combines take-off data for several JetCat and AMT Netherlands engines with JetCat working-regime data. Papers note that detailed regime data for these engines is scarce. — [MDPI Applied Sciences 14(17) 7606](https://www.mdpi.com/2076-3417/14/17/7606)

### Inferences
- **Quadcopter planner model.** Use P(V_air, m, ρ) = P_induced + P_profile + P_parasite. Induced power in hover scales as (mg)^1.5 / sqrt(2ρA). Parasite power scales as ½ρV³·CdA. Fit 3–5 coefficients per airframe from logs. The 3–5x spread between untuned models means the coefficients must come from the vehicle's own flights, not from the literature.
- **Helicopter.** Use the same structure with momentum theory plus blade-element profile power, and an induced-power factor κ ≈ 1.15–1.3. Hover power at fixed weight goes as 1/sqrt(σ), where σ = ρ/ρ0. At 3,000 m density altitude (σ ≈ 0.74), hover induced power rises about 16%. Max takeoff weight at a power limit scales roughly as σ^(1/3) on induced power alone, about 0.90 at σ = 0.74. Motor and ESC thermal limits and blade stall (C_T/σ_solidity) may bind first. These are textbook momentum-theory results; check them against Leishman.
- **Delta-wing cruise.** A parabolic drag polar CD = CD0 + K·CL² is enough. Best-range true airspeed for a jet is about 1.32 times the minimum-drag speed, and it rises as 1/sqrt(σ) and as sqrt(m).
- **Turbine.** Standard practice is corrected parameters: F/δ and ṁ_f/(δ·sqrt θ) as functions of N/sqrt θ and Mach, where θ = T/288.15 and δ = p/101325. Thrust at fixed corrected speed falls roughly with δ. Hot days also cut maximum thrust, because the EGT and RPM limits are reached sooner. No manufacturer altitude tables were found for JetCat, PBS or Kingtech, so a planner should start with static datasheet points scaled by θ and δ, then fit from flight.
- **VTOL transition.** Model it as a fixed energy and time cost per transition, fitted from logs, plus vertical-phase hover power. Literature suggests that transitions and hover dominate short missions.
- **Fidelity used in practice.** Routing and VRP literature uses point-mass steady-state or linearized models. Trajectory MPC uses 6-DoF or 3-DoF models. Planners almost never use blade-element or gas-turbine cycle models online; those are run offline to produce tables.

### Gaps
- No measured altitude or temperature thrust and fuel-flow tables for JetCat, PBS or Kingtech micro turbines or small turbofans were found.
- No measured value was found for the transition energy as a share of total mission energy.
- The equations of the Liu et al. ICUAS 2017 model and the Stolaroff Nature Comms 2018 model were not retrieved, only their positions in the benchmark.
- No small electric helicopter flight data on power versus density altitude was found.

## Q2. Battery and fuel models for planning (Peukert, Thevenin, cold, sag, SoH, reserves)

### Takeaway
State of the art is a 1–2 RC Thevenin equivalent-circuit model whose parameters depend on SoC, temperature and current. Parameters are identified by HPPC tests or by recursive least squares with a forgetting factor. SoC is estimated with an EKF or UKF. Remaining flight time comes from propagating that model forward under a predicted power profile, as in NASA's Edge-540T work. In the cold, the main loss is higher internal resistance (voltage sag reaching cut-off early), not lost charge.

### Cited Findings
- The Rapier X-25 UAV pack (22.2 V, 1850 mAh) was modelled with Thevenin circuits plus hysteresis. Parameters depend on SoC, temperature, and both the size and sign of the current. — [PSE community LAPSE:2023.7692](https://psecommunity.org/LAPSE:2023.7692)
- Thompson (2018, UAF thesis) modelled LiCoO2 LiPo cells down to −20 °C. Apparent capacity loss in the cold is mainly caused by higher internal resistance. Increasing pack capacity gives a better-than-linear gain in usable energy. — [UAF ScholarWorks](https://scholarworks.alaska.edu/uaf_grad_engineering/302)
- An Energies (Dec 2022) paper identified battery parameters at several temperatures and evaluated UAV battery performance across the temperature range that comes with altitude. — [Energies via DOAJ](https://doaj.org/article/578c4786b1724e498b09894cc2b04ac3)
- UAV endurance prediction with a compound equivalent circuit, identified by HPPC, gave SoC prediction error under 2%. The reported resistance values are inconsistent in the snippet (20.68 mΩ vs 1.36 mΩ). — [RGU repository](https://rgu-repository.worktribe.com/OutputFile/1739753)
- A Cardiff paper (2025) uses HPPC with RLS (forgetting factor) to identify parameters, then an EKF for SoC on drone batteries. — [Cardiff ORCA](https://orca.cardiff.ac.uk/177831/1/1-s2.0-S2666790825000400-main.pdf)
- NASA predicts the remaining flying time of an electric UAV (Edge-540T) by propagating several estimates of battery state forward through an equivalent-circuit model fitted from two lab experiments. A related NASA paper uses a UKF for SoC. — [NTRS 20190025952](https://ntrs.nasa.gov/api/citations/20190025952/downloads/20190025952.pdf); [NTRS 20190001777](https://ntrs.nasa.gov/api/citations/20190001777/downloads/20190001777.pdf)
- EKF-based SoC and state-of-power estimation for UAV LiPo was compared with coulomb counting (Energies 2017). Flight time was estimated from the slope of EKF+CF SoC (Energies 2019). — [MDPI Energies 10(8) 1237](https://mdpi.com/1996-1073/10/8/1237/html); [IDEAS Energies 12(5) 867](https://ideas.repec.org/a/gam/jeners/v12y2019i5p867-d211203.html)
- Vendor claims of 30–50% cold capacity loss (HobbyKing) are unsupported by test data. — [HobbyKing blog](https://hobbyking.com/blog/LiPoBatteryLowTemperaturePerformanceAnalysis)

### Inferences
- **For planning.** Run energy accounting in Wh against a power profile from Q1. Use the Thevenin model only to predict terminal voltage against the cut-off: the usable energy is whatever is drawn before V_term = V_cutoff at peak power, such as a climb, transition or headwind leg. That limit tightens in the cold and at low SoC. Peukert is an older empirical form that a Thevenin model with temperature-dependent R0 supersedes.
- **State of health.** Track SoH as two online numbers, capacity fade and an R0 multiplier, estimated by RLS from logs of every flight. Feed both to the planner.
- **Reserves.** Express reserves as energy for a worst-case divert or return-to-home against the forecast wind, plus a fixed hover or landing time, checked at the end-of-route SoC and temperature. Airline practice (final reserve plus contingency percentage) maps directly onto this.
- **Turbine fuel.** Fuel is a mass integral of ṁ_f; mass falls along the route, which in turn lowers drag-due-to-lift. The planner must integrate mass rather than treat it as constant.

### Gaps
- No airworthiness-authority or industry reserve policy for small UAVs was retrieved.
- No quantitative cold-soak capacity versus temperature table for UAV LiPo or Li-ion cells was retrieved.

## Q3. Best-range and best-endurance speed in wind: how much does it matter?

### Takeaway
The best-range airspeed is the tangent from the origin of the ground-speed axis to the power curve. A headwind moves the origin and raises the optimum airspeed; a tailwind lowers it. This is the "speed-to-fly" or MacCready analogue. Sources state the geometry but give no measured quantitative benefit.

### Cited Findings
- Wind is a change of coordinates that shifts the power curve and moves the tangency point that sets the max-range speed. — [arXiv 2604.00343](https://arxiv.org/pdf/2604.00343)
- In a quadrotor wind-tunnel test, maximum range came at 24° pitch, not the theoretical 30° optimum. Real curves differ from theory. — [US patent 9061558](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/9061558)
- A 2026 preprint on optimal cruise speeds for last-mile multirotor delivery notes that Liu et al. and Stolaroff et al. used simplified analytical methods. Its full results were not retrieved. — [Preprints 202604.0751](https://www.preprints.org/manuscript/202604.0751)

### Inferences
- The optimal airspeed V* solves dP/dV = P / (V − V_w), where V_w is the signed tailwind component.
- **Rotorcraft.** The power curve is flat near its minimum but steep above it. In a headwind around half of V_br, flying at the still-air V_br instead of the wind-adjusted speed typically costs about 5–15% of range. Holding a fixed slow speed into a headwind close to V_br can cost far more, and the vehicle may fail to reach its goal at all. These figures are illustrative, from the standard curve shape, not measured.
- **The planner should** pick airspeed per leg from the fitted curve and the forecast wind component, and never use a fixed cruise speed.

### Gaps
- No published measured comparison was found of fixed-speed versus wind-optimized-speed range for multirotors, helicopters or jets.

## Q4. System identification and online refinement from telemetry

### Takeaway
Use physics-structured models with few parameters, refitted from every flight by least squares (RLS online, batch fits after landing), with Kalman filters for battery states. Pure learned models (LSTM) are about 3.6x more accurate on one dataset but have not been validated across datasets. PX4 already ships an offline log script that tunes multirotor drag coefficients. One open dataset is suitable for testing energy models: the CMU DJI Matrice 100 dataset (195 flights, 28 features).

### Cited Findings
- **Open dataset.** Rodrigues et al. (Scientific Data 2021): DJI Matrice 100, 195 test flights varying payload, speed and altitude, 28 recorded features (battery, GPS, IMU, wind sensor). — [Muli et al.](https://arxiv.org/pdf/2206.01609); [arXiv 2103.13313](https://arxiv.org/pdf/2103.13313)
- **Learned vs physics.** An LSTM using 21 features reached RMSE 36.3 against 131.4 for the best physics or regression model. The authors note it is not validated across other datasets. — [Muli et al.](https://arxiv.org/pdf/2206.01609)
- **Battery identification.** RLS with a forgetting factor plus EKF (Cardiff 2025); HPPC-identified ECM with SoC error under 2%. — [Cardiff ORCA](https://orca.cardiff.ac.uk/177831/1/1-s2.0-S2666790825000400-main.pdf); [RGU](https://rgu-repository.worktribe.com/OutputFile/1739753)
- **PX4 drag identification.** The PX4 multirotor drag model has EKF2_BCOEF_X and EKF2_BCOEF_Y (ballistic coefficients) and EKF2_MCOEF (propeller momentum drag). They are tuned by flying Position-mode legs from rest to maximum speed in every direction, ideally in still air, then running `mc_wind_estimator_tuning.py` on the .ulg log. — [PX4 EKF tuning guide](https://docs.px4.io/main/en/advanced_config/tuning_the_ecl_ekf)
- **Turbine maps.** Micro-turbojet maps can be fitted by least squares from four test-rig operating points. — [Preprints 202112.0281](https://www.preprints.org/manuscript/202112.0281/v1/download)

### Inferences
- **Recommended form.** Keep a per-vehicle performance factor, like the airline practice of tracking a fuel-burn bias against the manufacturer's model: one multiplicative bias on predicted power, updated after each flight by an exponentially weighted fit of predicted versus measured Wh per segment. Add slower refits of the 3–5 curve coefficients.
- **Gaussian processes** on the residual are a natural next step for uncertainty bounds; I found no flight-validated UAV example in this search.

### Gaps
- No airline performance-factor documentation was retrieved.
- No GP-based UAV power-model paper with flight validation was retrieved.

## Q5. Wind estimation onboard, and fusion with forecasts

### Takeaway
PX4 EKF2 carries north and east wind states. Fixed wings observe them through airspeed fusion and synthetic sideslip; synthetic sideslip alone allows airspeed-sensorless wind estimation. Multirotors use drag specific-force fusion, with a ballistic coefficient and a propeller momentum-drag coefficient. Planning should treat the onboard estimate as the local truth and the forecast grid as the prior along the route.

### Cited Findings
- The EKF state vector includes wind velocity north and east (m/s). The docs call it a "24-state EKF." — [PX4 EKF tuning guide](https://docs.px4.io/main/en/advanced_config/tuning_the_ecl_ekf)
- **Airspeed fusion.** Enabled by EKF2_ARSP_THR > 0. Airspeed is used only above that threshold and only when the vehicle is not rotary wing. — [PX4 EKF tuning guide](https://docs.px4.io/main/en/advanced_config/tuning_the_ecl_ekf)
- **Synthetic sideslip.** EKF2_FUSE_BETA = 1 assumes zero sideslip on fixed wings. This improves the wind estimate and allows wind estimation without an airspeed sensor. — [PX4 EKF tuning guide](https://docs.px4.io/main/en/advanced_config/tuning_the_ecl_ekf)
- **Multirotor drag fusion.** EKF2_DRAG_CTRL enables it; EKF2_DRAG_NOISE sets the observation noise; a `drag` innovation in (m/s)² is published for monitoring. — [PX4 EKF tuning guide](https://docs.px4.io/main/en/advanced_config/tuning_the_ecl_ekf)
- PX4's airspeed selector runs a separate wind estimator (`airspeed_wind` topic), using sideslip only or sideslip plus measured airspeed. — [PX4 AirspeedWind msg](https://docs.px4.io/main/en/msg_docs/AirspeedWind.html); [PX4 forum](https://discuss.px4.io/t/heading-source-airspeed-sensor-less-navigation-of-fixed-wing-yaw-estimator-ekf-gsf-and-wind-estimator/34023)
- **Known VTOL issue.** During VTOL transition, sideslip fusion started before airspeed fusion, so the wind states initialised to zero and distorted the airspeed innovation. The fix status is unknown. — [PX4-ECL issue 399](https://github.com/PX4/PX4-ECL/issues/399)

### Inferences
- **Fusion.** Fusion with the forecast is a bias correction: the planner takes the forecast wind field along the route and corrects it near the vehicle with the EKF wind innovation, decaying the correction with distance and time. The corrected wind is then used in the Q3 speed choice and in energy feasibility. Rotorcraft drag-based wind estimates are only as good as the still-air BCOEF tuning.

### Gaps
- No published accuracy figures (m/s error) for PX4 drag-based or sideslip wind estimates were found.
- No ArduPilot wind EKF documentation was retrieved in this pass.

## Q6. Onboard compute: solvers and planners, measured timings, what fits on an STM32H743

### Takeaway
On Cortex-M7-class MCUs, the measured state of the art is TinyMPC, an ADMM solver with cached infinite-horizon LQR. It is up to 8.85x faster than code-generated OSQP on a Teensy 4.1 (600 MHz Cortex-M7, 512 kB TCM RAM), and fits problems that OSQP cannot. On an STM32F405 it runs 500 Hz MPC with N = 15. acados/HPIPM NMPC averages 7.4 ms per solve with N = 50 on a laptop-class i5, so global and route planning belongs on the companion computer or the ground. The STM32H743 (480 MHz, 1 MB RAM, 2 MB flash) is in the same class as the Teensy 4.1, but ArduPilot already fills about 1 MB of flash, so there is little room for planners there.

### Cited Findings
- **TinyMPC benchmark setup.** Teensy 4.1: ARM Cortex-M7 at 600 MHz with single-precision FPU, 7.75 MB flash, 512 kB tightly coupled RAM. TinyMPC is C++/Eigen. OSQP was code-generated, with tolerances 1e-3 (objective) and 1e-4 (constraints), at most 4000 iterations, warm-started and with polishing off. The largest problem had 696 decision variables, 490 equality and 392 inequality constraints. — [TinyMPC, arXiv 2310.16985](https://arxiv.org/pdf/2310.16985)
- **TinyMPC results.** Maximum speed-up 8.85x over OSQP. With m = 4 and N = 10, OSQP exceeded the 512 kB limit at state dimension n = 16, while TinyMPC used about 400 kB at n = 32. — [TinyMPC](https://arxiv.org/pdf/2310.16985)
- **TinyMPC on hardware.** Crazyflie 2.1 (27 g), STM32F405 Cortex-M4 at 168 MHz, 192 kB SRAM, 1 MB flash. OSQP could not fit. TinyMPC ran at 500 Hz with N = 15 for figure-eight tracking and attitude recovery, and at 100 Hz with N = 20 for dynamic obstacle avoidance. — [TinyMPC](https://arxiv.org/pdf/2310.16985)
- **Conic-TinyMPC (2024)** adds second-order-cone constraints and code generation. On an STM32F405 Feather (128 kB), OSQP ran out of memory at N = 32 while Conic-TinyMPC handled up to 100 knot points. It reports about two orders of magnitude speed-up over ECOS (also SCS was benchmarked) on a Teensy 4.1. The speed-up figure comes from a summary, not full text. — [arXiv 2403.18149](https://arxiv.org/pdf/2403.18149)
- **NMPCM (2025)** generates and deploys nonlinear MPC on microcontrollers (Teensy 4.1 benchmark) for quadrotors, validated in Gazebo and real flights; code is at aralab-unr/NMPCM. Absolute timings were not retrieved. — [arXiv 2507.21259](https://arxiv.org/pdf/2507.21259)
- **acados + HPIPM NMPC for Crazyflie (offboard).** Average solve 7.4 ms, maximum 22.1 ms (at take-off), on an Intel i5-8250U; sampling time 15 ms (66.67 Hz); simulation horizon N = 50. qpOASES (condensing, active set) was competitive with HPIPM up to about N = 30; HPIPM with partial condensing scales better. The controller ran offboard because onboard compute was limited. — [Carlos et al., arXiv 2010.11264](https://ar5iv.arxiv.org/html/2010.11264)
- **ArduPilot firmware size.** Full firmware exceeds 1 MB in some configurations, so boards get reduced builds or custom builds without some features. RAM can also run out. The docs suggest disabling terrain (TERRAIN_ENABLE = 0) or SmartRTL (SRTL_POINTS = 0) and shrinking the DroneCAN pool. Free RAM may be fragmented, and allocations need contiguous blocks. — [ArduPilot firmware limitations](https://ardupilot.org/copter/docs/common-limited-firmware.html)
- STM32H743 boards are specified with 2 MB flash and 1 MB RAM. — [AeroCogito H7 specs](https://aerocogito.github.io/h7-digital-docs/docs/hardware/specifications)
- **Companion computers.** Raspberry Pi 5 has quad Cortex-A76 and draws about 5–10 W at typical ROS loads. Jetson Orin Nano Super draws 15 W by default and up to 25 W under AI load, with GPU and Isaac ROS acceleration. LLM throughput was about 21.75 tok/s for the Orin Nano Super on Qwen2.5-7B INT4, against 5.80 tok/s for a Pi 5 8 GB on Llama 3.2 3B Q4_K_M. These are different models and vendor or retailer blogs, so the figures are indicative only. — [Yahboom](https://category.yahboom.net/blogs/news/raspberry-pi-5-vs-jetson-orin-nano-super-which-one-should-makers-choose-for-ros-robots); [SpecPicks](https://specpicks.com/reviews/jetson-orin-nano-super-vs-raspberry-pi-5-edge-ai-benchmarks-2026)

### Inferences
- **STM32H743 (480 MHz M7) against Teensy 4.1 (600 MHz M7).** Expect roughly 1.25x slower per iteration at equal memory placement, with more RAM (1 MB, though only parts of it are tightly coupled). A small linear MPC (n about 12, N about 15–20) via TinyMPC fits comfortably. A global 4D route search does not.
- **4D grid A\* memory.** Even a modest grid of 200×200 cells × 20 altitudes × 50 time slices is 4×10⁷ nodes; at around 16 bytes per node that is about 640 MB. That belongs on a companion computer with GBs of RAM, or should be replaced by a sparse lattice or graph (airways or waypoint graph, about 10⁴ nodes), which can fit in MCU RAM.
- **On the MCU.** Run feasibility checks against a precomputed table: energy to the home or divert point given wind and the power curve. This is a few hundred floats and can run every second.
- **acados NMPC** at 7.4 ms on a laptop i5 is likely roughly 2–4x slower on a Cortex-A76 (Pi 5 or RK3588). That is fine for 10–20 Hz local replanning on a companion computer. This is an estimate; no ARM measurement was found.
- **FORCESPRO** is commercial and ARM-capable; no measured timings were retrieved.

### Gaps
- No measured timings were found for acados, HPIPM, OSQP or qpOASES on a Raspberry Pi 5, RK3588, Jetson Orin CPU or ModalAI VOXL 2 (QRB5165).
- No measured planner timings (A\*, RRT\*, lattice) on these boards were found.
- No STM32H7-specific TinyMPC or OSQP timing table was found; the Teensy 4.1 is the nearest proxy.
- No ModalAI VOXL 2 benchmarks were retrieved.

## Q7. Partitioning: flight controller vs companion vs ground

### Takeaway
Published systems keep estimation, control, tracking and rule-based failsafes on the flight controller. Optimisation-heavy MPC and NMPC run on a companion computer or offboard (the acados Crazyflie work). Route-level search over large 4D grids or graphs runs on the companion or the ground. MCU-class MPC (TinyMPC) now makes constrained tracking and contingency manoeuvres possible on the flight controller itself.

### Cited Findings
- The acados/HPIPM NMPC was placed offboard "to deal with the limited computational resources onboard." — [Carlos et al.](https://ar5iv.arxiv.org/html/2010.11264)
- TinyMPC targets 32-bit MCU platforms explicitly including the PIXHAWK PX4 class, and ran constrained MPC directly on the flight MCU at 100–500 Hz, including online-updated obstacle constraints. — [TinyMPC](https://arxiv.org/pdf/2310.16985)
- ArduPilot on 1 MB-flash boards already has to drop features, and terrain and SmartRTL compete for RAM. This argues for keeping big planning data off the flight controller. — [ArduPilot firmware limitations](https://ardupilot.org/copter/docs/common-limited-firmware.html)

### Inferences
- **Recommended split for these vehicles:**
  - **Flight controller (STM32H743):** EKF2 with wind states; attitude and position control; path following; geofence; battery and fuel failsafe; a compact energy-to-home check using the fitted power curve and the current wind. Optionally, TinyMPC-class constrained tracking or contingency (for example a landing or divert manoeuvre).
  - **Companion computer:** the route planner over a sparse 4D graph, using the weather forecast grid plus the onboard wind correction; per-leg airspeed selection; online refits of the performance model (RLS) and battery (EKF/RLS); the agent.
  - **Ground:** fleet-level allocation and VRP, model refits across vehicles, and storage of logs and models.

### Gaps
- No published reference architecture for the split was found specific to a turbofan VTOL or a single-rotor electric helicopter.
