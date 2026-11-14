# Data strategy: every layer, its whole life

*Brainstormed 2026-11-14 with the user, before item 18 is planned in full.* The question: how should all the data a
mission depends on, from terrain (critical, static) to weather (perishable), be selected, brought in, trusted, moved,
held, used, updated and destroyed, knowing that a delta wing flying low lives or dies by terrain and obstacles, that
the internet can be cut from every node, and that we own none of the upstream sources. This is a strategy, not a
plan: it decides the principles and lists what each later step must do. The tiers themselves are item 19's
([CRITICAL_DATA_PLAN.md](../19-critical-data/CRITICAL_DATA_PLAN.md)); this page builds on them.

---

## 1. The principles

1. **The internet is a supply line, never a runtime dependency.** Every dataset is brought in deliberately, once per
   release, and from then on we own the copy. No node ever needs an outside server to stay safe.
2. **Unknown is never safe.** A missing tile, a refused edition, data out of date or a square never loaded is
   *unknown*, and the planner treats unknown ground as no-go. Nothing ever defaults to zero, sea, clear or calm.
3. **Criticality decides the rules, not the tier.** The tier says how data changes; its criticality says how hard it
   is protected. Terrain and obstacles are critical: signed by two, cross-checked, checked at every order. A radar picture is
   essential. Place names are routine.
4. **Big and slow goes before launch, over a wire. Small and fast goes over the radio. In the moment, the drone's
   own sensors win.** Nothing that keeps a drone safe depends on what arrives in flight.
5. **Send the decision, not the dataset.** In flight, the node with the good link works out what changed *for that
   drone* (a hazard on its route, the wind along its corridor) and sends only that.
6. **A drone holds everything an operator would decide with, for its area.** Our assets are built to be fully
   autonomous where links are jammed: they carry out complex tasks and make complex decisions with no operator
   connection (the user, 2026-11-14). So a drone holds not only what it flies with but everything an operator would
   look at for that area: buildings, cities, place names, roads, imagery. An onboard model may decide from a
   satellite image. The world stays on the stores, the theatre on laptops, the drone's area on the drone. The cap is
   its disk, not its role; capture is answered by encryption, not by holding less.
7. **Every decision records the data it was made on**, so an incident can be replayed with exactly what the drone
   knew.
8. **Data is kept as published** (item 17's rule). Its uncertainty travels beside it and the planner *uses* it; the
   data itself is never edited.
9. **No centre.** The mesh is peer to peer, like a nervous system spread through the body rather than one brain
   (the user, 2026-11-14: "the decentralized nature should not be compromised"). Any group of assets and operator
   nodes cut off from the rest (stores, gateways, other sites) keeps operating normally on what it holds. A store, a
   fetcher or a signer is a **role a node takes up**, never a place the rest depend on. "Stores first" is a
   preference; "only stores" is allowed only where a cut group can do without it (§4.10).

## 2. Criticality

Taken from aviation's data-integrity classes (ICAO Annex 15; DO-200B / ED-76B, the standard for processing
aeronautical data, which ties how much assurance a data process needs to how bad a wrong value would be).

| Class | A wrong value could | Layers | What it requires |
| ----- | ------------------- | ------ | ---------------- |
| **Critical** | Fly a drone into the ground or a wire | Terrain, geoid grids, obstacles and wires, vehicle performance models, airspace a drone must not enter | Signed edition, two signers, cross-checked against a second source at intake, held whole over reach before launch (a gate), re-hashed while held, recallable |
| **Essential** | Send a drone into a hazard or past its fuel | Forecast models, hazards (SIGMET, storm cells, icing, turbulence, lightning), temporary obstacles, landing sites | Signed by a node with the right for that source, aged, its age in the plan's margins |
| **Decision** | Mislead a drone's own judgement (a wrong place name, a building missing, an old image) | Basemap, place names, roads, buildings, imagery | Signed edition (an onboard agent decides with it, so a forged label is an attack on its decisions), its age stated, held over the drone's area before launch |

There is no display-only class: whatever a drone holds, its onboard intelligence may decide with, so everything held
on board is signed. A layer can move up a class (buildings become critical the day drones fly between them), never
down without the user.

## 3. Every layer

The **operator question** is the one rule from DATA_SOURCES_PLAN: no layer is held unless a drone or its operator
acts on it.

### Critical, static and slow

