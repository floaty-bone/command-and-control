# Item 18 — Data held in the mesh: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

*Outlined 2026-11-13, after item 17; to be planned in full before it starts.* The user: the internet can be cut from
every node, and critical data (terrain first) must stay available; the mesh mixes drones, operator laptops and
tablets, and big storage and compute machines, and the dev PC holds only a slice (Morocco) because of its disk. Agreed
design in [MESH_DATA_PLAN.md](MESH_DATA_PLAN.md): data sorted by what happens when the internet is cut
(critical data pre-positioned, perishable data aged, the mesh's own never needing it); every node speaks the same
language (`c2-core`: protocol, sync, identity, objects) but each kind is its own build (edge, operator, store,
compute, by Cargo features; the drone build contains no store or gateways, measured); capabilities and holdings
announced; the nearest holder asked, transfers in pieces; two copies of critical data; readiness per node before an
operation; heavy work offloaded, never required. First step: the core and role builds.
