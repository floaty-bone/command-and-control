# Jet performance and route/profile optimisation for a small turbojet VTOL delta-wing UAV

Scope: how turbojet performance shapes the best route and vertical profile, and the recognised methods for exploiting it. It builds on, and does not repeat, `research_notes/Drone route planning state of the art/performance_compute.md`. That file already covers the parabolic polar, best-range speed being about 1.32 times V_md, corrected-parameter engine scaling, JetCat P80 static TSFC, map-scaling papers, transition-cost literature and a performance-factor idea.

Method note: I made about 20 search and fetch calls. Almost every academic source was seen only as an abstract, a bibliographic record or a search snippet, not in full text. Citation counts were not available from any tool I had, so none are reported (see Gaps). Results marked **[classical]** are textbook or pre-1990 results. Lines under "Inferences" are my own flight-mechanics derivations, with worked numbers. They are not claims made by the sources, and they should be checked against Anderson, Vinh or Torenbeek before anyone relies on them.

## Q1. Classical optimal-trajectory results (Rutowski, Bryson, Erzberger, Speyer, Breguet, Pargett and Ardema): what they say, and whether they still underpin FMS and flight planning

### Takeaway
The whole line of work rests on Rutowski's 1954 energy-state idea **[classical]**: use energy height h_e = h + V²/2g as the independent variable instead of altitude. Bryson, Desai and Hoffman (1969) turned it into a formal reduced-order optimal-control method. In the 1970s–80s Erzberger and co-workers at NASA Ames applied it to fixed-range, fuel-plus-time (direct operating cost) trajectories. Those trajectories have at most three segments (climb, cruise at an optimum cruise energy, descent), and that structure is the conceptual basis of the FMS cost-index and ECON speed logic. Periodic ("chattering") cruise beats steady cruise by about 1–4% in theory (Speyer, Gilbert and Parsons), but nobody flies it.