| Layer | Operator question | Primary source | Cross-check at intake | Size | Notes |
| ----- | ----------------- | -------------- | --------------------- | ---- | ----- |
| **Terrain heights** | Can I clear the ground, and climb or turn away in time? | Copernicus GLO-30 (surface model: treetops and roofs included) | A second, independent model: SRTM, ALOS AW3D30; national lidar where it exists (USGS 3DEP, IGN) | World ~2.3 TB with masks; a 250 km reach ~1–2 GB | Release pinned (2021 / 2022 / 2023_1 / 2024_1 differ). Some tiles were withheld until 2023 (Armenia, Azerbaijan, Moldova): a missing file is never sea. Accuracy ~2 m over bare ground, ~13 m high under dense canopy (safe side) |
| **Geoid grids** (EGM96, EGM2008) | Converting GPS height to height above the ground | NGA via GeographicLib | Published checksums | 467 MB + 2 MB | Already critical in practice: a wrong grid shifts every clearance |
| **Water and coastline** | Is this ditchable, is it sea? | GLO-30's water body mask | OSM coastline | Small | From the mask, not from a missing tile |
| **Point obstacles** (masts, towers, chimneys, turbines, cranes on record) | What sticks up that 30 m posts don't see? | National publications (AIP ENR 5.4, eTOD Area 1: all obstacles over 100 m civil, 60 m military), FAA DOF in the US | OSM `man_made=mast/tower`, `power=tower`, `generator:source=wind`; Microsoft's Global Renewables Watch (~375,000 turbines) | MB per theatre | Each obstacle keeps its source and its stated accuracy. Two sources agreeing raise confidence, never one hiding the other |
| **Wires** | Is there a cable across this valley? | National publications where they exist; OSM `power=line` | Lines inferred between known towers (towers are mapped far better than spans) | MB per theatre | The weakest layer anywhere: the FAA's own file stores a span as one point with no direction. Coverage per region is stated, and a region with none is flown as unknown below the height of the tallest likely tower |
| **Vehicle performance models** | Can this aircraft climb, turn, carry this? | Ours | Flight test | KB | Critical like a navigation database: a wrong climb rate is a wrong clearance |
| **Airspace and no-fly** | Where may it not go? | National publications, 28-day cycle (cycled tier) | — | MB | Next cycle held beside the current |

### Essential, changing

| Layer | Operator question | Source | Size | Notes |
| ----- | ----------------- | ------ | ---- | ----- |
| **Forecast models** (GFS, ECMWF, HRRR, WAFS) | Wind, icing, turbulence, cloud ahead | As today | 3–23 MB a run over a reach | Full run before launch; changes along the route in flight |
| **Hazards** (SIGMET, G-AIRMET, storm cells, lightning, volcanic ash) | Is there something on my route? | As today | KB, as shapes | Radio, high priority |
| **Temporary obstacles and notices** (cranes, closures) | What changed this week? | NOTAMs where they reach | KB | Event tier: each item to its own end |
| **Observations** (METAR, radar, satellite) | What is it actually doing? | As today | KB–MB | To drones only as hazard shapes, never as pictures |
| **Landing sites** | Where can it come down? | The operator (mesh-made) | KB | Not airports |

### Made by our own aircraft

The mesh becomes a source in its own right. With the internet cut these are the only fresh data there is.

