# Item 18 — Data held in the mesh: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

Every asset holds what it decides with before it needs it, and data moves round the mesh without starving the link,
with no centre. Plan: [MESH_DATA_PLAN.md](MESH_DATA_PLAN.md); strategy: [DATA_STRATEGY.md](DATA_STRATEGY.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Ready for the order: critical data along the route, the operator confirms when short | ✅ | 23508e2 |
| 2 | Transfers in pieces | | |
| 3 | Links by class, and the load over a wire | | |
| 4 | Holdings announced, the nearest holder asked | | |
| 5 | Two copies of critical data | | |
| 6 | No centre: a cut group keeps going | | |
| 7 | A build per role | | |

*Outlined 2026-11-13, after item 17; to be planned in full before it starts.* The user: the internet can be cut from
every node, and critical data (terrain first) must stay available; the mesh mixes drones, operator laptops and
tablets, and big storage and compute machines, and the dev PC holds only a slice (Morocco) because of its disk. Agreed
design in [MESH_DATA_PLAN.md](MESH_DATA_PLAN.md): data sorted by what happens when the internet is cut
(critical data pre-positioned, perishable data aged, the mesh's own never needing it); every node speaks the same
language (`c2-core`: protocol, sync, identity, objects) but each kind is its own build (edge, operator, store,
compute, by Cargo features; the drone build contains no store or gateways, measured); capabilities and holdings
announced; the nearest holder asked, transfers in pieces; two copies of critical data; readiness per node before an
operation; heavy work offloaded, never required. First step: the core and role builds.

*Planned in full 2026-11-14.* After the data strategy ([DATA_STRATEGY.md](DATA_STRATEGY.md)) and its two safety fixes
(item 17's and item 19's logs), the plan was reordered by risk with the user: 1 ready for the order (the gate),
2 transfers in pieces, 3 links by class and the load over a wire, 4 holdings announced and the nearest holder,
5 two copies of critical data, 6 a build per role. Compute offload and the in-flight updates per route went to Later.

*No centre added 2026-11-14.* The user: the mesh is peer to peer, like a nervous system with no single brain, and a
group of assets and operator nodes cut off from the rest must keep operating normally. Asked first whether operator
laptops should be kept from fetching weather (only stores touching the internet): wise for keys and consistency, but
"only stores" would be a centre, leaving a cut group's weather to age while a laptop has internet. Decided: stores
fetch first; standby laptops, given perishable rights only, fetch when no store is heard; drones never fetch. A store
process on each laptop was weighed and dropped: its key would sit on the same disk, so it protects nothing more.
Two gaps found in what is built: the lease goes to the lowest node id (a laptop could take weather from a store), and
terrain's `revision` is one maker's counter (two stores in a split would both make "r8"). New step 6 (leases by
rank, standbys, editions named by their upstream run and held as a union, the same name with different bytes an
alarm, "cut off since"); role builds become step 7. DATA_STRATEGY.md gains principle 9 and §4.10. Still the user's:
which laptops stand by.
Then decided the same day, on the no-centre principle: **every operator laptop stands by**, not a chosen few. Which
group gets cut off can't be foreseen, and a designated standby is a small centre; the cost (a weather-signing key on
each laptop) stays small with rights per source, perishable only, named makers and the disagreement alarm.
`--no-standby` opts a laptop out.

**Step 1 done 2026-11-14.** An order is checked, on its asset's own node and only against what that node holds,
for every critical source (`critical = true` in its file: terrain) along its route: the squares within 10 km of it
and round its end, held, named by the edition in force, not short for a failed check (`readiness.rs`). Short, it
is refused "Not ready: ALPHA-1 · Terrain heights 4 of 8 squares along the route (50%)", and the browser's notice
offers **Give anyway**, which only a person may use (never an agent, a rule or a team's lead; `--order-gate refuse`
stops it too). A given order says "Data short" on its route check until the data arrives, and its readiness lines
show in the inspector's On board as an *Order* line. The Assets table has a **Data** column (✓, %, !). Found on the
way: the planner flies through ground it doesn't hold (ISSUES.md), so withheld tiles aren't safe yet, which I had
told the user they were. Committed together with the other session's removal of every storage cap (the user's
request): assets hold their whole reach with no MB limit, and `sim:ready` was reworked for it. Details and checks
in the plan's *As built*.
