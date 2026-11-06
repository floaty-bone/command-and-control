# Landmark literature on fixed-wing aircraft / UAV path planning: an evidence-ranked map (2020–2026 emphasis)

Scope note, 2026-11-06. Citation counts are **Semantic Scholar (S2) counts**, pulled through the S2 Graph API (`paper/search/match`) on 2026-11-06. Google Scholar could not be queried by machine, so **no Google Scholar numbers are given**. S2 usually counts fewer citations than Google Scholar, often 30–60% fewer for older and book items, so read the numbers as a ranking, not as absolutes. Each count is linked to the paper's DOI, or to its arXiv or other page when there is no DOI.

This builds on `research_notes/Drone route planning state of the art/search_sampling.md` and `optimal_control.md` and does not repeat what is there. It adds venue and citation data, corrects two attributions (see §1), and adds the 2023–2026 top-venue positions.

Primary abstracts were read for:
- Karaman & Frazzoli (RRT*/PRM*), Gammell et al. (BIT*) and Janson et al. (FMT*);
- Song et al. (Science Robotics 2023);
- Orthey, Chamzas & Kavraki (Annual Review CRAS 2024, full text via ar5iv).

Items marked "background knowledge" were not checked against a source in this session.

## 1. Landmark surveys: what they are, how cited, what they conclude for fixed-wing route planning

### Takeaway
The most cited surveys that apply here are general robotics or optimal-control references, not fixed-wing ones:
- LaValle's book, and Betts (JGCD 1998), the most cited survey in the whole set at 2,906 S2 citations;
- Paden et al. (T-IV 2016, cars, 2,521);
- Aggarwal & Kumar (912), the most cited UAV-specific survey, but in a low-prestige venue for this topic;
- Goerzen, Kong & Mettler (JIRS 2010, 798), the most cited guidance-oriented UAV survey.

The surveys agree on one thing. No single family wins. Graph search is resolution complete but scales poorly with dimension. Sampling is probabilistically complete or asymptotically optimal. Optimisation is locally optimal and fast, and it needs a good initial guess. For vehicles with differential constraints, such as fixed-wing aircraft, the field's standard design has layers: a global discrete or sampled search, then a local trajectory optimisation, then a tracking controller.