| Layer | From | Use |
| ----- | ---- | --- |
| **Measured wind and temperature** | Every drone: GPS ground speed against airspeed or attitude, a few bytes a minute | Now-and-here weather; corrects the forecast along routes (as airliners' reports do for the models) |
| **Terrain disagreements** | The altimeter against held terrain, beyond GLO-30's own stated error | Flags a square for a person to look at. Never edits it |
| **Obstacles seen** | The helicopter's optics; an operator's mark | A new obstacle in the event tier, marked *seen*, until a published edition carries it |

### Decision: what an operator would look at

Held on every drone for its area, because the drone decides as an operator would.

| Layer | Operator question | Source | Size over a drone's area (rough) | Notes |
| ----- | ----------------- | ------ | -------------------------------- | ----- |
| **Basemap** (roads, rivers, land use, place names) | Where is what, what is it called? | OpenMapTiles schema from OSM, one archive per region | Hundreds of MB per country | Same tiles the operator's map shows, so drone and operator mean the same place by the same name |
| **Buildings** with heights | What is built here, how tall, how dense? | Overture; GlobalBuildingAtlas (~2.75 billion footprints, 3 m height raster); Google Open Buildings 2.5D (Global South) | GB per theatre | Heights also feed clearance in towns |
| **Imagery** | What does it actually look like? | The best free (decided below): Copernicus Sentinel-2 quarterly cloudless mosaics (10 m, world) as the base; single Sentinel-2 scenes (5-day revisit) where the drone acts, for what is there now; open national orthophotos where a country publishes them (US NAIP ~0.6 m, France IGN 20 cm). Paid sharper imagery later (FUTURE.md) | Full resolution along the corridor, targets and landing sites (~2 GB for a 20 × 500 km corridor at ~1 m); coarser across the rest of the reach (~10 GB at ~2.4 m over a 250 km reach) | The source's licence must allow holding it offline; many web map services' terms don't. Age stated: an image is a picture of the past |

Imagery is the one layer too big to hold at full resolution everywhere a drone can reach. Resolution follows where
the drone will act; terrain is never coarsened (item 17's rule).

## 4. The lifecycle

Every layer goes through the same nine stages; the class decides how strict each one is.

```
 select ─► bring in ─► sign ─► move ─► hold ─► use ─► update ─► age ─► retire / destroy
 (once)    (per release, on a store)     (store → laptop → drone)        (on every node)
```

### 4.1 Select

A source is taken only after it is written down: who publishes it, its licence, its coverage (and where it has
none), its stated accuracy, how releases are named, and the operator question. Coverage gaps are part of the
source: "wires: Morocco from OSM only, transmission lines, no distribution lines".

### 4.2 Bring in (intake, on a store node)

1. **Fetch the release into quarantine.** Nothing fetched is used until it passes intake.
2. **Check it against what we expected.** A signed list we keep of every tile or file per release and its hash. A
   file that is missing, extra or changed without a new release is an alarm, not data. This is what makes the
   upstream's own mistakes, renames and tampering visible.
3. **Compare against a second source** (critical layers). Differences beyond both sources' stated error go to a
   person with a picture of where.
4. **Convert** (only the datum, as today) and record exactly what came in: publisher files and their hashes.
5. **Only then** is it offered for signing.

Intake runs where it is safest: decoding the publishers' formats (TIFF, GRIB, XML) happens on a store, ideally
sandboxed, or, for perishable sources only, on a standby operator laptop when no store is heard (§4.10), sandboxed
the same way. Drones only ever receive our own format; no third-party parser runs on board, and drones never fetch
from outside (their satellite and cellular links carry only our own encrypted traffic, §4.4).

### 4.3 Sign

Modelled on The Update Framework (TUF, the scheme software updaters and Uptane vehicles use against stolen keys,
rollback and freeze):

| Role | Key held | Signs | Why |
| ---- | -------- | ----- | --- |
| **Root** | Offline, in hardware, several keys, a threshold (2 of 3) | Which keys may sign which source | A stolen online key can be revoked without trusting it |
| **Source signer**, per source | On each intake store; for **perishable** sources also on the standby operator laptops (§4.10) | Editions of *its* source only | Rights per source: `data/terrain`, `data/wx-gfs` (built 2026-11-14); `data` alone still covers every source. A standby never gets a critical source's right |
| **Second signer** for critical sources | A person, after intake's checks | The same edition | Two-person rule for anything that can put a drone into the ground |
| **Freshness** | Every node that fetches the source, short expiry | "The newest edition of X I have seen is GFS 12Z" | A node fed old data on purpose (a freeze) sees the statement expire, instead of believing old weather is current |

Rules:
- **Named by what it is made from, not by a counter.** An edition is named by the upstream release or run it was
  made from ("GLO-30 2024_1", "GFS 2026-11-14 12Z") and each part by its hash. Two makers in a split mesh, neither
  hearing the other, make the same edition with the same bytes, so they agree without talking and nothing needs a
  central counter. Today's terrain `revision` (the same version grown by squares) becomes a union: sheets of one
  version from any maker with the right are held together, since the same square has the same hash whoever fetched
  it. **The same name with different bytes is an alarm**, not a newer edition: one maker is wrong or forged (and two
  agreeing makers are the cheapest cross-check there is).
- Only upstream time goes forward: a later release or run replaces an earlier one, never the reverse (no rollback).
- Every edition says when it takes effect and when it ends.
- Perishable data is signed too: a forged "all clear" over the radio is the cheapest attack there is.
- Every edition names its maker, so anything forged leads to one certificate to revoke and everything it signed to
  recall.

### 4.4 Move

Two paths, never mixed:

| Path | When | Carries | Over |
| ---- | ---- | ------- | ---- |
| **Load** | Before deployment and before each launch | Everything the role holds, at full precision | Cable, LAN or Wi-Fi at the ground station; a `.c2data` file as backup |
| **Trickle** | In flight | Changes only, worked out for each drone by the node with the good link | The radio, under a budget |

**Down the chain like a cache:** internet → store → laptop → drone. A node asks the nearest holder by link quality,
whoever that is: a store, a laptop, another drone. Stores fetch from the internet by preference; a standby laptop
fetches perishable sources only while no store is heard (§4.10); drones never do.

**The links' budget.** Real links range from a few kbps (satcom messages, long-range radios) to Mbps (short-range
mesh radios). Each link gets a class and a budget per hour for data, and the trickle scales down with it:

| Priority | What | Satcom | Long range | Short range |
| -------- | ---- | ------ | ---------- | ----------- |
| 0 | Commands, recalls of bad data | ✓ | ✓ | ✓ |
| 1 | Hazards touching a live route or reach | ✓ | ✓ | ✓ |
| 2 | Tracks, telemetry | some | ✓ | ✓ |
| 3 | Own measurements up | some | ✓ | ✓ |
| 4 | Wind along the corridor when it differs by more than a threshold | — | ✓ | ✓ |
| 5 | Changed obstacles, new airspace cycle | — | ✓ | ✓ |
| 6 | Bulk (terrain squares, model runs) | — | — | only if idle; normally load path |

**A drone has a set of links, not one.** Each link has its own class and budget, and each priority goes over the best
link that is up:

| Link | Range | Bandwidth | Owned by | Use |
| ---- | ----- | --------- | -------- | --- |
| Line-of-sight radio (point-to-point, mesh radios) | To the horizon, ~10–150 km by height and power | kbps to tens of Mbps | Us | The main link; the helicopter's video at its fast end |
| Relay through other aircraft (the mesh) | Beyond the horizon, hop by hop | As each hop allows | Us | A helicopter or delta wing relaying for drones further out |
| Satellite, low orbit | Global | Mbps | A company | Delta wing beyond the horizon, if the terminal fits |
| Satellite, Iridium | Global | Tens to hundreds of kbps; short messages | A company | Small, global, slow fallback: hazards and commands |
| Cellular | Near towers, low | Mbps | A carrier | Opportunistic only |
| Fibre-optic tether | 10–20+ km of spool | Very high | Us | Quadcopter: cannot be jammed |
| Laser | Line of sight, pointed | Very high | Us | Emerging |
| None | — | — | — | A normal state: everything that keeps a drone safe and lets it decide is on board |

Satellite and cellular are someone else's network, like an outside data API: they can be cut, throttled or switched
off for a region, they show where the drone is, and the traffic leaves our mesh. They carry only encrypted traffic
between our own nodes, and nothing a drone needs depends on them. The load path is not only at first launch: the delta
wing refuels and reloads on its own, and every stop is a load over a wire.

On a shared channel, what several drones need is sent once and heard by all. Big objects go in resumable pieces
(the 5 s object timeout in ISSUES.md). Where nodes reach each other only now and then, data is stored and forwarded
by whoever passes (the idea behind delay-tolerant networking, RFC 9171), not dropped.

### 4.5 Hold

**By role:**

| Node | Holds | Rationale |
| ---- | ----- | --------- |
| **Store** | The world for critical layers, every edition ever signed; the theatre for the rest | 2.3 TB of terrain is one disk. At least two stores, at different sites, one offline |
| **Operator laptop** | The theatre, every layer | Plans without the store; serves its drones and browser; a whole copy for a group cut off from the stores. A standby also fetches perishable sources when no store is heard (§4.10) |
| **Delta wing** (turbojet, 20 kg cargo, long reach, low level, returns) | Every layer over its mission corridor, full reach, return and landing sites | Decides alone anywhere it can fly |
| **Helicopter** (ISR) | Every layer over its area and reach | Also a source: obstacles seen |
| **Quadcopter** (cheap, often one-way) | Every layer over its route and what it can reach from it | Autonomous like the others; its smaller reach and disk make its area smaller, not its layers fewer |

**On board:** pinned for reach (as today), re-hashed on a schedule (as today), budgets per layer so weather can never
push out terrain, **encrypted at rest** with a key delivered at load and kept in memory.

**Capture.** Wipe on tamper or on landing outside a known site, never on loss of link: a drone with a lost link
needs its terrain to fly home. A drone holding every layer gives more away if captured, so encryption at rest is not
optional. What it holds reveals where it was going, so a drone may hold a wider area than its mission on purpose.

### 4.6 Use

- Readers take only what a held, in-effect edition names (as today).
- **Unknown is no-go** (principle 2): no tile, no edition, or out of date.
- **Uncertainty is used, not applied:** the planner adds GLO-30's per-post error (`elev_err`) to the clearance,
  treats filled posts as suspect, and sizes its terrain look-ahead to the aircraft's escape manoeuvre (turn radius
  and climb gradient at its speed), not a fixed radius.
