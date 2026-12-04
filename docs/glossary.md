# Glossary

| Term | Meaning |
| --- | --- |
| **Node** | One running `c2-node`: holds the picture it needs, serves its clients, and talks to its peers. Every computer in the system runs one |
| **Role** | What a node is, as its certificate says: **asset** (on a vehicle), **operator** (a laptop), **gateway** (bridges, history, fetching). A **store** holds critical data for the mesh (`--store`, `--terrain-store`) |
| **Edge build** | The smaller node build for vehicles (`--features edge`): no fetchers, bridges or history |
| **Mesh** | The nodes and the Zenoh links between them; peer to peer, mutually authenticated, configured rather than discovered |
| **Group** | The set of nodes that share one CA and one picture (`--group`) |
| **Client** | Anything using a node's API: the console (operator), the agent, a workload |
| **Workload** | A client that publishes entities or executes tasks: the simulator, a vehicle's software, a sensor |
| **Entity** | A thing in the picture, made of components (location, health, identity…). Owned by the node that publishes it |
| **Asset** | One of our own vehicles or sensors |
| **Track** | Something observed that isn't ours: an aircraft, a vehicle, a person, with a disposition (friendly, unknown, hostile…) |
| **Signal** | A detected emission located by bearings, with its uncertainty |
| **Point** | A point of interest marked for attention |
| **Zone** | An area with limits in height and time: **keep-out**, **keep-in**, **watch** (alerts on entry), **loiter** |
| **Override** | A correction to an entity by someone other than its owner (a classification, a merge); carries who and when and survives the owner's republish |
| **Task / order** | A command to an asset (Move to, Orbit, Search, Investigate, Hold, Return to base). Signed, acknowledged, expiring, never merged |
| **Pending / Not delivered** | An order held for an asset that can't be heard; delivered when it is, or failed at its deadline |
| **Rule** | An automatic response, such as "send an asset to investigate anything airborne entering this zone" |
| **Team** | Assets ordered as one; the order is split between members |
| **Agent** | An optional process beside a node (`c2-agent`) that answers questions and carries out outcomes in plain words, within the authority its model's card grants |
| **Card** | A model's qualification for the agent's slot, from `sim:qualify`: what it may do on its own |
| **Flight controller / MCU** | The vehicle's microcontroller running our firmware. Takes validated setpoints and a heartbeat; flies its contingency alone |
| **SITL** | Software in the loop: the firmware built for the PC (`mcu-sitl-<vehicle>`), flying a simulated airframe |
| **Contingency** | What the flight controller does on its own when its node goes quiet: loiter, return, land |
| **Reach / diverts** | Where an asset can get to and back from, and the landing sites it could divert to, ranked |
| **Tier** | How a data source ages: static, cycled, updated, event, perishable |
| **Edition** | A version of a critical source (terrain), signed by a node with the `data` right, verified by every holder |
| **Holder** | A node that holds an edition's data; the nearest is asked first |
| **Link class** | cable, cellular, radio or satcom; decides the bandwidth budget and whether bulk data may move |
| **HLC** | Hybrid logical clock: physical time plus a counter plus the node ID, ordering updates across nodes without trusting wall clocks |
| **CoT** | Cursor-on-Target, the XML protocol TAK clients speak |
| **HAE / MSL** | Height above the WGS-84 ellipsoid / above mean sea level (via the EGM96 or EGM2008 geoid) |
| **GLO-30** | Copernicus' 30 m global digital elevation model, the system's terrain |