### Cited Findings
- **Betts, "Survey of Numerical Methods for Trajectory Optimization", JGCD 21(2), 1998.** S2 count: 2,906. This is the canonical aerospace reference for direct versus indirect transcription — [DOI 10.2514/2.4231](https://doi.org/10.2514/2.4231). Its conclusions (direct collocation with sparse NLP is the robust workhorse; indirect methods are accurate but fragile) are background knowledge; I did not re-read the full text this session.
- **Paden, Čáp, Yong, Yershov & Frazzoli, "A Survey of Motion Planning and Control Techniques for Self-Driving Urban Vehicles", IEEE T-IV 1(1), 2016.** S2 count: 2,521 — [DOI 10.1109/TIV.2016.2578706](https://doi.org/10.1109/TIV.2016.2578706). It covers cars, but its taxonomy carries over to any vehicle with differential constraints: graph search on lattices, incremental sampling (RRT/RRT*), variational/optimisation methods, and the hierarchy of route → behaviour → motion planning → control. That reading of its content is background knowledge.
- **LaValle, *Planning Algorithms*, Cambridge University Press, 2006.** S2 count: 4,163, likely a large undercount for a book — [DOI 10.1017/CBO9780511546877](https://doi.org/10.1017/CBO9780511546877). It is the standard textbook that defines resolution completeness, probabilistic completeness, and planning under differential constraints (Part IV).
- **Aggarwal & Kumar, "Path planning techniques for unmanned aerial vehicles: A review, solutions, and challenges", *Computer Communications* 149, 2020.** S2 count: 912 — [DOI 10.1016/j.comcom.2019.10.014](https://doi.org/10.1016/j.comcom.2019.10.014). Flag: it is highly cited, but it appears in a networking journal, not a robotics, controls or GNC venue, so it carries little authority on algorithms.
- **Goerzen, Kong & Mettler, "A Survey of Motion Planning Algorithms from the Perspective of Autonomous UAV Guidance", J. Intelligent & Robotic Systems 57, 2010.** S2 count: 798 — [DOI 10.1007/s10846-009-9383-1](https://doi.org/10.1007/s10846-009-9383-1). Mettler (Minnesota) is a recognised guidance researcher. JIRS is a mid-tier venue. The survey's framing rests on differential constraints, completeness and optimality guarantees, and computational cost. That description is background knowledge; the full text was not re-read this session.
- **Yang, Qi, Song, Xiao et al., "Survey of Robot 3D Path Planning Algorithms", *Journal of Control Science and Engineering* (Hindawi), 2016.** S2 count: 323 — [DOI 10.1155/2016/7426913](https://doi.org/10.1155/2016/7426913). Flag: Hindawi is a low-impact venue. The survey is a taxonomy (sampling, node-based, bio-inspired, mathematical-model, multi-fusion), not an expert verdict.
- **Malyuta, Reynolds, Szmuk, Lew, Bonalli, Pavone & Açıkmeşe, "Convex Optimization for Trajectory Generation", IEEE Control Systems Magazine 42(5), 2022.** S2 count: 276 — [DOI 10.1109/MCS.2022.3187542](https://doi.org/10.1109/MCS.2022.3187542). The tutorial covers lossless convexification, SCvx and GuSTO, and lists fixed-wing and quadrotor motion planning among the applications — [arXiv 2106.09125](https://arxiv.org/abs/2106.09125).
- **Correction to the brief.** The "Mathematical models for aircraft trajectory design: a survey" that S2 matches is by **Delahaye, Puechmorel, Tsiotras & Feron**, a 2013/2014 chapter in *Air Traffic Management and Systems* (Springer LNEE / ENRI EN-023). It is not a Rodionova paper. S2 count: 98 — [DOI 10.1007/978-4-431-54475-3_12](https://doi.org/10.1007/978-4-431-54475-3_12). It is a conference-book chapter with modest impact. Its ATM authors (Delahaye at ENAC, Feron, Tsiotras) are recognised in the field.
- **Orthey, Chamzas & Kavraki, "Sampling-Based Motion Planning: A Comparative Review", *Annual Review of Control, Robotics, and Autonomous Systems* 7:285–310, 2024** — [DOI 10.1146/annurev-control-061623-094742](https://doi.org/10.1146/annurev-control-061623-094742); [Kavraki lab](https://kavrakilab.org/publications/orthey2024-review-sampling.html). This is the main 2024 top-venue review. Its conclusions, from the full text on ar5iv:
  - "there is no single planner that has the best performance across all scenarios".
  - BIT* had the best cost convergence in 5 of 6 classical scenarios, and RRT-Connect had the best success rate in manipulation.
  - For dynamic (kinodynamic) problems, "only Kinodynamic-RRT is able to find solutions, while the optimal planner SST* cannot solve any of the scenarios".
  - Motion optimisation "usually finds only locally optimal solutions" with no completeness guarantees.
  - Search-based planning guarantees only resolution completeness and scales poorly with dimension.
  - Benchmarks ran at OMPL default parameters.
  — [ar5iv 2309.13119](https://ar5iv.labs.arxiv.org/html/2309.13119)
- **Hanover et al., "Autonomous Drone Racing: A Survey", IEEE T-RO 40, 2024.** It covers model-based and learning-based quadrotor racing and states the field is "far from having solved autonomous drone racing" — [DOI 10.1109/TRO.2024.3400838](https://doi.org/10.1109/TRO.2024.3400838); [arXiv 2301.01755](https://arxiv.org/html/2301.01755v4). It is quadrotor-only.

### Inferences
- None of the high-citation surveys is about fast fixed-wing aircraft over long routes. The surveys that come closest in topic are the aerospace and ATM line (Betts; Delahaye et al.) and the UAV-guidance line (Goerzen/Mettler). The robotics surveys (Paden, Orthey) give the guarantee taxonomy that transfers.
- The 2024 Annual Review benchmark has a result that matters for a fixed-wing (kinodynamic) planner. Asymptotically optimal kinodynamic planners such as SST* failed on its dynamic scenarios, and only plain kinodynamic RRT succeeded. That argues against relying on AO sampling with forward propagation for a fast jet, and for closed-form steering (Dubins or trochoids) or lattices.

### Gaps
- I found no 2022–2026 survey of fixed-wing path planning specifically in a top venue (T-RO, IJRR, JGCD, Annual Reviews, Science Robotics). The fixed-wing reviews that turn up are in MDPI, RAIRO-OR and similar venues, for example [RAIRO-OR 2024](https://www.rairo-ro.org/articles/ro/pdf/2024/04/ro220216.pdf), and they are low-impact.
- No Google Scholar counts are given. S2 found no reliable record for Beard & McLain's book *Small Unmanned Aircraft: Theory and Practice* (Princeton UP, 2012): it matched a book review instead.

## 2. Landmark algorithm papers: citations, venue, and guarantees as originally stated

### Takeaway
The most cited algorithms in the set are A* (14,165), Karaman–Frazzoli RRT*/PRM* (5,980), LaValle's RRT (5,262), PRM (5,015), Sethian's fast marching (3,736) and Dubins (3,449). Recent quadrotor work is heavily cited: Kaufmann et al. in Nature (1,063), Mellinger–Kumar minimum snap (2,547), and GCOPTER (496, T-RO). The fixed-wing-in-wind papers have small counts (McGee 158, Techy & Woolsey 187, Chitsaz & LaValle 311). The specialist fixed-wing line is much less cited than the general robotics line.

### Cited Findings (S2 citations, venue, guarantee)
**Graph search**
- **Dijkstra (1959).** Not queried. It is exact shortest paths with non-negative edge costs (background knowledge).
- **Hart, Nilsson & Raphael, A*, IEEE Trans. Systems Science and Cybernetics, 1968.** S2 count: 14,165 — [DOI 10.1109/TSSC.1968.300136](https://doi.org/10.1109/TSSC.1968.300136). Optimal with an admissible heuristic (background knowledge).
- **Koenig & Likhachev, D* Lite (AAAI 2002).** S2 count: 1,178; S2 gives no DOI or venue — [S2 match](https://www.semanticscholar.org/search?q=D*%20Lite). Incremental replanning that returns the same paths as repeated A* (background knowledge).
- **Likhachev, Gordon & Thrun, ARA* (NIPS 2003).** S2 count: 901 — [NeurIPS proceedings](https://papers.nips.cc/paper/2382-ara-anytime-a-with-provable-bounds-on-sub-optimality). Anytime, with a provable ε sub-optimality bound (named in the title).
- **Pivtoraiko, Knepper & Kelly, "Differentially constrained mobile robot motion planning in state lattices", J. Field Robotics 26(3), 2009.** S2 count: 523 — [DOI 10.1002/rob.20285](https://doi.org/10.1002/rob.20285). Resolution complete and optimal with respect to the lattice and its primitive set (background knowledge).
- **Dolgov, Thrun, Montemerlo & Diebel, Hybrid A*.** Two papers:
  - Workshop paper, 2008. S2 count: 511.
  - IJRR 29(5), 2010. S2 count: 996 — [DOI 10.1177/0278364909359210](https://doi.org/10.1177/0278364909359210).

  Hybrid A* gives no completeness or optimality guarantee, because states are pruned within each cell (background knowledge).

**Sampling-based planning**
- **Kavraki, Švestka, Latombe & Overmars, PRM, IEEE T-RA 1996.** S2 count: 5,015 — [DOI 10.1109/70.508439](https://doi.org/10.1109/70.508439).
- **LaValle, RRT, TR 98-11, 1998.** S2 count: 5,262. A technical report — [S2](https://www.semanticscholar.org/search?q=Rapidly-exploring%20random%20trees%3A%20A%20new%20tool%20for%20path%20planning).
- **Karaman & Frazzoli, "Sampling-based algorithms for optimal motion planning", IJRR 30(7), 2011.** S2 count: 5,980 — [DOI 10.1177/0278364911406761](https://doi.org/10.1177/0278364911406761).
  - PRM and RRT have probabilistic completeness, but the cost returned by widely used sampling algorithms "converges almost surely to a non-optimal value".
  - PRM* and RRT* "are provably asymptotically optimal", with complexity "within a constant factor" of their probabilistically complete counterparts — [arXiv 1105.1186](https://arxiv.org/abs/1105.1186).
- **Gammell, Srinivasa & Barfoot, Informed RRT* (IROS 2014).** S2 count: 1,192 — [DOI 10.1109/IROS.2014.6942976](https://doi.org/10.1109/IROS.2014.6942976).
- **Gammell, Barfoot & Srinivasa, BIT*, IJRR 39(5), 2020** (arXiv 2017). S2 count: 262 — [DOI 10.1177/0278364919890396](https://doi.org/10.1177/0278364919890396).
  - "Almost-surely asymptotically optimal", and anytime: the approximation "improves indefinitely with additional computational time".
  - It "unifies" A*-style ordered graph search with RRT*-style incremental sampling.
  - The abstract does not mention probabilistic completeness — [arXiv 1707.01888](https://arxiv.org/abs/1707.01888).
- **Janson, Schmerling, Clark & Pavone, FMT*, IJRR 34(7), 2015.** S2 count: 644 — [DOI 10.1177/0278364915577958](https://doi.org/10.1177/0278364915577958).
  - "Proven to be asymptotically optimal", with the field's first convergence-rate bounds (roughly n^(-1/d)).
  - It beats PRM* and RRT* at a fixed time budget, "especially in high-dimensional configuration spaces and … where collision-checking is expensive" — [arXiv 1306.3532](https://arxiv.org/abs/1306.3532).
- **Li, Littlefield & Bekris, SST/SST*, IJRR 35(5), 2016.** S2 count: 320 — [DOI 10.1177/0278364915614386](https://doi.org/10.1177/0278364915614386). Asymptotically near-optimal without a steering function (background knowledge; OMPL's classification is in the earlier notes).

**Fixed-wing kinematics and wind**
- **Dubins, Amer. J. Math. 79, 1957.** S2 count: 3,449 — [DOI 10.2307/2372560](https://doi.org/10.2307/2372560). The shortest paths of bounded curvature are CSC or CCC.
- **Chitsaz & LaValle, "Time-optimal paths for a Dubins airplane", IEEE CDC 2007.** S2 count: 311 — [DOI 10.1109/CDC.2007.4434966](https://doi.org/10.1109/CDC.2007.4434966).
- **Owen, Beard & McLain, "Implementing Dubins Airplane Paths on Fixed-wing UAVs", Handbook of Unmanned Aerial Vehicles, Springer 2014/2015.** S2 count: 192 — [DOI 10.1007/978-90-481-9707-1_120](https://doi.org/10.1007/978-90-481-9707-1_120).
- **McGee, Spry & Hedrick, "Optimal path planning in a constant wind with a bounded turning rate", AIAA GNC 2005.** S2 count: 158 — [DOI 10.2514/6.2005-6186](https://doi.org/10.2514/6.2005-6186). It is a conference paper. McGee and Hedrick solved the Zermelo–Markov–Dubins problem in steady uniform wind with Pontryagin's maximum principle; that statement is second-hand from a Penn State paper (search snippet). I did not find a 2007 JGCD paper "Optimal path planning with a kinematic airplane model" by McGee & Hedrick in this session, so that citation in the brief is unverified.
- **Techy & Woolsey, "Minimum-Time Path Planning for UAVs in Steady Uniform Winds", JGCD 32(6), 2009.** S2 count: 187 — [DOI 10.2514/1.44580](https://doi.org/10.2514/1.44580).

**Eikonal, fast marching and level-set methods**
- **Sethian, "A fast marching level set method for monotonically advancing fronts", PNAS 93(4), 1996.** S2 count: 3,736 — [DOI 10.1073/pnas.93.4.1591](https://doi.org/10.1073/pnas.93.4.1591).
- **Sethian & Vladimirsky, "Ordered upwind methods for static Hamilton–Jacobi equations", PNAS 98(20), 2001.** S2 count: 242 — [DOI 10.1073/pnas.201222998](https://doi.org/10.1073/pnas.201222998). The longer SIAM J. Numer. Anal. 41 (2003) version was not queried.
- **Lolla, Lermusiaux, Ueckermann & Haley, "Time-optimal path planning in dynamic flows using level set equations: theory and schemes", Ocean Dynamics 64(10), 2014.** S2 count: 162 — [DOI 10.1007/s10236-014-0757-y](https://doi.org/10.1007/s10236-014-0757-y). S2 lists the venue under Ocean Dynamics' former name, *Deutsche Hydrographische Zeitschrift*.

**Quadrotor trajectory generation**
- **Mellinger & Kumar, minimum snap, ICRA 2011.** S2 count: 2,547 — [DOI 10.1109/ICRA.2011.5980409](https://doi.org/10.1109/ICRA.2011.5980409).
- **Richter, Bry & Roy, "Polynomial Trajectory Planning for Aggressive Quadrotor Flight in Dense Indoor Environments", ISRR 2013 / Springer STAR 2016.** S2 count: 835 — [DOI 10.1007/978-3-319-28872-7_37](https://doi.org/10.1007/978-3-319-28872-7_37).
- **Zhou, Gao et al., Fast-Planner ("Robust and Efficient Quadrotor Trajectory Generation for Fast Autonomous Flight"), RA-L 2019.** S2 count: 631 — [DOI 10.1109/LRA.2019.2927938](https://doi.org/10.1109/LRA.2019.2927938).
- **Zhou, Wang, Ye, Xu & Gao, EGO-Planner, RA-L 2021.** S2 count: 620 — [DOI 10.1109/LRA.2020.3047728](https://doi.org/10.1109/LRA.2020.3047728).
- **Wang, Zhou, Xu & Gao, GCOPTER/MINCO, "Geometrically Constrained Trajectory Optimization for Multicopters", IEEE T-RO 38(5), 2022.** S2 count: 496 — [DOI 10.1109/TRO.2022.3160022](https://doi.org/10.1109/TRO.2022.3160022).

**Learning and racing**
- **Song, Romero, Müller, Koltun & Scaramuzza, "Reaching the limit in autonomous racing: Optimal control versus reinforcement learning", Science Robotics 8(82), 2023.** S2 count: 353 — [DOI 10.1126/scirobotics.adg1462](https://doi.org/10.1126/scirobotics.adg1462).
  - RL's advantage is not better optimisation: RL "optimizes a better objective".
  - Optimal control's split into planning then control, through an intermediate trajectory, limits the behaviours the controller can express. RL optimises the task-level objective directly and uses domain randomisation against model error — [arXiv 2310.10943](https://arxiv.org/abs/2310.10943).
- **Kaufmann, Bauersfeld, Loquercio, Müller, Koltun & Scaramuzza, "Champion-level drone racing using deep reinforcement learning" (Swift), Nature 620, 2023.** S2 count: 1,063 — [DOI 10.1038/s41586-023-06419-4](https://doi.org/10.1038/s41586-023-06419-4).

**Fixed-wing aggressive flight**
- **Bry, Richter, Bachrach & Roy, "Aggressive flight of fixed-wing and quadrotor aircraft in dense indoor environments", IJRR 34(7):969–1002, 2015.** S2 count: 175 — [DOI 10.1177/0278364914558129](https://doi.org/10.1177/0278364914558129). It introduced "Dubins–Polynomial" trajectories that make fixed-wing trajectories optimisable, and it flew at up to 11 m/s with the fixed-wing aircraft — [MIT DSpace](https://dspace.mit.edu/handle/1721.1/106948).

### Inferences
- **The guarantee hierarchy as the originals state it:**
  - Exact or optimal: Dijkstra, and A* with an admissible heuristic.
  - Bounded sub-optimal: ARA* (ε) and weighted A*.
  - Resolution complete and optimal with respect to the discretisation: lattices, and Chakrabarty–Langelaan's tree.
  - Probabilistically complete only: RRT and PRM.
  - Almost-surely asymptotically optimal: RRT*, PRM*, BIT* and FMT*.
  - Asymptotically near-optimal: SST.
  - Globally optimal as the grid is refined, for the time-optimal HJ/eikonal problem: FMM, OUM and level sets. FMM is isotropic; OUM is anisotropic and static; level sets handle time-varying flows.
  - Locally optimal at best, with no completeness: NLP, SCP and polynomial/MINCO optimisation.
  - No guarantees: RL policies.
- The guarantees of the AO sampling planners hold for geometric path length. Under differential constraints they need a steering function (an exact Dubins or trochoidal solution), or SST-type forward propagation. The Orthey benchmark found SST* failing on dynamic problems.

### Gaps
- No Google Scholar counts were collected. Dijkstra 1959 and the 2003 SIAM OUM paper were not queried. The S2 records for D* Lite and the LaValle RRT report have no DOI.
- The S2 lookups for AIT*/EIT* (Strub & Gammell), Orthey 2024, Reeds–Shepp and Webb & van den Berg kinodynamic RRT* had not come back when these notes were written.

## 3. Which families apply to a fast fixed-wing (turbojet delta, ~100–250 m/s) over 10–500 km, and which are quadrotor-in-clutter methods

### Takeaway
Fixed-wing applicable:
- graph or lattice search over forecast wind;
- Dubins, Dubins-airplane and trochoidal steering for local geometry;
- anisotropic HJ methods (OUM or level sets) for minimum time in wind;
- direct collocation or SCP to refine speed and altitude.

Quadrotor-in-clutter, and not transferable:
- minimum snap, Fast-Planner, EGO-Planner and GCOPTER/MINCO all rely on differential flatness of multicopters, polynomial or B-spline position parametrisation, and local occupancy/ESDF maps of metres to tens of metres;
- Swift and Song et al. are learned policies for a fixed race track.

The experts who work on fixed-wing flight in wind are Langelaan (Penn State), Beard & McLain (BYU), Frew (Colorado), the Siegwart/ETH ASL group (Achermann, Lim, Lawrance, Duan, Oettershagen), Roy/Bry/Richter (MIT), Techy & Woolsey (Virginia Tech), McGee & Hedrick (Berkeley), Lermusiaux (MIT, flows), Delahaye (ENAC, ATM) and Karaman (MIT, agile fixed-wing).

### Cited Findings
- **Langelaan / Chakrabarty (Penn State).**
  - "Energy-Based Long-Range Path Planning for Soaring-Capable UAVs", JGCD 34(4):1002–1015, 2011. A graph-based energy-map method over a set of waypoints, with output of waypoints, segment speeds and headings, in a realistic ridge-lift and wave wind field. It reportedly does well without A*'s heuristics (abstract-level evidence) — [JGCD record (DOI 10.2514/1.52738)](https://bvbvf1.bib-bvb.de/vufind/PrimoRecord/cdi_crossref_primary_10_2514_1_52738).
  - An A* companion paper (2010) uses a weighted sum of energy and distance to goal — [Penn State pubs](https://www.aero.psu.edu/avia/pubs/ChaLan10.pdf).
- **ETH ASL (Siegwart group).**
  - Lim, Achermann, Girod, Lawrance & Siegwart, "Safe Low-Altitude Navigation in Steep Terrain with Fixed-Wing Aerial Vehicles", IEEE RA-L 9(5):4599–4606, 2024. It uses periodic (circular) paths to classify inevitable-collision states. A sampling-based planner joins safe loiter circles, and the system was flight-tested in alpine terrain. The code is at ethz-asl/terrain-navigation — [arXiv 2401.04831](https://arxiv.org/abs/2401.04831).
  - Duan, Achermann, Lim & Siegwart (2024, IEEE): energy-optimised RRT* in WRF wind fields. The IEEE copyright is confirmed; the venue is likely IROS, unverified — [arXiv 2404.02077](https://arxiv.org/abs/2404.02077).
- **Karaman (MIT).** Tal, Ryou & Karaman, "Aerobatic Trajectory Generation for a VTOL Fixed-Wing Aircraft Using Differential Flatness", IEEE T-RO 39(6):4805–4819, 2023 — [arXiv 2207.03524](https://arxiv.org/pdf/2207.03524). This is agile flight for a tailsitter, not long-range routing.
- **Frew (Colorado).** Hirst, Reale & Frew (2025) flight-tested NMPC path following for fixed-wing sUAS in wind (detail in optimal_control.md) — [arXiv 2512.24326](https://arxiv.org/html/2512.24326v1).
- **Trochoidal steering (Schopferer et al.).** "Path Planning for Unmanned Fixed-Wing Aircraft in Uncertain Wind Conditions Using Trochoids" (ICUAS 2018) argues that trochoidal turn segments give "run-time efficient path planning under consideration of the prevailing wind" — [CMU RI](https://www.ri.cmu.edu/publications/path-planning-for-unmanned-fixed-wing-aircraft-in-uncertain-wind-conditions-using-trochoids).
- **Paranjape et al.** "Real-time motion planning with a fixed-wing UAV using an agile maneuver space", Autonomous Robots, 2019. A library of steady and transient agile manoeuvres — [ACM DL / Springer](https://dl.acm.org/doi/abs/10.1007/s10514-019-09863-2).
- **Fixed-wing search-then-optimise is mostly in mid- or low-tier venues.** Examples:
  - Hybrid A* global planning plus a learned local planner (MDPI Sensors 2024) — [Sensors 24(12):3984](https://doi.org/10.3390/s24123984);
  - gradient-based B-spline planning seeded by front-end search (Chinese Journal of Aeronautics, 2026) — [ScienceDirect](https://www.sciencedirect.com/science/article/pii/S1000936126000452);
  - an A*-guided initialisation (MDPI Applied Sciences 2026) — [MDPI](https://www.mdpi.com/2076-3417/16/18/9051).

### Inferences
- **Turn-radius scale.** R = V²/(g·tan φ). At 200 m/s, R is about 2.35 km at 60° bank and about 7.1 km at 30° bank. At 100 m/s it is about 0.59 km and 1.8 km. This is a calculation, not a source. On a 10–500 km route, turn geometry therefore matters only at the endpoints, at hazard edges and at waypoints. That supports coarse wind-aware global search plus Dubins/trochoid steering at the nodes, as in the earlier notes.
- **Wind ratio.** At 100–250 m/s the ratio of wind to airspeed is small: jet-stream winds of 30–70 m/s are 0.1–0.5 of airspeed. The anisotropy is milder than for small UAVs. Isotropic or mildly anisotropic graph costs are adequate, and the extreme-anisotropy arguments for OUM matter less. This is an inference.
- **Indoor and terrain methods.** The MIT fixed-wing indoor work (11 m/s) and the ETH terrain-following work (small, slow aircraft) are the fixed-wing-specific top-venue papers. Neither targets jet speeds or 500 km ranges. The scale gap is real.

### Gaps
- I found no top-venue paper on global path planning for jet-speed (100–250 m/s) fixed-wing UAVs. Relevant work at that speed sits in the ATM/airline literature (see optimal_control.md) and, likely, in missile and cruise-missile route-planning literature that I did not search.
- The Beard & McLain book (*Small Unmanned Aircraft*, Princeton 2012) has path-planning chapters on RRT with Dubins paths and Voronoi graphs. That is background knowledge; the content and citation count were not verified this session.

## 4. What 2023–2026 top-venue work considers the state of the art, and what it supersedes

### Takeaway
In top venues, the 2023–2024 state of the art is quadrotor-centred.
- Sampling: BIT* and similar informed batch planners are the best general-purpose AO planners (Annual Review 2024), but no planner wins everywhere.
- Multicopters: MINCO/GCOPTER-style search-seeded trajectory optimisation is the standard (T-RO 2022).
- Racing: learned policies beat optimal control at the limit of performance (Science Robotics 2023; Nature 2023).

For fixed-wing aircraft, the top-venue state of the art is wind- and terrain-aware sampling with closed-form Dubins/trochoid steering and safe-loiter guarantees (ETH RA-L 2024), plus differential-flatness trajectory generation for agile flight (T-RO 2023). I found no top-venue fixed-wing global planner that is learning-based.

### Cited Findings
- No planner dominates the 24-scenario benchmark. BIT* leads on cost convergence in classical problems. Kinodynamic AO (SST*) failed on dynamic problems — [Orthey et al., Annual Review CRAS 2024](https://ar5iv.labs.arxiv.org/html/2309.13119).
- Learning beats optimal control in drone racing because RL "optimizes a better objective" — [Song et al., Science Robotics 2023](https://arxiv.org/abs/2310.10943). Swift beat human champions — [Kaufmann et al., Nature 2023](https://doi.org/10.1038/s41586-023-06419-4).
- Fixed-wing aircraft in steep terrain: periodic-path ICS classification plus sampling, flight-tested — [Lim et al., RA-L 2024](https://arxiv.org/abs/2401.04831).
- Fixed-wing learning-based planning in wind appears in non-top venues. Example: 2LRRL-FW, a two-layer risk-aware RL method for fixed-wing aircraft in urban wind (Aerospace Science and Technology, 2026). It reports 13–25% lower trajectory risk for 3–7% longer paths — [BUAA record](https://research.buaa.edu.cn/en/publications/safe-path-planning-for-fixedwing-uavs-in-dynamic-urban-wind-field/).

### Inferences
- **What has been superseded:**
  - RRT, which is not asymptotically optimal, by RRT*, informed RRT* and BIT* (2011 → 2014 → 2020) for optimal geometric planning.
  - Minimum snap, which fixes segment times, by MINCO/GCOPTER, which optimises space and time jointly, for multicopters.
  - In racing, model-based optimal control by learned policies.
  - None of these replacements concerns long-range fixed-wing routing.
  - Dijkstra/A* on a wind-weighted graph, lattice search, and HJ/level-set minimum time have not been superseded for that problem. They remain what is used in airline/ATM practice and in the Langelaan and ENRI work cited in the earlier notes.
- **Learning's case does not transfer to C2 route planning.** It rests on a fixed task (a known track) and maximum-performance control. A C2 route planner needs repeatability, explainability and constraint guarantees (no-fly zones). None of the learning papers provides those guarantees.

### Gaps
- No 2023–2026 Science Robotics, T-RO, IJRR or JGCD paper on long-range fixed-wing route planning in forecast wind was found in about 15 searches. This may be a gap in my search: JGCD in particular is poorly indexed by the search tool.
- Kaufmann et al.'s Nature abstract was not fetched, so only its S2 citation and venue data are given.