- **Age widens margins:** an old forecast means a bigger wind and hazard margin, not only an alert.
- **Sensors win in the moment:** the altimeter over terrain, measured wind over the model. Stored data plans ahead;
  sensors guard what is in front. Held terrain also lets the drone navigate by matching its altimeter against the
  ground when GPS is jammed or spoofed.
- **Every route records its data** (`Route.data_used`, as today), extended to obstacles and airspace editions.

### 4.7 Update

| Class | How a new release arrives |
| ----- | ------------------------- |
| Static / cycled | Loaded beside the current, takes effect at its time, everywhere the same. Never swapped mid-flight unless it is a recall |
| Updated | New snapshot as an edition; deltas only over the radio |
| Event | Each item as it is issued |
| Perishable | New run before launch; per-route changes in flight |

**Recall.** If an edition is found wrong while in use (a tile poisoned, a wire missing), a signed *do not use* goes
out at priority 0 and every node falls back to the edition before, or treats the area as unknown. Recall is the one
update that may change critical data mid-flight.

### 4.8 Age

As item 19 built it: static never ages; cycled to its end; updated to `stale_after`; events to their own end;
perishable to `max_age`, then *old*, still used, with its age in the margins. New here: a missing freshness statement
(4.3) is shown, so a frozen node knows it is frozen.

