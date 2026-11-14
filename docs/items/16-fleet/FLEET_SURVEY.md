# Fleet coordination: the state of the art

Surveyed 2026-11-11 for roadmap item 16 ([FLEET_PLAN.md](FLEET_PLAN.md)). This is short on purpose. Item 15's
survey ([ROUTE_PLANNING_SURVEY.md](../15-route-planning/ROUTE_PLANNING_SURVEY.md) and `route-planning/`) already covers how one aircraft
plans its route, and its `drone_practice.md` note covers UTM. This page covers the two new questions: **who goes**,
and **how our own aircraft are kept apart**.

## 1. Who goes: task allocation

The field calls this multi-robot task allocation (MRTA). There are three families.

| Family | How | Where it fits | Weakness |
| ------ | --- | ------------- | -------- |
| **Centralised optimisation** (Hungarian, MILP, VRP solvers) | One planner holds every cost and solves the assignment exactly or near it | One task per asset (Hungarian, exact and fast for tens); time windows and routes (MILP/VRP) | Needs one node with the whole picture; a MILP can be slow |
| **Market methods** (single-item auctions, sequential greedy auction SGA, reverse auctions) | Each robot bids its own cost to do a task; the best bid wins | Heterogeneous fleets where only each robot knows its own cost well | A plain auction is greedy, not optimal |
| **Consensus auctions** (CBBA and its variants) | Each robot builds a bundle of tasks by marginal gain, then robots agree on winners by exchanging bids over the network, with no auctioneer | Decentralised fleets with no coordinator and an unreliable network | Heavy messaging; the event-driven variant ED-CBBA cuts messages by up to 52% |

What matters for us:
- **CBBA lands where a central greedy auction does.** With costs whose marginal gain falls as a bundle grows (the
  normal case), CBBA converges to the same assignment as the centralised sequential greedy auction (SGA). Its value
  is doing that **without** a coordinator. Our teams are small (2 to 10), and every team already has a node that holds
  the whole picture: the operator's node, or the team's lead when it is cut off (item 10 step 6). So we can get CBBA's
  answer with one decider and much less traffic.
- **The bid is the asset's own planner.** Markets work well with mixed fleets because each robot prices the task with
  its own model. Ours can price a task with item 15's planner, which knows wind, terrain, threats, reserve and its own
  performance model. That is far better than distance, which is what the literature mostly uses and what `who_can`
  uses today.
- **Repair, don't restart.** When a task appears or an asset fails, current work (CBBA-PR, IRDS's reverse auction,
  event-triggered path bids, 2018–2026) re-auctions only what's affected and resets part of the old allocation. A full
  re-plan of every task makes the assignment jump about.
- **Failure as a market event.** IRDS (2026) treats an asset's failure as an event that puts its tasks back on the
  market without a central step. That is how a team cut off from its operator keeps working.