### Cited Findings
- Rutowski, "Energy Approach to General Aircraft Performance Problems," *J. Aeronautical Sciences* 21(3):187–195, March 1954. He defined total energy per unit weight (energy height = h + V²/2g) and argued it, not altitude, is "the significant independent variable" for the climb performance of high-speed aircraft. He also outlined a method for the minimum-time or minimum-fuel path between two speed–altitude states. — [ASU AIAA-2015-2701 (describing Rutowski)](https://labs.engineering.asu.edu/aircraft-design/wp-content/uploads/sites/115/2023/03/AIAA-2015-2701-OptimalTrajectoryExplicitSimulation.pdf); [Cambridge Aeronautical Quarterly, energy approach to turbojet transport climb](https://cambridge.org/core/journals/aeronautical-quarterly/article/an-energy-approach-to-climb-performance-estimation-of-a-turbojet-transport-aircraft/93CF45DD1A0CBB5998182ABCE2136D51)
- Rutowski's "sky maps" give minimum-time-to-climb schedules (maximise specific excess power P_s along h_e) and minimum-fuel-to-climb schedules (maximise fuel-specific energy F_s = P_s / ṁ_f). A 2015 AIAA study found the method "a good starting point for moderately powered aircraft" but poor for rocket planes with high thrust-to-weight. — [ASU AIAA-2015-2701](https://labs.engineering.asu.edu/aircraft-design/wp-content/uploads/sites/115/2023/03/AIAA-2015-2701-OptimalTrajectoryExplicitSimulation.pdf)
- Bryson, Desai and Hoffman, "Energy-State Approximation in Performance Optimization of Supersonic Aircraft," *J. Aircraft* 6:481–488, 1969. An AIAA conference version is dated 12 Aug 1968. Desai's 1970 Harvard PhD under Bryson had the same subject. A later thesis says the model "has been a popular model to examine aircraft performance because of its simplicity." I did not see the paper's content. — [Scilit record](https://scilit.com/publications/af5635998ef3d9fd0df21a77b3e66ea1); [Math Genealogy](https://www.mathgenealogy.org/id.php?id=141072); [VT thesis](https://vtechworks.lib.vt.edu/server/api/core/bitstreams/1dfe6e14-df88-42e2-9854-5cbb56101265/content)
- Erzberger, Barman and McLean, NASA TN D-8115 (1975–76). It is an energy-state algorithm for range-constrained optimum trajectories with at most three segments (climb, cruise, descent). It computes minimum-fuel, minimum-time and minimum-DOC trajectories as functions of range, for a CTOL and a STOL aircraft, "under conditions of wind velocities and shears of the type encountered in jet streams." — [NTRS 19760005964](https://ntrs.nasa.gov/citations/19760005964); [TRID 74577](https://trid.trb.org/View/74577)
- Erzberger and Lee, "Characteristics of Constrained Optimum Trajectories with Specified Range" (NASA 1978; journal version about 1980). The cost is fuel plus time. "For sufficiently large range" a cruise segment always occurs at the optimum cruise energy. At short ranges cruise may sit below the optimum cruise energy. Constraining thrust cost about 1% on typical short-range trajectories. — [TRID 77970](https://trid.trb.org/View/77970); [Bohrium](https://www.bohrium.com/paper-details/constrained-optimum-trajectories-with-specified-range/811916051196411906-66360)
- Lee and Erzberger, NASA TP-1565 (1980), "Algorithm for Fixed-Range Optimal Trajectories": it minimises a weighted sum of fuel cost and time cost, again with at most three segments. — [Academia.edu copy](https://www.academia.edu/66824341/Algorithm_for_fixed_range_optimal_trajectories)
- Erzberger's AGARD paper (about 1981) on airline trajectories uses energy as the independent variable with a fuel-plus-time cost. Erzberger, NASA TM-84212, "Automation of On-Board Flightpath Management" (Dec 1981), reviews on-board algorithms for fuel- and cost-efficient trajectories, with simulation and flight-test results. — [NTRS 19820003209](https://ntrs.nasa.gov/citations/19820003209); [NTRS TM-84212 PDF](https://ntrs.nasa.gov/api/citations/19820008215/downloads/19820008215.pdf)
- Slater and Erzberger (NASA TM-84303, 1982–83) applied a similar reduced-state model to helicopters. They state that online optimisation is "feasible on a relatively small computer." — [NTRS 19830009180](https://ntrs.nasa.gov/citations/19830009180)
- A 2010 ICAS paper treats constant-altitude cruise as a singular optimal-control problem, including minimum fuel with a fixed arrival time. It notes that Barman and Erzberger, Erzberger and Lee, and Burrows analysed the minimum-DOC global (climb–cruise–descent) problem. — [ICAS 2010 paper 103](https://icas.org/ICAS_ARCHIVE/ICAS2010/PAPERS/103.PDF)
- Cost index in today's FMS: CI = time-related cost / fuel cost, and the FMS computes ECON speed from it. CI = 0 gives maximum range and minimum fuel; CI = 999 gives maximum flight-envelope speeds. — [Honeywell NGFMS cost index](https://www.honeywellaerospace.com/us/en/insights/articles/benefits-of-ngmfs-gold-package-cost-index-econ-speeds); [arXiv 2410.01045, unified cost-index cruise speed](https://arxiv.org/html/2410.01045v1)
- Periodic cruise. Speyer showed that steady-state cruise fails a frequency-domain Jacobi-type test, so periodic cruise can use less fuel. Gilbert and Parsons (1976) found about 1.1% saving in one example. A Japanese study reports 3–4%. A hypersonic-cruiser thesis found up to about 3%. Ueno (1992) concluded that steady cruise is "non-convex" and that the optimum is a repeating unsteady cycle. — [DTIC ADA207855 (Shankar, Kelley, Cliff 1989)](https://apps.dtic.mil/sti/pdfs/ADA207855.pdf); [Gilbert and Parsons via typeset](https://typeset.io/pdf/periodic-control-and-the-optimality-of-aircraft-cruise-1lbw1sgso3.pdf); [J-STAGE SICE 28(5)](https://www.jstage.jst.go.jp/article/sicetr1965/28/5/28_5_604/_article/-char/en)
- Pargett and Ardema, "Flight path optimization at constant altitude," *JGCD* 30(4):1197–1201, 2007. Ardema and Asuncion's 2009 Springer chapter of the same title covers constant-altitude optimisation for several missions and propulsion types, focusing on turbofan range. It is still cited in 2023 time-fuel-optimal cruise work using Pontryagin's principle. — [arXiv 2305.13577 (citing it)](https://arxiv.org/pdf/2305.13577); [IDEAS chapter abstract](https://ideas.repec.org/h/spr/spochp/978-0-387-95857-6_2.html)
- Recent patents show energy-state approximation still being productised for guidance, for example "Methods and systems for optimal guidance based on energy state approximation" (US 10794705 / 10260883) and "Vertical flightpath optimization" (US 11094206). — [USPTO 10794705](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/10794705); [USPTO 11094206](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/11094206)
- Breguet for jets **[classical]**: course notes give the jet best-range condition as maximum √CL/CD. One other set of notes gives a different form, so there is a conflict between course notes. — [aerostudents performance notes](https://www.aerostudents.com/courses/intro-to-aerospace-1/aircraftPerformance2FullVersion.pdf); [Clarkson AE429-11](https://lin-web.clarkson.edu/~pmarzocc/AE429/AE-429-11.pdf)

### Inferences
- **Jet Breguet with constant TSFC c [classical derivation].** R = (V/(c·g))·(L/D)·ln(W0/W1). With CD = CD0 + K·CL², maximising V·L/D at fixed altitude means maximising √CL/CD. That gives CL* = √(CD0/(3K)) and CD* = (4/3)·CD0, so V* = 3^¼·V_md ≈ 1.316·V_md and L/D* = 0.866·(L/D)max.
  - The distinctively jet result: at fixed CL, V ∝ 1/√σ, so range at fixed c grows with altitude as 1/√σ. This continues until the thrust needed at CL* (W/(L/D*), roughly constant with altitude) meets the thrust available, which falls roughly as σ·f(Mach).
  - The optimum altitude is therefore where the engine runs near its maximum continuous corrected speed. For airliners this lies near or above the tropopause. That is why jets fly high, and why Erzberger's "optimum cruise energy" exists.
  - Turboprops and pistons (constant power-specific consumption) lack the 1/√σ gain.
- **Cruise-climb at constant CL and constant corrected thrust (Breguet's ideal) [classical].** Altitude rises as fuel burns, keeping W/σ constant. Constant-altitude flight at fixed CL instead loses speed. Q2 quantifies the difference.
- **Status in practice.** The cost-index and ECON speed concept used by Honeywell, Thales and GE FMSs is exactly the fuel-plus-time cost of Erzberger and Lee and Barman and Erzberger, and the climb–cruise–descent structure is theirs. Modern FMSs pre-tabulate ECON speeds and optimum altitudes rather than solving the optimal-control problem online. That attribution is inference: no FMS vendor document crediting Erzberger was retrieved.
- **Burrows, Sorensen and Waters, Schultz and Zagalsky (1972), Menon (1989).** No retrievable record was found for these in this pass (see Gaps). Their usual place in the literature (Sorensen and Waters on airborne energy-state optimisation; Menon on the singular cruise arc and cruise-dash) is not verified here.

### Gaps
- Citation counts: no Google Scholar or Scopus access, so none are reported.
- Menon, "Study of aircraft cruise," JGCD 1989: not found. Burrows (JGCD 1983, "Fuel-optimal aircraft trajectories with fixed arrival times") and Sorensen and Waters ("Airborne method to minimize fuel with fixed time-of-arrival constraints," JGCD 1981) were not retrieved. Schultz and Zagalsky's 1972 textbook was not retrieved. These titles are from memory and are not verified.
- The full texts of Bryson et al. 1969 and Pargett and Ardema 2007 were not read.

## Q2. Turbojet characteristics, micro turbine data, why jets fly high, and how much altitude choice changes range

### Takeaway
Published micro turbine data is static and sea-level only. JetCat gives about 0.157 kg/(N·h) at full power for the P300-PRO. PBS gives about 1.1–1.2 kg/(daN·h) for the TJ100 and a 6,000–10,000 m running ceiling, with sources disagreeing. The key fact for this airframe is that micro-turbojet TSFC gets much worse at part throttle: a P80 goes from 0.21 to 0.95 kg/(N·h) between maximum and minimum power. A VTOL aircraft with T/W > 1 cruises at a small fraction of maximum thrust. Flying high is the main way to push the engine back up to an efficient throttle setting while also gaining the 1/√σ speed benefit.

### Cited Findings
- **JetCat P300-PRO.** 300 N at maximum RPM, 14 N at idle. Fuel 784 g/min (980 ml/min) at maximum, 143 g/min at idle. SFC 0.157 kg/(N·h) at maximum RPM. Mass flow 0.5 kg/s, mass 2,730 g, exhaust velocity 2,160 km/h. Maximum RPM is 105,000 (JetCat page) or 106,000 (spec sheet), a source conflict. — [JetCat P300 PRO page](https://www.jetcat.de/en/productdetails/produkte/jetcat/produkte/Professionell/p300%20pro); [Chief Aircraft listing](https://chiefaircraft.com/jc-p300-pro.html); [JetCat data sheet (Chief)](https://chiefaircraft.com/pub/media/descriptions/pdf/jetcat-data.pdf)
- **Idle TSFC from the same P300 data.** 143 g/min at 14 N is about 0.61 kg/(N·h), roughly 3.9 times the full-power value. This is computed from the cited figures. — [JetCat P300 PRO](https://www.jetcat.de/en/productdetails/produkte/jetcat/produkte/Professionell/p300%20pro)
- **JetCat P80 static test** (from the earlier notes, restated because it is central here): TSFC 0.2095 to 0.9537 kg/(N·h) from maximum to minimum power, over 4–78 N. — [Firat University P80 study](https://openaccess.firat.edu.tr/items/004b1a0d-2f6d-4194-be5e-2f4c73f61b5a/full)
- **PBS TJ100 (PBS product page).** Thrust 1,100–1,250 N, mass 17.6 kg, Ø272 × 636 mm, "operating altitude" 10,000 m, TBO up to 300 h. No SFC on the page. — [PBS TJ100 page](https://www.pbs.cz/en/aerospace/aircraft-engines/pbs-tj100)
- **PBS TJ100, other figures.** The 2022 PBS brochure gives 1,250 N, a 6,000 m altitude, −35/+45 °C ambient and 750 W electrical output. All-Aero gives SFC 1.2 kg/(daN·h), fuel flow < 128 kg/h and a maximum running altitude of 8,000 m. A Wikipedia mirror cites 1.09 lb/(lbf·h). The ceiling figures conflict: **6,000 m vs 8,000 m vs 10,000 m**, probably because variants and editions differ. The EASA type certificate data sheet (E.098) would be the authority but was not retrieved. — [All-Aero TJ100](https://all-aero.com/2025/03/06/pbs-tj-100); [PBSI 2022 brochure](https://www.pbsindia.com/getmedia/f4f580c5-99f6-42b1-94e9-828ee046f722/PBSI_TURBOJET-ENGINES_2022.pdf.aspx); [PBS TJ-100 mirror](https://ipfs.aleph.im/ipfs/QmXoypizjW3WknFiJnKLwHCnL72vedxjQkDDP1mXWo6uco/wiki/PBS_TJ-100.html)
- **Altitude and Mach studies of micro turbojets.** A small-UAV turbojet off-design code covers 0–5,000 m and Mach 0–0.8 with real maps. A 2026 stage-by-stage micro-turbojet model found altitude has "a moderate influence on thermal and propulsive efficiencies but only a minimal effect on overall efficiency." A 1999 NPS thesis predicted Sophia J450 off-design performance with GASTURB and a measured compressor map, and it compared well with tests. — [Performance of a microjet using component map scaling](https://www.sciencegate.app/document/10.1108/aeat-02-2021-0056); [synapsesocial 2026 paper](https://synapsesocial.com/papers/69ada8dfbc08abd80d5bc3e0); [DTIC ADA370851](https://apps.dtic.mil/sti/pdfs/ADA370851.pdf)
- **Cruise-climb and step-climb benefits (airliners).** Lovegren and Hansman (MIT 2011, 257 flights) found up to 3.5% cruise fuel available from full altitude-plus-speed optimisation, about 1.5% of it from altitude alone. MIT ICAT 2014 (217,000 US flights) found 3.71% from simultaneous optimisation; most of the altitude benefit comes from step-climb optimisation, with only marginal extra gain from cruise-climb. Dalmau and Prats (ICRAT 2014, A320) estimated continuous cruise-climb at about 1–2% of trip fuel. A patent quotes 4.3% and 13.1%, which are internally inconsistent; treat them with caution. — [MIT DSpace 1721.1/62196](https://dspace.mit.edu/handle/1721.1/62196); [MIT DSpace 1721.1/97360](https://dspace.mit.edu/handle/1721.1/97360); [UPC Dalmau and Prats](https://upcommons.upc.edu/entities/publication/cf4d21da-15f5-4543-9cca-03290a7f3323/full); [USPTO 12725528](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/12725528)

### Inferences
- **Turbojet vs turbofan.** A turbojet's TSFC rises with flight Mach more steeply than a turbofan's, and its thrust lapses with altitude roughly as δ times a ram term. Micro turbojets (pressure ratio about 3–4, single radial stage) have high TSFC, and that TSFC is very sensitive to throttle. The P80 shows a 4.5x spread across the throttle range and the P300 about 3.9x from idle to full power. Turbofans are flatter. So **the throttle setting at cruise matters more than altitude-induced cycle changes**, which is consistent with the 2026 finding that altitude barely changes overall efficiency at a given operating point.
- **The VTOL penalty.** A jet VTOL needs T_max ≥ about 1.1–1.3 W to hover. In cruise at L/D ≈ 7, required thrust ≈ 0.14 W, about 11–13% of maximum thrust at sea level, which is near idle, where TSFC may be 2.5–4 times the best value (from the P80 and P300 spreads). Climbing raises the throttle setting for the same thrust, because thrust available falls with δ.
- **Worked example: sea level vs 6,000 m vs 10,000 m.** Assume a fixed best-range CL and that the engine can deliver the thrust. ISA values: σ = 1 / 0.538 / 0.337 and θ = 1 / 0.865 / 0.775.
  - **Speed alone.** V and range at fixed TSFC scale by 1 / 1.36 / 1.72.
  - **Cold air.** The colder air gives roughly a further √θ improvement in TSFC at fixed corrected conditions (0.93 / 0.88), giving about 1.46x and 1.95x.
  - **Throttle.** On top of that, the engine moves from about 12% to about 25–35% of its sea-level maximum corrected thrust. That plausibly cuts TSFC by a further 1.5–2x on P80-like curves.
  - **Result.** Specific range at 6–10 km could be **roughly 2–3.5 times sea level**. This is far more than the 1–3.5% step-climb gains seen on airliners, which already cruise near their optimum. These numbers are illustrative, not measured; they must be fitted from engine data.
- **Rule for the planner.** Whenever leg length allows, climb to the highest altitude where (a) the engine can still hold best-range CL plus margin, (b) the engine ceiling (6–10 km for the TJ100 class; unknown for JetCat) and relight envelope hold, and (c) airspace and mission allow. For short legs, the climb and descent cost decides; see Q3.

### Gaps
- No manufacturer altitude or temperature tables were found for JetCat, Kingtech, Hawk or AMT. JetCat publishes no ceiling. The PBS ceiling conflicts between 6, 8 and 10 km.
- No measured part-throttle TSFC curve at altitude was found for any micro turbine.

## Q3. Climb and descent energy methods, cruise-climb vs step climb, and the wind–altitude trade

### Takeaway
For climb and descent, the recognised method is energy-state (Rutowski and Bryson): climb along the path that maximises fuel-specific energy, descend idle at the speed that maximises range per unit energy, and place top of descent so the aircraft arrives without a level-off. For wind, flight planners optimise the vertical profile against forecast winds. Airliner studies report 1–3% fuel saved on international routes and up to about 10% on trans-oceanic routes from wind-optimal 3D trajectories. Wind is proportionally far more important for a slow (about 100 m/s) UAV than for an airliner.

### Cited Findings
- Rutowski's sky maps give minimum-fuel climb schedules by maximising F_s = P_s/ṁ_f as h_e increases. — [ASU AIAA-2015-2701](https://labs.engineering.asu.edu/aircraft-design/wp-content/uploads/sites/115/2023/03/AIAA-2015-2701-OptimalTrajectoryExplicitSimulation.pdf)
- Barman and Erzberger computed minimum-fuel trajectories "under conditions of wind velocities and shears of the type encountered in jet streams." — [NTRS 19760005964](https://ntrs.nasa.gov/citations/19760005964)
- **Wind-optimal vertical profiles.** For cargo flights out of Anchorage, wind-optimal trajectories with a fuel-optimal vertical profile cut average fuel burn of single-altitude international flights by 1–3%, and by up to about 10% for trans-oceanic traffic. — [NASA NTRS 20180004216](https://ntrs.nasa.gov/api/citations/20180004216/downloads/20180004216.pdf)
- Currie, Marcos and Turnbull (2016), wind-optimal trajectories on a 3D network: 1.0–10.3% fuel savings. — [core.ac.uk 79655865](https://core.ac.uk/download/79655865.pdf)
- Eastbound jet-stream routes were about 2 minutes faster at FL340 than at FL300 or FL390, so the wind maximum sets the best level. — [core.ac.uk / NTRS results (search snippet)](https://ntrs.nasa.gov/api/citations/19810011523/downloads/19810011523.pdf)
- Dancila and Botez (2019) optimised the cruise vertical profile with a required time of arrival (at most one altitude step) and measured the cost reduction against flying at optimal speed at the initial altitude. — [Aeronautical Journal, Dancila and Botez](https://www-cambridge-org.ezproxyberklee.flo.org/core/services/aop-cambridge-core/content/view/80FAE4E44648B797CE18BFE12D39E4C4/S0001924019000472a.pdf/vertical-flight-profile-optimization-for-a-cruise-segment-with-rta-constraints.pdf)
- The optimal vertical profile depends on aircraft type, gross weight and environmental conditions, and the climb fuel cost is part of the trade. — [UBI thesis](https://ubibliorum.ubi.pt/bitstreams/164274f1-f23d-4300-9b9a-01bc6649a469/download)
- Honeywell markets an FMS "wind trade steps" evaluation; its content was not read. — [Honeywell article](https://www.honeywellaerospace.com/us/en/insights/articles/inside-the-fms-wind-trade-steps-evaluation)

### Inferences
- **Selecting altitude in wind.** For each candidate altitude h, compute specific ground range SGR(h) = (V*(h) + V_w,along(h)) / ṁ_f(h) over the leg, then choose h to maximise SGR minus the amortised climb and descent penalty.
  - For an airliner at 240 m/s, a 20 m/s difference in wind between levels is about 8% of ground speed.
  - For this UAV at about 100 m/s TAS it is about 20%. So wind can easily override the 1/√σ altitude benefit on a headwind leg: a low-level tailwind may beat a high-level headwind. A planner should evaluate an altitude–wind grid per leg, as an EFB wind-optimal planner does, and should not fix the altitude.
- **Cruise-climb vs step climb for this UAV.** A small UAV has no ATC flight levels to keep to, so continuous cruise-climb (constant CL and throttle, rising as fuel burns) is free to fly. The fuel fraction is large (maybe 30–50% of mass versus about 25% for airliners), so W/σ changes more and the benefit over constant altitude should be larger than the airliner's 1–2%. This is an estimate; no UAV measurement was found.
- **Short legs.** Erzberger and Lee's finding (cruise below the optimum energy at short range, at most three segments) applies directly. Below some range, the optimum is a climb straight into an idle or near-idle descent with no cruise. Climbing with a jet VTOL is cheap in fuel per energy gained because it has abundant excess thrust, so the energy-state optimum is a fast, steep climb near maximum P_s/ṁ_f. Descent should be near idle at best-glide speed. With micro-turbine idle TSFC so high, idle fuel flow (143 g/min on the P300) still costs real fuel, so the descent should not be stretched.
- **Time on target.** Use the Erzberger and Lee and Burrows formulation, minimising fuel + C_t·time, with C_t solved for so that the arrival time meets the target. That is the cost index used as a free variable. For a UAV, time cost is mission value (for example, earliest on station), so cost index is the natural operator dial: 0 means maximum range, high means dash.

### Gaps
- No published wind–altitude optimisation was found for small jet UAVs, and no measured UAV gains.
- The Honeywell "wind trade steps" method was not read.

## Q4. Delta-wing aerodynamics relevant to planning

### Takeaway
A low-aspect-ratio delta has a low lift-curve slope, high drag due to lift, a delayed stall and, at high angle of attack, vortex lift (Polhamus's leading-edge-suction analogy). For planning, three consequences follow: a modest L/Dmax (about 7–9 is plausible) reached at a low CL and therefore a high speed; large drag rise in hard turns, so turns should be flown gently at speed; and a low lift slope that makes the airframe less gust-sensitive for a given wing loading.

### Cited Findings
- Polhamus's analogy treats vortex lift on sharp-edged, small-aspect-ratio deltas as a separate force derived from leading-edge suction. NASA TN D-4739 (1968) applies it to drag due to lift. NASA TN D-6243 gives charts of the potential and vortex lift and drag terms for arrow, delta and diamond wings, with a subsonic compressibility correction. — [arXiv 2609.15957, delta-wing aerodynamics](https://arxiv.org/pdf/2609.15957); [NTRS 19680022518](https://ntrs.nasa.gov/citations/19680022518); [NTRS 19710012498](https://ntrs.nasa.gov/api/citations/19710012498/downloads/19710012498.pdf)
- Slender wings give "low lift curve slopes and low aerodynamic efficiency coupled with a delay in the stall angle" compared with high-aspect-ratio wings. — [MDPI Aerospace 10(7) 597](https://www2.mdpi.com/2226-4310/10/7/597)
- On low-aspect-ratio rectangular wings, profile drag due to lift depends strongly on aspect ratio and is very high at the lowest aspect ratios. — [NTRS 19740023301 / Polhamus note (search snippet)](https://ntrs.nasa.gov/api/citations/19740023301/downloads/19740023301.pdf)

### Inferences
- **Illustrative drag polar.** For a delta with AR ≈ 2–2.5, take K ≈ 1/(π·AR·e) ≈ 0.18–0.22 with e ≈ 0.75. With no leading-edge suction (sharp edges), K tends towards 1/CLα, which is higher. With CD0 ≈ 0.015–0.025, (L/D)max = 1/(2√(K·CD0)) ≈ 6.5–9.
  - The best-range CL* = √(CD0/(3K)) ≈ 0.15–0.20, so cruise is fast and at low CL. At wing loading W/S = 400 N/m² at 6 km (ρ = 0.66), V* = √(2·400/(0.66·0.18)) ≈ 82 m/s.
  - These are textbook-form estimates. Real values must come from CFD, tunnel or flight identification (Q6).
  - Vortex lift adds lift at high angle of attack but with very high drag. It helps low-speed hover-to-wing transition and landing approaches, not cruise.
- **Turn performance and the path-curvature constraint.**
  - The radius is R = V²/(g·√(n² − 1)). At 100 m/s, a 2 g turn (60° bank) gives R ≈ 590 m and 1.5 g (48°) gives R ≈ 910 m.
  - Drag due to lift scales with n², so a 2 g turn quadruples induced drag. Near the best-range CL, induced drag is about a quarter of total drag, so total drag rises by about 1.75 times.
  - The available load factor at altitude is limited by thrust (n_max ≈ (T_avail/W)·(L/D)) and by CL_max. At 10 km the reduced thrust can limit sustained turns to modest bank angles.
  - The planner should therefore set the minimum turn radius per altitude and speed as R_min = V²/(g·√(n_sust² − 1)), not as a constant, and price turns by the fuel they cost.
- **Gusts.** The gust load increment is Δn ≈ ρ·V·CLα·U/(2·W/S). A delta's low CLα and usually high W/S make Δn per unit gust smaller than for a high-aspect-ratio wing at the same speed, a classical sharp-edged-gust result. The airframe tolerates turbulence well, but ride and sensor stability suffer at high V. Low-altitude flight in convective turbulence costs structure and comfort margin, not much efficiency.

### Gaps
- No measured drag polar or L/D was found for a small delta-wing UAV.
- No published gust-response or turn-performance data was found for small delta UAVs.

## Q5. VTOL jet and delta: hover fuel burn, transition cost, and planning take-off and landing

### Takeaway
Hover in a jet VTOL means thrust ≈ weight, so the engine runs near maximum power and fuel flow is near the full-power value (P300-class: about 0.78 kg/min per 300 N). Jet tail-sitters have flown since the Ryan X-13 (1955). Modern research platforms such as Hex-Jet use thrust vectoring plus differential thrust. No measured hover fuel or transition-energy data was found for jet VTOL UAVs, so these costs must be modelled from engine data and then fitted from logs.

### Cited Findings
- **Ryan X-13 Vertijet.** First jet tail-sitter flight tests in 1955. Both prototypes completed transitions to and from horizontal flight. — [tail-sitter overview](https://cavac.at/cavacopedia/tail-sitter)
- **ICAS 2004 tail-sitter UAV programme.** Hover attitude control was by thrust deflection. Vertical take-off used JATO rockets "since an increase in engine size is quite large if vertical takeoffs are required." — [ICAS 2004 paper 180](https://icas.org/ICAS_ARCHIVE/ICAS2004/PAPERS/180.PDF)
- **Hex-Jet.** A turbojet-powered VTOL UAV combining thrust vectoring and differential thrust for attitude control. It is a scaled prototype with flight tests, accepted to IEEE RA-L. The engine model and fuel figures were not on the abstract page. — [arXiv 2503.09148](https://arxiv.org/abs/2503.09148)
- **Thrust estimation from shaft speed** for small turbojets on VTOL drones is needed for stability margins. — [search result: arXiv deeppaper summary](https://arxiv.deeppaper.ai/papers/2503.09148v1)
- **FusionFlight JetQuad.** Four microturbines with vectoring nozzles, 160 lb maximum take-off thrust, T/W 1.2. The maker's figure of "0.3 US gal per hour" maximum fuel burn is implausible: four microturbines at 160 lbf would burn on the order of litres per minute. It is probably a unit error, so do not use it. — [UST magazine](https://www.ust-media.com/ust-magazine/UST031/98/)
- **Tail-sitter transition.** A tail-sitter pitches about 90° in each transition. Optimised transitions reduce energy and the altitude gain compared with PX4's linear transition. — [Li, PolyU](https://ira.lib.polyu.edu.hk/bitstream/10397/88249/1/Li_Transition_Optimization_VTOL.pdf)
- **P300 reference point.** Full power is 784 g/min for 300 N. — [JetCat P300 PRO](https://www.jetcat.de/en/productdetails/produkte/jetcat/produkte/Professionell/p300%20pro)

### Inferences
- **Hover fuel.** ṁ_hover ≈ TSFC(T ≈ W)·W. For a 25 kg vehicle (245 N) on P300-class engines near full power, that is about 0.6–0.7 kg/min.
- **Cruise fuel, for comparison** (assumed TSFC ≈ 0.3 kg/(N·h) at part throttle). At L/D 7 the thrust is 35 N, giving about 10.5 kg/h, or 0.175 kg/min at about 6 km/min. That is about 0.03 kg/km.
- **So one minute of hover costs about 20 km of cruise fuel.** Illustrative, not measured.
- **Planning rules that follow:**
  - Minimise hover time.
  - Make vertical take-off and landing segments short: climb vertically only to obstacle-clearance height, then transition.
  - Do not loiter in hover. Hold on the wing, in a racetrack at best-endurance speed (V_md for a jet, where minimum thrust gives minimum fuel at constant TSFC).
  - Budget a fixed fuel and time cost for each transition, and for each landing a reserve of N seconds of full-power hover, including hot-and-high derating (thrust ∝ δ, with the EGT limit reached sooner).
- **Hot-and-high hover.** Maximum static thrust falls roughly with δ and further on hot days. A vehicle with T/W = 1.2 at sea level ISA may have T/W ≈ 1.0 at a 2,000 m density altitude. The planner must check hover feasibility at the landing site's density altitude and the landing mass, and must not assume take-off conditions.

### Gaps
- No measured hover fuel flow, transition fuel or endurance data was found for any jet VTOL UAV (Hex-Jet's full text was not read). Nothing was retrieved on Boeing Phantom Swift or the Aurora XV-24 for this question.

## Q6. Performance-model frameworks (BADA, OpenAP) and refining a model from flight data

### Takeaway
BADA's Total Energy Model (thrust − drag)·V = W·dh/dt + m·V·dV/dt, with an energy-share factor and a TSFC-based fuel model, is the standard ATM form. It reports a mean vertical-speed error under 70 fpm and fuel-flow error "well below 5%" for 25 types. OpenAP is the open alternative, built from a drag polar plus ICAO fuel-flow polynomials. Both have the right structure for a small jet UAV. The coefficients must come from the vehicle itself, by identifying the drag polar and TSFC from logs and then tracking a performance factor flight by flight.

### Cited Findings
- **BADA.** BADA (EUROCONTROL) is built on a Total Energy Model that links kinematics and kinetics through an energy-share factor, with mass change driven by a fuel-consumption model. — [Nuic, Poles and Mouillet, BADA overview](https://mail.kia.prz.edu.pl/~ssamolej/Literatura_READ2020/overview-bada-apm.pdf)
- **BADA 4 validation.** Across 25 aircraft types, mean vertical-speed error was under 70 fpm and fuel-flow error "well below 5%." The reference data covers the full envelope. — [EUROCONTROL BADA documents](https://www.eurocontrol.int/archive_download/all/node/11579)
- **BADA fuel bounds.** The BADA Performance Table Files give nominal, high and low fuel flow per phase, which pycontrails uses to clip values. — [pycontrails BADA3 docs](https://py.contrails.org/api/pycontrails.ext.bada.BADA3.html)
- **Calibration against flight data.** A third-party patent describes adjusting BADA drag and fuel coefficients until modelled fuel flow is within about 1% of actual. This is not an official BADA procedure. — [USPTO 12437655](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/12437655)
- **OpenAP** (Sun, Hoekstra and Ellerbroek, *Aerospace* 7(8):104, 2020). Drag polars come only from open data. Fuel flow and emissions come mainly from the ICAO engine emissions databank, as polynomials derived from the Acropole model. It is a Python library with `Drag`, `Thrust` and `FuelFlow` classes. The licence is stated as LGPL v3 in the main repo, but one summary says GPL; check the LICENSE file. — [OpenAP GitHub](https://github.com/junzis/openap); [TU Delft record](https://research.tudelft.nl/en/publications/openap-an-open-source-aircraft-performance-model-for-air-transpor)

### Inferences
- **Model form for this UAV.** Use BADA- or OpenAP-style point mass:
  - **Energy equation:** (T − D)·V = m·g·ḣ + m·V·V̇, with D = q·S·(CD0 + K·CL²) plus an optional Mach term.
  - **Thrust available:** T_avail(N/√θ, M)·δ, from the static datasheet and corrected-parameter scaling.
  - **Fuel flow:** ṁ_f = δ·√θ·f(T/δ, M), a part-throttle TSFC curve shaped like the P80 and P300 data.
- **Identification from logs.** In steady level unaccelerated segments T = D, so with thrust known from RPM (static thrust–RPM map, corrected by δ and θ) CD0 and K follow by linear regression of CD on CL². Accelerating or climbing segments supply more points through the energy equation. Fuel flow against corrected thrust and RPM gives the TSFC map.
- **Online refinement.** Track two performance factors, a drag multiplier and a fuel-flow multiplier, updated after each flight by exponentially weighted least squares. This is the airline practice already noted in the earlier notes, applied here separately to the airframe and the engine.
- **Choosing OpenAP or BADA.** Neither has small UAV or micro-turbojet types. Use the structure (and OpenAP's code) with your own coefficients.

### Gaps
- No public BADA or OpenAP model was found for a UAV or micro turbojet.
- No paper was found that identifies a drag polar and TSFC for a jet UAV from flight data.

## Q7. Minimum time vs minimum fuel vs cost index, and time on target

### Takeaway
The recognised framework is Erzberger and Lee's and Barman and Erzberger's single cost J = fuel + C_t·time. Here C_t = 0 is minimum fuel (maximum range), large C_t is minimum time, and a fixed arrival time is handled by treating C_t as the multiplier that meets the target, as in the Burrows and Sorensen and Waters line of work and the 2010 ICAS fixed-arrival-time cruise analysis. FMS cost index is the same idea.

### Cited Findings
- Fuel-plus-time cost and minimum-fuel, minimum-time and minimum-DOC trajectories are functions of range. — [NTRS 19760005964](https://ntrs.nasa.gov/citations/19760005964); [TRID 77970](https://trid.trb.org/View/77970)
- Minimum fuel at constant altitude with a fixed arrival time is a singular optimal-control problem. — [ICAS 2010 paper 103](https://icas.org/ICAS_ARCHIVE/ICAS2010/PAPERS/103.PDF)
- Time-fuel-optimal cruise navigation with heading and throttle controls via Pontryagin's principle (2023) builds on Pargett and Ardema. — [arXiv 2305.13577](https://arxiv.org/pdf/2305.13577)
- CI = 0 means maximum range; CI = 999 means maximum-envelope speed. — [Honeywell](https://www.honeywellaerospace.com/us/en/insights/articles/benefits-of-ngmfs-gold-package-cost-index-econ-speeds)
- A unified cruise-speed formulation with variable cost index exists for both fuel-burning and all-electric aircraft. — [arXiv 2410.01045](https://arxiv.org/html/2410.01045v1)

### Inferences
- **For a jet UAV, the operator control should be one "urgency" value (cost index)** that maps to ECON speed and altitude per leg. Time on target then means solving for the C_t whose trajectory arrives on time. The arrival time is monotone in C_t, so this is a 1-D root-find, which is cheap onboard.
- **Fuel cost of dashing.** Above V*, drag rises steeply (CD0 term ∝ V²), and turbojet TSFC also rises with Mach. On a flat-ish micro-turbojet curve, going from V* to V_max can easily double fuel per km. The planner should show the fuel cost of each minute saved.
- **Minimum time.** Fly at maximum thrust and the speed that maximises V subject to the drag = thrust and Mach limits. Climb per Rutowski's maximum-P_s schedule.

### Gaps
- No published cost-index study for UAVs was found.
- The full texts of Burrows (1983) and Sorensen and Waters (1981) were not retrieved.