### 4.9 Retire and destroy

- Superseded editions are unpinned on drones and laptops; **stores keep every edition forever**, so any past route
  can be replayed on exactly its data.
- After each mission the ground station wipes the drone's mission data and reloads for the next.
- Decommissioned hardware is wiped with its keys.

### 4.10 A group cut off: no centre

The test for every design: **a group of assets and operator nodes cut off from every store and gateway, with or
without internet, keeps operating normally.** What each stage does there:

| Stage | In a cut group | Why it holds |
| ----- | -------------- | ------------ |
| Hold, use | As before: every node holds its reach, the laptop the theatre | Held before it was needed (§4.5) |
| Move | Drones load from the laptop or from each other; the nearest holder is whoever is in the group | No holder is special |
| Bring in, sign: critical | Nothing new; held editions stay in force to their end | Static and cycled data doesn't need the internet within an operation; a new release can wait for the stores. Two signers and a cross-check can't be had in a hurry, so a cut group never makes critical data |
| Bring in, sign: perishable | A **standby** laptop in the group with internet takes the source's lease and fetches, decodes and signs it | Weather is the data a cut group loses first; it must not age while the internet is there |
| Freshness | The standby states it; with no fetcher at all, the statement expires and reads *cut off from newer data since 14:20*, held data still used, its age widening margins | Expiry means "nobody has seen newer", which is the truth, not "bad data" |
| Own measurements | Drones' measured wind and temperature shared within the group | The only fresh data there is with no internet (§3) |
| Readiness, orders | Judged from what the asset's own node holds, never from whether a store is up | The order gate (item 18 step 1) asks the asset, not a centre |
| Copies | Counted from the holders the group hears: "1 copy here (ops-2)" | What matters is what is reachable now |
| Heal | Both halves' editions of the same name are the same bytes and simply merge; a later run replaces an earlier one; the store takes the lease back | Named by what it is made from (§4.3), leases by rank |

**Standbys: every operator laptop, by default.** An operator node stands by for the **perishable** sources (forecast
models, radar, lightning, hazards): its certificate carries their rights, never a critical one's, and it holds no
lease while a store's lease is heard. Leases go by **fetch rank** (stores first, operator laptops after), not by node
id, and a store coming back takes the lease at its next pass. So a laptop fetches only when it is the best fetcher
its part of the mesh can hear, and among many laptops one fetches at a time. `--no-standby` takes a laptop out (one
that must never touch the internet).