Sources:
- [CBBA overview](https://www.emergentmind.com/topics/consensus-based-bundle-algorithm-cbba)
- [Event-driven CBBA, Sao et al. 2025, arXiv 2509.06481](https://arxiv.org/html/2509.06481v1)
- [CBBA with partial replanning, Buckman, How, Choi (MIT)](https://dspace.mit.edu/handle/1721.1/137879)
- [IRDS reverse-auction reallocation, arXiv 2606.01970](https://arxiv.org/html/2606.01970)
- [Gossip-based auction for heterogeneous drone swarms](https://avesis.ankara.edu.tr/yayin/d6f11675-dd64-43aa-98a5-e07d7d6f9e56/a-gossip-based-auction-algorithm-for-decentralized-task-rescheduling-in-heterogeneous-drone-swarms)
- [Event-triggered path-based bids, Drones 10(684)](https://mdpi-res.com/d_attachment/drones/drones-10-00684/article_deploy/drones-10-00684.pdf)

## 2. Keeping our own aircraft apart

There are three layers, the same in civil and military aviation.

### Strategic: before flight, routes agreed in 4D

- **UTM / U-space (ASTM F3548-21).** Each operation publishes its **operational intent** as one or more 4D volumes
  (a space plus a time window), sized so the aircraft stays inside them 95% of the time
  (`OiMinConformance`). Two intents conflict when any volume of one meets a volume of the other in both space and
  time. The standard claims strategic deconfliction cuts mid-air collision probability by **two to three orders of
  magnitude**, with off-nominal events and participation as the key variables. **First come, first served:** a new
  intent must avoid the ones already accepted. Operators can file off-nominal volumes for contingencies. It does not
  cover tactical conflicts. NASA's tests deconflicted about 95% of operations strategically.
- **Conformance monitoring.** An aircraft outside its own intent is non-conforming. Its intent is widened or marked
  off-nominal so others can avoid it. That is how the strategic layer stays honest in flight.
- **Military procedural control.** Under an airspace control order (ACO, usually one per 24 h ATO day), airspace users
  are kept apart by **procedural measures** where positive control isn't available:
  - a **coordinating altitude** (rotary wing below, fixed wing above, with a buffer)
  - **restricted operations zones** (ROZ: a volume reserved for one mission, as an orbit or search area is)
  - **air corridors**, no-fly areas and HIDACZ

  The joint community has agreed these five as the standard set every airspace and fires system must recognise. The
  growing number of small UAS below the coordinating altitude is now named as a problem in its own right.

### Planning several routes together: multi-agent path finding

- **Prioritised planning** plans aircraft one at a time in priority order. Each treats the routes already planned as
  moving obstacles in space and time. It is fast and scales to fleets (the DTAPP-IICR preprint, 2026, reports up to
  1,000 UAVs), but isn't complete: an early route can block a later one. Conflicts left over are repaired by
  re-planning a few aircraft (large neighbourhood search over a conflict graph).
- **Conflict-based search (CBS/ECBS)** is optimal or bounded-suboptimal, but its cost grows fast with conflicts. Its
  common variants assume uniform agents and no time-varying no-fly zones, which our planner has.
- **Safe-interval planning (SIPP)** makes a single-agent search time-aware against others' trajectories. With mixed
  speeds (a 150 m/s jet and a 15 m/s quad), the safe intervals must be built from geometry, not reused from a
  reservation table. Our planner is already a time-dependent A* with exact time on every label, so another aircraft's
  route is just another moving volume, like a drifting storm cell (item 15 step 3.1).

### Tactical: in flight, seconds to minutes ahead

- **Detect and avoid (ACAS Xu / sXu, RTCA DO-365).** "Well clear" is a projected horizontal miss distance, a current
  height difference and a time to horizontal loss (modified tau). Thresholds grow with altitude (ACAS Xu's time
  thresholds run from 15 s low to 35 s high). Resolutions are vertical or horizontal manoeuvres, and between two
  equipped aircraft they are **coordinated** so they don't turn into each other.
- Between our own aircraft we have something better than sensors: **each one's intended route**, and its position at
  report rate. A closest-point-of-approach (CPA) check on the shared picture, 1–3 minutes ahead, with a resolution
  given to one of the pair, is what airline ATC's medium-term conflict detection does. Unknown traffic (tracks, ADS-B)
  needs real DAA and is out of scope here.

Sources:
- [ASTM F3548-21](https://store.astm.org/f3548-21.html)
- [NASA CMSA paper, SciTech 2025 (NTRS 20240015614)](https://ntrs.nasa.gov/api/citations/20240015614/downloads/20240015614_2025-Scitech_CMSA-final.pdf)
- [NASA TM 20250009400](https://ntrs.nasa.gov/api/citations/20250009400/downloads/NASA-TM-20250009400_final.pdf)
- [NASA UTM initial means of compliance (NTRS 20240003151)](https://ntrs.nasa.gov/api/citations/20240003151/downloads/20240003151_2024_TM_UTM_Initial_MOC_final.pdf)
- [USAF doctrine advisory: control below the coordinating altitude](https://www.doctrine.af.mil/Portals/61/documents/Doctrine_Advisory/Control%20Below%20the%20Coordinating%20Altitude%20Doctrine%20Advisory.pdf)
- [ALSSA: coordination measures](https://www.alssa.mil/News/Article/2989095/coordination-measures)
- [FM 3-52, airspace control](https://irp.fas.org/doddir/army/fm3-52.pdf)
- [NATO AJP-3.3.5, airspace control](https://assets.publishing.service.gov.uk/media/65eb0ff562ff489bab87b366/AJP_3_3_5_EdC_Airspace.pdf)
- [Multi-UAV preflight planning in shared and dynamic airspace (DTAPP-IICR), arXiv 2602.12055](https://arxiv.org/html/2602.12055v1)
- [Searching with consistent prioritisation for MAPF, Ma et al.](https://alphaxiv.org/abs/1812.06356)
- [NASA: well-clear definitions with separate vertical time thresholds (NTRS 20180001564)](https://ntrs.nasa.gov/api/citations/20180001564/downloads/20180001564.pdf)
- [NASA ACAS Xu / DAA studies (NTRS 20150000558)](https://ntrs.nasa.gov/api/citations/20150000558/downloads/20150000558.pdf)

## 3. What this means for us

1. **One decider per team, bids from each asset's own node.** We get CBBA's answer (the sequential greedy auction)
   without its traffic. The decider is the operator's node, or the team's lead when cut off. Each bid comes from the
   asset's own route planner. CBBA proper stays the upgrade for a fragmented mesh with no lead in reach.
2. **Hungarian for one task per asset, greedy bundles for more.** Both run in microseconds at our team sizes. The
   costly part is the bids (route plans), so bids get a fast mode and a budget.
3. **Strategic deconfliction as UTM does it, inside our planner.** Every live order's route is already on every node
   (`Task.route`, 4D points). Each becomes an intent volume: a tube round its points, widened by a conformance buffer
   that grows with time ahead. A new plan avoids accepted intents (first come, first served, with order priority on
   top). Orbits and searches reserve their area as a ROZ does. A coordinating altitude is an optional fleet setting.
4. **Prioritised planning with repair.** Two plans made at once on two nodes can't see each other. The route check
   (item 15 step 3.4) finds the conflict once both are published, and the lower priority one is re-planned by the
   forced re-plan (step 6.1). No new consensus protocol is needed.
5. **Tactical CPA between our own aircraft,** from positions and intended routes. A short-horizon resolution (level
   first, then hold, then a turn) is flown by the lower priority aircraft's node at once and logged.
6. **Repair, not restart, on failure.** An asset that can't finish puts its remaining work back to its team's decider.