**Why every laptop, not a chosen few** (decided 2026-11-14, on this page's principle 9). Which group gets cut off
can't be foreseen, and a designated standby is a small centre: cut the group that lacks it and its weather ages while
another laptop sits on the internet. Every laptop needs no choosing and no setup. The cost, a weather-signing key on
every operator machine, stays small: the right is per source and perishable only, every edition names its maker (one
certificate to revoke, its editions to recall), and two makers disagreeing is an alarm. A separate store process on
each laptop protects nothing more: its key sits on the same disk, so the machine is the boundary, not the process.

**What a cut group can't do alone** (and so needs later work, under its own item): revoke a captured node's
certificate (the root is offline, by design), or issue new rights. A group could stop trusting a peer for itself and
report it on heal; that belongs to *Trusting what nodes say*.

## 5. What can go wrong

| Event | What happens |
| ----- | ------------ |
| Upstream disappears or changes licence | Nothing in flight changes. We own the copy; the source page says what replaces it |
| Upstream poisoned | Caught at intake by the expected list or the second source |
| A source key stolen | It can sign only its source; root revokes it; recall what it signed |
| A drone captured | It holds only its mission, encrypted; it can't sign anything; its certificate is revoked |
| The store lost | The second store and the laptops still hold the theatre |
| Internet cut everywhere | Static and cycled: held. Perishable: aged, with own measurements taking over |
| A group cut off from every store, internet still up on a laptop | A standby laptop fetches the perishable sources; everything else is held (§4.10) |
| A group cut off from every store and the internet | Operates on what it holds; freshness reads "cut off since"; own measurements shared in the group |
| A mesh split and healed | Editions of the same name are the same bytes and merge; the same name with different bytes is an alarm; the store takes the lease back |
| A standby laptop stolen | It can sign only perishable sources; its signatures name it; revoke it and recall what it signed |
| Radio jammed | Every drone already holds what keeps it safe |
| Data found wrong mid-operation | Recall at priority 0 |
| Old data replayed on purpose | Revisions only go up; freshness statements expire |

## 6. Where we are against this

**Already built (items 13–19):** tiers; signed editions for terrain; checked on arrival and while held; editions over
time; ageing; `.c2data` files; `--no-internet`; pinning for reach; `Route.data_used`.

**Wrong today (ISSUES.md):**

- A missing GLO-30 tile is read as sea at 0 m and signed as such.
- Weather and every source other than terrain are taken without a signed edition.

**Missing, roughly in order of risk:**

1. Unknown as no-go in the planner; fix missing tiles.
2. Rights per source; perishable data signed.
3. Obstacles and wires (their own item).
4. The order gate and the load path (item 18 steps 1 and 3).
5. Intake: quarantine, the expected list, the second source, two stores.
6. The trickle: per-route changes, hazard shapes, budgets by link class, own measurements up.
7. Root offline with a threshold, a second signer, freshness, recall.
8. Encryption at rest and wipe rules.
9. The planner using `elev_err`, age margins and escape-manoeuvre look-ahead.
10. No centre (§4.10): leases by fetch rank (today the lowest node id wins, so a laptop with a lower id would take
    weather from a store); standby laptops with perishable rights; editions named by what they are made from, terrain
    revisions as a union (today a counter: two stores in a split would both make "r8"); the same name with different
    bytes an alarm; freshness reading "cut off since". Item 18 step 6.

## 7. The user's to decide

- The second terrain source for cross-checks (SRTM and ALOS are free; national lidar where it exists).
- Whether a second person must sign critical editions, or one person plus intake's automatic checks.
- The wipe rule on capture, and how much wider than its mission a drone holds.
- The real radios (link classes and their budgets).
- Whether buildings become critical (drones flying between them).

## Decided

- No centre (the user, 2026-11-14): a group of assets and operator nodes cut off from the rest keeps operating
  normally. Roles are taken up by nodes, never fixed sites; stores fetch first, every operator laptop stands by for
  the perishable sources and fetches when no store is heard, drones never fetch (§4.10).
- The gate is the order, not the launch, and it warns: the operator confirms an order whose asset lacks its data; an
  order no operator can confirm waits for it (the user, 2026-11-14; item 18 step 1).


- Imagery: the best that is free, held offline (the user, 2026-11-14): Sentinel-2 quarterly cloudless mosaics from
  the Copernicus Data Space as the base, recent Sentinel-2 scenes where a drone acts, open national orthophotos where
  they exist. Not EOX's Sentinel-2 cloudless: its 2018-on years are non-commercial only. Each source's licence is
  confirmed at selection (4.1) before it is held. Paid imagery is in FUTURE.md.

- Drones hold every layer an operator would decide with over their area, imagery included: they are built to decide
  alone where links are jammed (the user, 2026-11-14).

## Sources

- [ED-76B / DO-200B: standards for processing aeronautical data](https://www.eurocae.net/product/ed-76b-standards-for-processing-aeronautical-data/), [FAA AC 20-153B](https://www.faa.gov/documentLibrary/media/Advisory_Circular/AC_20-153B.pdf), [Australian Defence on data assurance levels](https://dasa.defence.gov.au/sites/default/files/minisite/static/306fb8b7-da29-4b36-9d0f-bc47c3b802bf/pgp/dasdrm/s5_ch3.htm)
- [eTOD (SKYbrary)](https://skybrary.aero/index.php/Electronic_Terrain_and_Obstacle_Data_(eTOD)), [ICAO TOD workshop 2024](https://www.icao.int/MID/Documents/2024/TOD%20Workshop%20and%20AIM%20SG10/TOD%20Presentation.pdf)
- [The Update Framework: security](https://theupdateframework.io/security/), [specification](https://theupdateframework.io/specification), [Uptane](https://events19.linuxfoundation.org/wp-content/uploads/2018/07/Uptane-2019-Summer-AGL-event.pdf)
- [RFC 9171, Bundle Protocol 7](https://www.rfc-editor.org/rfc/rfc9171.html)
- [Copernicus DEM on AWS](https://registry.opendata.aws/copernicus-dem/), [COP-DEM releases](https://dataspace.copernicus.eu/explore-data/data-collections/copernicus-contributing-missions/collections-description/COP-DEM), [ASF on missing GLO-30 coverage](https://hyp3-docs.asf.alaska.edu/dems/), [FABDEM / GLO-30 forest error](https://meetingorganizer.copernicus.org/EGU22/EGU22-8994.html)
- [FAA obstacle data FAQ](https://www.faa.gov/air_traffic/flight_info/aeronav/obst_data/odtfaqs), [Garmin WireAware coverage](https://www8.garmin.com/manuals/webhelp/GUID-1FA95EDE-BA0A-4000-B109-7E73945389F7/EN-US/GUID-E7628AAC-F35B-461E-A071-65BC479B0CD8.html), [FLARM obstacle sources](https://flarm.com/en/general-aviation/obstacle-warning-system), [power lines inferred from towers](https://deepblue.lib.umich.edu/handle/2027.42/178065), [global wind turbine inventories](https://essd.copernicus.org/preprints/essd-2025-512/)
- [Overture buildings](https://docs.overturemaps.org/guides/buildings), [GlobalBuildingAtlas](https://un-spider.org/news-and-events/news/globalbuildingatlas-open-global-3d-buildings-data-digital-twins-and-disaster), [Open Buildings 2.5D](https://research.google/blog/open-buildings-25d-temporal-dataset-tracks-building-changes-across-the-global-south/)
- [Wind from drones in a network (TU Delft)](https://repository.tudelft.nl/record/uuid:f184f81c-f691-4064-aea5-e844f8d2ea86), [wind estimation with onboard sensors](https://arxiv.org/html/2512.10428v1)
- [UAS data links survey](https://arxiv.org/pdf/1912.13379), [Iridium Certus for UAS](https://www.skytrac.ca/?p=1600)
- [Protecting data on captured drones](https://www.mrcy.com/resourcehub/white-paper/protecting-drones-in-the-event-of-compromise-or-capture), [attritable UAS data](https://www.militaryaerospace.com/uncrewed/article/55414164/attribable-uas-the-global-data-security-blind-spot)

## Related

[MESH_DATA_PLAN.md](./MESH_DATA_PLAN.md) (item 18, which this feeds), [CRITICAL_DATA_PLAN.md](../19-critical-data/CRITICAL_DATA_PLAN.md)
(the tiers), [TERRAIN_PLAN.md](../17-terrain/TERRAIN_PLAN.md), [DATA_SOURCES.md](../../architecture/DATA_SOURCES.md)
(the system as built).
