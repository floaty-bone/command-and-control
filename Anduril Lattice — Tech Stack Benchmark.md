# Anduril Lattice — Tech Stack Benchmark


## Executive summary

Lattice runs a Go and Rust backend that speaks gRPC/Protobuf over a purpose-built gossip mesh, the Distributed Service Bus (DSB). Its operator apps are React/TypeScript on Mapbox, Cesium and custom WebGL, packaged with Nix and shipped on Kubernetes from AWS GovCloud down to air-gapped edge nodes.

**Backend verdict: best in class for contested networks.** The DSB is a more specialised tactical-network layer than anything visible in peer stacks. It combines HyParView/Plumtree gossip, OSPF-style link-state routing, priority QoS, ECDSA packet signing and a transparent gRPC proxy. Protobuf cuts payloads 30–50% versus JSON; 50 drones at 10 Hz need about 1.3 Mbps over gRPC versus about 2 Mbps over REST.

**Frontend verdict: mainstream core, strong at the edges.** React + TypeScript is the same choice Palantir and Helsing made. Lattice differentiates on real-time geospatial rendering (hundreds of assets, sensor cones and overlays) and on client breadth: web, ATAK plugins, Unreal-based simulation and the EagleEye mixed-reality headset.

|  | Top strengths | Top risks |
| --- | --- | --- |
| Backend | Schema-first API with gRPC bindings for 16 languages; memory-safe Rust in the comms core; Nix reproducibility for air-gapped delivery | Seven production languages; gRPC SDKs ship no retry layer; the mesh is proprietary, so third parties depend on Anduril's SDK |
| Frontend | Proven geospatial stack (Mapbox + Cesium + Three.js/R3F); REST SDK on npm; agent-ready docs (llms.txt, coding-agent skills) | Mapbox GL JS v2+ is proprietary and token-bound, a problem offline if used; browsers lack native gRPC, so web apps fall back to REST polling or gRPC-web |

## How this was built

Anduril does not publish its internal architecture, so the stack is reconstructed from three public sources and every claim carries a confidence label.

- **Official developer docs** (developer.anduril.com) and SDK packages on GitHub, npm, PyPI, Maven and crates.io. These describe the public API surface and say outright that Lattice uses gRPC and Protobuf between its own nodes.
- **Job postings**, about 25 distinct Anduril roles across Greenhouse, Built In and VC job boards (2024–2026). Postings name languages, frameworks, protocols and tooling team by team; the Data Distribution role alone describes the mesh protocol design.
- **Press and contract coverage** for context (the CDAO Lattice Mesh award, EagleEye).

| Label | Meaning |
| --- | --- |
| Confirmed | Stated in official docs or SDK source |
| Strong signal | Named in two or more job postings for Lattice-facing teams |
| Inferred | Single posting or reasoned from context; treat as a hypothesis |

Peers (Palantir, Shield AI, Helsing, TAK) were profiled the same way from their own job postings and public code. Scores in the scorecard are analyst judgement on that evidence, not lab measurements; the only hard numbers are those cited from docs and published benchmarks.

## Architecture at a glance

&#91;embedded content: Lattice architecture · 5 layers on a shared delivery base · from public docs and postings\]

Read it bottom up: vehicles and payloads publish into the mesh, platform services hold the shared picture, and every client reads it through the same Protobuf-defined API.

## Backend stack inventory

The backend splits cleanly by language: Go for platform and app services, Rust and C++ for anything on a vehicle or radio, Python for tooling and ML. Everything is bound together by Protobuf schemas.

| Layer | Technology | Evidence | Confidence |
| --- | --- | --- | --- |
| Public API | gRPC (native) plus an OpenAPI 3.0 REST subset; Entities, Tasks, Objects and Video APIs | [Developer overview](https://developer.anduril.com/guides/concepts/overview), [Choose a protocol](https://developer.anduril.com/guides/best-practices/choose-a-protocol) | Confirmed |
| Node-to-node transport | gRPC + Protobuf between Lattice nodes | [Developer overview](https://developer.anduril.com/guides/concepts/overview) | Confirmed |
| Schemas and codegen | Protobuf in the Lattice Schema Registry (gRPC bindings for 16 languages); REST SDKs generated with Fern for Python, TypeScript, Java and Go | [Choose a protocol](https://developer.anduril.com/guides/best-practices/choose-a-protocol), [lattice-sdk-javascript](https://github.com/fern-api/lattice-sdk-javascript) | Confirmed |
| Rust SDK | tonic + prost + pbjson; Linux, macOS, Windows on x86\_64 and aarch64 | [docs.rs crate](https://docs.rs/anduril-lattice-sdk/latest/anduril_lattice_sdk/) | Confirmed |
| Mesh layer (DSB) | Pub/sub, request/response, bidirectional streams, HyParView + Plumtree gossip, OSPF-style link-state routing, flow control, priority QoS, compression, prefix routing; runs over tactical radio, SATCOM and wired UDP/TCP | [Data Distribution posting](https://job-boards.greenhouse.io/andurilindustries/jobs/5092819007) (posted at least three times) | Strong signal |
| Mesh implementation language | Probably Rust: production Rust is the preferred qualification; Rust, C, C++ or Go accepted | [Data Distribution posting](https://job-boards.greenhouse.io/andurilindustries/jobs/5092819007) | Inferred |
| Platform and app services | Go first, then Rust, Python, C++; Java on some teams | [Maritime App posting](https://job-boards.greenhouse.io/andurilindustries/jobs/4780617007), [Autonomy Infrastructure posting](https://builtin.com/job/staff-mission-software-engineer-air-vehicle-autonomy/7670289) | Strong signal |
| Onboard autonomy and tasking | C++ and Rust on Linux; a task-execution framework runs on the vehicle and is exposed to third parties through the SDK | [Tasking posting](https://job-boards.greenhouse.io/andurilindustries/jobs/4937265007), [Air Autonomy posting](https://builtin.com/job/air-dominance-strike-autonomy-software-engineer-c/7201298) | Strong signal |
| Electronic warfare (embedded) | Haskell with algebra-driven design, plus embedded NixOS, integrated into Lattice | [Embedded Haskell posting](https://job-boards.greenhouse.io/andurilindustries/jobs/5043620007) | Strong signal |
| Storage | Proprietary distributed storage under the Maritime app; Postgres on some services; Objects API as a REST-only CDN for files | [Maritime full-stack posting](https://jobs.generalcatalyst.com/companies/anduril/jobs/85659506-senior-full-stack-engineer-maritime-app), [Choose a protocol](https://developer.anduril.com/guides/best-practices/choose-a-protocol) | Inferred |
| Video ingest | RTSP (pull), MPEG-TS (push, edge only), SRT with optional AES passphrase | [Video overview](https://developer.anduril.com/guides/video/overview) | Confirmed |
| Auth | Long-lived environment tokens or OAuth 2.0 client credentials over TLS | [Choose a protocol](https://developer.anduril.com/guides/best-practices/choose-a-protocol) | Confirmed |
| Security engineering | ECDSA packet signing, FIPS compliance and end-to-end encryption on the mesh; STIG/SCAP hardening, NIST RMF and JSIG ATOs; zero-trust microsegmentation in Kubernetes | [Data Distribution posting](https://job-boards.greenhouse.io/andurilindustries/jobs/5092819007), [ISSM posting](https://builtin.com/job/information-systems-security-manager-active-clearance/7048844), [IS platform posting](https://jobs.thrivecap.com/companies/anduril/jobs/92711787-senior-software-platform-engineer-intelligence-systems) | Strong signal |
| Build and packaging | Nix, Nixpkgs and NixOS as the company-wide package set; monorepo; CircleCI | [Nix posting](https://wellfound.com/jobs/4545790-software-engineer-nix), [Maritime full-stack posting](https://jobs.generalcatalyst.com/companies/anduril/jobs/85659506-senior-full-stack-engineer-maritime-app) | Strong signal |
| Orchestration and infra | Kubernetes, Docker, Helm, Terraform; AWS GovCloud (EC2, EKS, S3) and Azure; Ansible/Puppet, VMware, RHEL and Windows on classified air-gapped sites | [SRE posting](https://jobs.generalcatalyst.com/companies/anduril-industries/jobs/37611154-site-reliability-engineer-anduril-development-services), [Space SRE posting](https://jobs.generalcatalyst.com/companies/anduril/jobs/70486059-site-reliability-engineer-space) | Strong signal |
| Observability | Prometheus, Grafana and a mesh inspection CLI (dsbtool) | [Data Distribution posting](https://job-boards.greenhouse.io/andurilindustries/jobs/5092819007) | Inferred |
| AI agents | LLM agents with tool calling into Lattice, on frontier and edge-deployed models; Python first | [GenAI Integration posting](https://job-boards.greenhouse.io/andurilindustries/jobs/4792948007) | Inferred |
| Corporate data (not runtime) | Palantir Foundry as the internal analytics hub; Kafka and Flink named for streaming | [Data Engineer posting](https://job-boards.greenhouse.io/andurilindustries/jobs/5090905007) | Strong signal |

The last row matters for competitive framing: Anduril runs Palantir Foundry internally for business data, while competing with Palantir on the battlefield.

## Backend benchmark, layer by layer

Lattice wins where bandwidth and link loss dominate, and pays for it in proprietary surface area and language sprawl.

### 1. Wire format and RPC

Lattice exposes gRPC as its native API and keeps REST as a convenience subset. Its own docs put Protobuf at 30–50% smaller than JSON: 50 drones publishing at 10 Hz need about 2 Mbps over REST versus about 1.3 Mbps over gRPC ([Choose a protocol](https://developer.anduril.com/guides/best-practices/choose-a-protocol)).

| Option | Model | Published performance evidence | Fit for tactical edge |
| --- | --- | --- | --- |
| **gRPC + Protobuf (Lattice)** | Binary RPC and streams over HTTP/2; multi-hop handled by the DSB underneath | \~35% less bandwidth than REST/JSON in Anduril's 50-drone example | Strong, given a mesh layer below it |
| REST + JSON (Lattice subset) | Text request/response, server-sent streams | Larger packets; SDK retries built in | Dashboards and low-rate admin only |
| DDS (ROS 2 default, e.g. Cyclone) | Brokerless pub/sub, UDP multicast | Lowest latency on wired Ethernet; behind Zenoh on Wi-Fi and 4G ([Zhang et al.](https://arxiv.org/abs/2309.07496v2)) | Good inside one vehicle or LAN |
| Zenoh | Pub/sub/query over peer, router or client modes; Zenoh-Pico for microcontrollers | Out-throughputs MQTT and Kafka by 50–100x at the widest gaps and roughly doubles Cyclone DDS ([Liang et al.](https://arxiv.org/pdf/2303.09419)) | Closest open-source analogue to the DSB |
| MQTT / Kafka | Brokered pub/sub and logs | Far lower throughput in the same study | Cloud and enterprise backbone, not the radio edge |

Verdict: gRPC at the API plus a custom mesh is the right shape for DDIL. The trade is that partners cannot speak the mesh directly; they go through Anduril's SDK and proxies.

### 2. Mesh and data distribution

| Platform | Mesh technology | Notable capabilities | Source |
| --- | --- | --- | --- |
| **Lattice DSB** | Custom gossip + link-state overlay | Multipath across radios, SATCOM and wired links; priority QoS; ECDSA signing; FIPS; gRPC proxy so existing services ride the mesh unchanged; deterministic simulation harness | [Data Distribution posting](https://job-boards.greenhouse.io/andurilindustries/jobs/5092819007) |
| TAK ecosystem | TAK Server (Java 17, PostgreSQL + PostGIS, Apache Ignite); clients send Cursor on Target as XML or TAK Protocol v1 Protobuf | Peer "Mesh SA" over UDP or streamed through a server | [TAK Server source](https://www.github.com/ScriptTactics/TAK-Server), [takproto docs](https://takproto.readthedocs.io/en/latest/tak_protocols/) |
| Shield AI EdgeOS | C++ middleware, comms and OS/security layer; a real-time variant | Positioned as a ROS competitor; DO-178C assurance in scope | [EdgeOS posting](https://careers.homebrew.co/companies/shield-ai/jobs/43857601-software-autonomy-middleware-engineer-temporary-r2969-r2970), [Foundations posting](https://jobs.lever.co/shieldai/57c61eb1-b3cc-4ce8-8884-8f8f277164bb) |
| ROS 2 + DDS / Zenoh | Open middleware | Large ecosystem; no built-in multipath radio routing | [Zhang et al.](https://arxiv.org/abs/2309.07496v2) |

Verdict: the DSB is the deepest publicly described tactical mesh among these. TAK wins on installed base and interoperability; EdgeOS wins on flight-safety assurance.

### 3. Languages

| Platform | Primary backend languages | Implication |
| --- | --- | --- |
| **Lattice** | Go (services), Rust and C++ (edge, autonomy, mesh), Python (tooling, ML), Haskell (EW), Java (some teams) | Right tool per layer; highest hiring and maintenance surface |
| Palantir | Java and Go backend; Cassandra, Spark, Elasticsearch | Enterprise data platform heritage |
| Shield AI | C++ primary, Python | Tight real-time and certification focus |
| Helsing | Rust primary, Python for ML | Most memory-safe, smallest ecosystem |

### 4. Build, packaging and deployment

Anduril maintains Nix as its company-wide package set and runs Kubernetes from AWS GovCloud to classified on-prem fleets ([Nix posting](https://wellfound.com/jobs/4545790-software-engineer-nix), [Space SRE posting](https://jobs.thrivecap.com/companies/anduril/jobs/64071846-senior-site-reliability-engineer-space)). Nix closures are hermetic and content-addressed, which suits copying exact builds across an air gap. The alternative most peers use, Bazel plus container images, gives fast cached builds but weaker whole-OS reproducibility. Nix's cost is a steep learning curve, which Anduril offsets with a dedicated team.

### 5. Security and accreditation

Security is layered: packet signing and encryption inside the mesh, STIG-hardened hosts, and ATOs under NIST RMF and JSIG. One soft spot: the default SDK credential is a long-lived static environment token, with OAuth 2.0 client credentials as the option ([Choose a protocol](https://developer.anduril.com/guides/best-practices/choose-a-protocol)).

### 6. SDK and developer experience

| Attribute | Lattice SDK |
| --- | --- |
| Languages | REST: Python, TypeScript, Java, Go. gRPC: 16 generated bindings, Rust and C++ included |
| Retries | REST: 2 retries by default, exponential backoff 1–60 s with ±20% jitter on 5xx, 408, 409, 429. gRPC: none built in |
| Versioning | Independent per language; previous major version gets critical security fixes for 6 months ([API overview](https://developer.anduril.com/reference/overview/overview)) |
| Dev environments | Hosted Sandboxes with notional data via the Developer Program |
| AI tooling | llms.txt on every doc page; a coding-agent skills plugin checked against an internal agent benchmark ([Skills](https://developer.anduril.com/guides/developer-tools/skills)) |

Verdict: the public SDK is the most open developer surface among the defense peers profiled here, and the only one with first-party coding-agent tooling.

## Frontend stack inventory

Every Lattice web client found is React + TypeScript; the variety is in what draws the map and the 3D scene, and in the non-web clients.

| Layer | Technology | Evidence | Confidence |
| --- | --- | --- | --- |
| Framework and language | React, TypeScript (ES6+), HTML5, CSS3 | [Intelligence Systems FE posting](https://builtin.com/job/front-end-software-engineer-intelligence-systems/6999240), [Maneuver Dominance FE posting](https://builtinbristol.uk/job/software-engineer-front-end/8507136), [Discovery FE posting](https://jobs.thrivecap.com/companies/anduril/jobs/83048554-senior-front-end-software-engineer-react) | Strong signal |
| 2D/2.5D maps | Mapbox | [Maneuver Dominance FE posting](https://builtinbristol.uk/job/software-engineer-front-end/8507136) | Inferred (one team) |
| 3D globe and terrain | Cesium; 3D terrain, bathymetry and electronic charts integrated | [Maneuver Dominance FE posting](https://builtinbristol.uk/job/software-engineer-front-end/8507136) | Inferred (one team) |
| 3D scenes | WebGL via Three.js and React Three Fiber; custom canvas/WebGL renderers | [Imaging FE posting](https://jobs.generalcatalyst.com/companies/anduril/jobs/61642011-front-end-engineer-imaging-interfaces), [Senior FE posting](https://jobs.generalcatalyst.com/companies/anduril-industries/jobs/23975404-senior-frontend-software-engineer) | Strong signal |
| Charts | visx | [Maneuver Dominance FE posting](https://builtinbristol.uk/job/software-engineer-front-end/8507136) | Inferred |
| Build and test | Webpack and Vite; frontend testing frameworks; monorepo on CircleCI | [Maneuver Dominance FE posting](https://builtinbristol.uk/job/software-engineer-front-end/8507136), [Maritime full-stack posting](https://jobs.generalcatalyst.com/companies/anduril/jobs/85659506-senior-full-stack-engineer-maritime-app) | Strong signal |
| Data to the browser | REST, gRPC-web and WebSockets; official TypeScript SDK on npm | [Maneuver Dominance FE posting](https://builtinbristol.uk/job/software-engineer-front-end/8507136), [lattice-sdk-javascript](https://github.com/fern-api/lattice-sdk-javascript) | Confirmed (SDK), Strong signal (transports) |
| Design system | Figma, a shared component library and design system | [Maritime full-stack posting](https://jobs.generalcatalyst.com/companies/anduril/jobs/85659506-senior-full-stack-engineer-maritime-app) | Strong signal |
| Rendering target | Hundreds of assets, sensor coverages and tactical overlays live, plus video feeds and sensor imagery | [Maneuver Dominance FE posting](https://builtinbristol.uk/job/software-engineer-front-end/8507136) | Strong signal |
| Android tactical client | ATAK plugins built on the ATAK SDK | [ATAK posting](https://builtin.com/job/senior-atak-engineer/7282165) | Strong signal |
| Simulation and synthetic imagery | Unreal Engine (terrain pipeline, vehicle physics), Unity also listed | [Visual Simulation posting](https://builtinbristol.uk/job/software-engineer-visual-simulation-advanced-capabilities/7882503), [Sensor Simulation posting](https://builtin.com/job/software-engineer-sensor-simulation/3706193) | Strong signal |
| Mixed reality | EagleEye headset (with Meta): collaborative 3D sand table and HUD fed by Lattice | [Interesting Engineering](https://interestingengineering.com/military/anduril-ai-combat-helmet-us-army) | Confirmed (product), engine unknown |

The Maritime app is the clearest full-stack reference: a map-centred React frontend over a Go backend, running on cloud nodes and field laptops through Anduril's mesh and distributed storage ([Maritime full-stack posting](https://jobs.generalcatalyst.com/companies/anduril/jobs/85659506-senior-full-stack-engineer-maritime-app)).

## Frontend benchmark, layer by layer

Lattice's frontend is conventional where convention is cheapest (framework, build) and specialised where C2 is hard (geospatial rendering at telemetry rates, multiple client form factors).

### 1. Framework

| Platform | Framework stack | Source |
| --- | --- | --- |
| **Lattice** | React + TypeScript, Webpack/Vite, Figma-backed design system | [Maneuver Dominance FE posting](https://builtinbristol.uk/job/software-engineer-front-end/8507136) |
| Palantir (Gotham, defense apps) | React + TypeScript, Redux, Blueprint component library (open source) | [Palantir infrastructure posting](https://jobs.lever.co/palantir/f221738b-e97c-4ce3-a12a-17ada2b855e4), [Palantir defense FE posting](https://www.employbl.com/jobs/web-application-developer-defense-palantir-584933) |
| Helsing | React + TypeScript, Vite, Rust backends | [Helsing FE posting](https://www.wearedevelopers.com/jobs/ext/7135110/software-engineer-frontend) |

Verdict: parity. React + TypeScript is the defense-tech default, which maximises the hiring pool and component reuse. Palantir is ahead on one point: Blueprint is a public, battle-tested component library, while Lattice's design system is internal.

### 2. Map and globe engines

| Engine | Licence and hosting | Strength | Air-gap fit |
| --- | --- | --- | --- |
| **Mapbox GL JS (Lattice)** | v2+ proprietary since Dec 2020, needs a Mapbox account and token, billed per map load; v1.x stays BSD | Polished vector maps, 3D terrain and camera APIs | Weak unless an on-prem licence is negotiated ([WP Tavern](https://wptavern.com/mapbox-gl-js-is-no-longer-open-source), [i-programmer](https://i-programmer.info/news/167-javascript/14357-maplibre-launches-open-source-mapbox-alternative.html)) |
| MapLibre GL JS | BSD-3 fork of Mapbox GL JS 1.13; provider-independent, self-hosted tiles; near-identical API | Drop-in for most Mapbox code | Strong ([MapLibre](https://github.com/solarissmoke/maplibre-gl-js)) |
| **CesiumJS (Lattice)** | Open source; self-hostable terrain and imagery | True WGS84 globe, 3D terrain, accurate orbits and altitudes | Strong; the usual pick for rich 3D ([Geoapify](https://www.geoapify.com/mapbox-gl-new-license-and-6-free-alternatives)) |
| deck.gl | Open source WebGL layer framework | Very large point and track layers on top of a base map | Strong |

Verdict: Mapbox plus Cesium covers 2D and 3D well. Which Mapbox version Lattice ships is not public. If it is v2+, MapLibre is the obvious hedge for disconnected and allied deployments, since the APIs stayed close.

### 3. 3D and simulation

- **Three.js / React Three Fiber** for custom in-app 3D (sensor cones, asset models) inside the React tree.
- **Cesium** where geodetic accuracy at globe scale matters.
- **Unreal Engine** off the operator console: terrain rendering, vehicle physics and synthetic sensor imagery for simulation and training ([Sensor Simulation posting](https://builtin.com/job/software-engineer-sensor-simulation/3706193)).

This three-tier split is a strength: each engine does what it is best at. The cost is three scene representations that must agree on coordinates and entity state.

### 4. Getting live data into the browser

Anduril's own guidance steers web apps to REST because gRPC has weaker browser support; its example React app polls at 1 Hz while vehicles publish at 5 Hz over gRPC ([Choose a protocol](https://developer.anduril.com/guides/best-practices/choose-a-protocol)).

| Transport | Lattice support | Trade-off |
| --- | --- | --- |
| REST polling | Yes | Simplest; adds up to one poll interval of staleness |
| REST server streaming (StreamEntities) | Yes, filtered by component, with heartbeats | Push updates without gRPC tooling |
| Long polling | Yes (TypeScript SDK) | Works through restrictive proxies |
| gRPC-web | Used by teams (posting) | Binary and typed; needs a proxy and lacks client streaming |
| WebSockets | Used by teams (posting) | Full duplex; custom framing |

Verdict: adequate. Streaming endpoints exist, but the public guidance still defaults to polling, which is the weakest choice for a live common operational picture.

### 5. Beyond the browser

| Client | Lattice | Closest peer equivalent |
| --- | --- | --- |
| Android tactical | ATAK plugins | TAK's own ATAK, WinTAK, iTAK apps |
| Mixed reality | EagleEye headset, Lattice-fed 3D sand table | None comparable among the peers profiled |
| Simulation | Unreal-based synthetic environments | Shield AI lists Aechelon simulation among its products ([Shield AI posting](https://jobs.lever.co/shieldai/57c61eb1-b3cc-4ce8-8884-8f8f277164bb)) |

Verdict: broadest client coverage of the group. Meeting soldiers inside ATAK, rather than replacing it, is the pragmatic choice.

## Peer platform comparison

Each peer optimises a different axis: Palantir for data integration, Shield AI for certifiable flight autonomy, Helsing for memory safety, TAK for ubiquity. Lattice is the one spanning mesh, autonomy and C2 in one stack.

| Platform | Backend core | Frontend and clients | Edge and comms | Third-party access |
| --- | --- | --- | --- | --- |
| **Anduril Lattice** | Go services; Rust/C++ edge; gRPC + Protobuf | React/TS, Mapbox, Cesium, Three.js; ATAK plugins; EagleEye MR | Proprietary DSB gossip mesh with QoS and signing | Public SDK, sandboxes, schema registry; CDAO opened Lattice Mesh to third-party apps ([Breaking Defense](https://breakingdefense.com/tag/lattice/)) |
| [Palantir Gotham / defense apps](https://jobs.lever.co/palantir/f221738b-e97c-4ce3-a12a-17ada2b855e4) | Java and Go RESTful services; Cassandra, Spark, Elasticsearch | React/TS, Redux, open-source Blueprint | Little detail in the postings reviewed | Open-source UI kit; platform access via Palantir |
| [Shield AI Hivemind](https://jobs.lever.co/shieldai/57c61eb1-b3cc-4ce8-8884-8f8f277164bb) | C++ primary, Python; EdgeOS runtime middleware | Not profiled | EdgeOS comms layer; real-time variant; DO-178C | Hivemind SDK built on EdgeOS |
| [Helsing Altra](https://jobs.accel.com/companies/helsing-2/jobs/90472356-software-engineer-rust) | Rust primary; Python for ML; SITL/HITL testing | React/TS with Vite | Built for resource-constrained platforms | Limited public detail |
| [TAK ecosystem](https://www.github.com/ScriptTactics/TAK-Server) | TAK Server on Java 17, PostgreSQL + PostGIS, Apache Ignite | ATAK, WinTAK, iTAK native apps | CoT over XML or Protobuf; peer Mesh SA over UDP | Government-owned SDK and developer community at tak.gov |

Lattice is the only one here that publishes a vendor SDK with official bindings in many languages and agent tooling. TAK remains the interoperability floor everyone must meet, which is why Anduril builds ATAK plugins.

## Scorecard

Lattice averages 4.0 of 5 on backend dimensions and 3.6 on frontend, unweighted. It leads on contested-network performance and delivery, and trails on complexity and certification evidence.

Scale: 5 = leads the field, 3 = at par, 1 = clear weakness. Analyst judgement on public evidence.

| Dimension | Layer | Lattice | Strongest peer | Why |
| --- | --- | --- | --- | --- |
| Bandwidth efficiency on degraded links | Backend | 5 | Lattice | Protobuf saves 30–50% over JSON; the mesh adds compression, prefix routing and priority QoS |
| Resilience in DDIL (multipath, self-healing) | Backend | 5 | Lattice | Gossip dissemination plus link-state routing across radio, SATCOM and wired paths |
| Reproducible, air-gapped delivery | Backend | 5 | Lattice | Nix package set plus Kubernetes pipelines pushed from unclassified to classified fleets |
| Interoperability and openness | Backend | 4 | TAK | Public SDK with 16 gRPC bindings; the mesh itself is closed, unlike TAK's open CoT |
| Security and accreditation | Backend | 4 | Lattice | Signing, FIPS and end-to-end encryption in the mesh; STIG, RMF, JSIG; static tokens by default |
| Developer experience | Backend | 4 | Lattice | Generated SDKs, sandboxes, agent skills; no retry layer in gRPC SDKs |
| Memory safety and safety certification | Backend | 3 | Shield AI (DO-178C), Helsing (Rust-first) | Rust in the comms and autonomy core, but C++ remains and no DO-178C evidence surfaced |
| Maintainability and complexity | Backend | 2 | Helsing | Seven production languages, a custom mesh and three rendering engines to keep consistent |
| Client breadth | Frontend | 5 | Lattice | Web, ATAK plugins, mixed reality and Unreal simulation |
| Real-time geospatial rendering | Frontend | 4 | Lattice | Mapbox, Cesium and custom WebGL sized for hundreds of live assets and overlays |
| Browser data path | Frontend | 3 | At par | Streaming endpoints exist, but public guidance defaults to polling |
| Licence and offline independence | Frontend | 3 | TAK | Mapbox v2+ needs a token and account if that is the version shipped |
| Design system maturity | Frontend | 3 | Palantir | Internal library still being hardened; Palantir's Blueprint is public and mature |

## Gaps, risks and blind spots

The largest risks are self-inflicted complexity and dependence on proprietary pieces; the largest blind spot is that no public source measures Lattice end to end.

**Risks**

- **Language sprawl.** Go, Rust, C++, Python, TypeScript, Java and Haskell all ship in Lattice-adjacent code. Each adds toolchains to the Nix set, security scanning and hiring cost.
- **Proprietary mesh lock-in.** Third parties reach the DSB only through Anduril's SDK and gRPC proxy. That is fine commercially but a sticking point for coalition customers wanting sovereign control.
- **Mapbox licensing.** If shipped as v2+, every disconnected or allied site needs a negotiated licence.
- **Retry asymmetry.** REST SDKs retry automatically; gRPC SDKs do not. The recommended path for edge hardware is therefore the one where integrators must write their own backoff.
- **Long-lived tokens.** Static environment tokens are the default credential; OAuth is optional.

**What public sources do not reveal**

- The entity store behind Entities: database, consistency model, conflict resolution on a partitioned mesh.
- Measured latency, entity throughput or node count for any deployment.
- Whether the DSB is mostly Rust (likely) and how it relates to the older Lattice Mesh product.
- The exact Mapbox version, and whether a shared design system spans all product lines.
- Any DO-178C or similar safety certification for Lattice for Mission Autonomy.

## If you are building a Lattice-class system

Copy Lattice's schema-first, gRPC-over-mesh shape and its Nix delivery; swap its proprietary or costly pieces for open equivalents.

| Layer | Lattice's choice | Recommended equivalent | Why |
| --- | --- | --- | --- |
| Data model | Protobuf entities with components, plus tasks | Same, with a schema registry such as Buf | One schema generates every SDK and keeps edge and cloud in step |
| API | gRPC native, REST subset | gRPC plus a generated REST gateway | Binary at the edge, JSON for web and partners |
| Mesh | Proprietary DSB | Zenoh, extended with QoS and routing policy | Open, benchmarked ahead of DDS, MQTT and Kafka on throughput |
| Edge and comms code | Rust and C++ | Rust | Memory safety without a garbage collector |
| Services | Go | Go | Fast builds, simple concurrency, big hiring pool |
| Delivery | Nix + Kubernetes | Nix + Kubernetes | Bit-for-bit builds across the air gap |
| Web UI | React + TypeScript | React + TypeScript, with an open component kit such as Blueprint | Largest talent pool; skip building a design system from zero |
| Maps | Mapbox + Cesium | MapLibre + Cesium, deck.gl for dense layers | No tokens or per-load billing offline |
| Browser data | REST polling by default | Server streaming or WebSockets with Protobuf frames | Live picture without poll lag |
| Tactical client | ATAK plugins | ATAK plugin from day one | Meets users in the app they already carry |

The hard part is not the stack; it is the mesh protocol work (routing, QoS, security) that Anduril staffs as a dedicated team.

## Sources

Pages marked (full) were read in full; the rest were read from search excerpts.

**Anduril developer docs and SDKs**

- [Choose a protocol](https://developer.anduril.com/guides/best-practices/choose-a-protocol) (full)
- [Building with Lattice](https://developer.anduril.com/guides/concepts/overview) (full)
- [Video overview](https://developer.anduril.com/guides/video/overview) (full)
- [Lattice SDK skills](https://developer.anduril.com/guides/developer-tools/skills) (full)
- [The Lattice API](https://developer.anduril.com/reference/overview/overview)
- [anduril-lattice-sdk on docs.rs](https://docs.rs/anduril-lattice-sdk/latest/anduril_lattice_sdk/)
- [lattice-sdk-javascript](https://github.com/fern-api/lattice-sdk-javascript)

**Anduril job postings**

- [Senior Software Engineer, Data Distribution](https://job-boards.greenhouse.io/andurilindustries/jobs/5092819007) (full)
- [Generative AI Integration Engineer](https://job-boards.greenhouse.io/andurilindustries/jobs/4792948007) (full)
- [Software Engineer, Front End (Maneuver Dominance)](https://builtinbristol.uk/job/software-engineer-front-end/8507136) (full)
- [Senior Full-Stack Engineer, Maritime App](https://jobs.generalcatalyst.com/companies/anduril/jobs/85659506-senior-full-stack-engineer-maritime-app) (full)
- [Senior Software Engineer, Maritime App](https://job-boards.greenhouse.io/andurilindustries/jobs/4780617007)
- [Staff Mission Software Engineer, Autonomy Infrastructure](https://builtin.com/job/staff-mission-software-engineer-air-vehicle-autonomy/7670289)
- [Senior Software Engineer, Tasking](https://job-boards.greenhouse.io/andurilindustries/jobs/4937265007)
- [Air Vehicle Autonomy, C++](https://builtin.com/job/air-dominance-strike-autonomy-software-engineer-c/7201298)
- [Embedded Haskell Engineer](https://job-boards.greenhouse.io/andurilindustries/jobs/5043620007)
- [Software Engineer, Nix](https://wellfound.com/jobs/4545790-software-engineer-nix)
- [Site Reliability Engineer, Anduril Development Services](https://jobs.generalcatalyst.com/companies/anduril-industries/jobs/37611154-site-reliability-engineer-anduril-development-services)
- [Site Reliability Engineer, Space](https://jobs.generalcatalyst.com/companies/anduril/jobs/70486059-site-reliability-engineer-space)
- [Senior Site Reliability Engineer, Space](https://jobs.thrivecap.com/companies/anduril/jobs/64071846-senior-site-reliability-engineer-space)
- [Information Systems Security Manager](https://builtin.com/job/information-systems-security-manager-active-clearance/7048844)
- [Senior Software Platform Engineer, Intelligence Systems](https://jobs.thrivecap.com/companies/anduril/jobs/92711787-senior-software-platform-engineer-intelligence-systems)
- [Data Engineer, Infrastructure FinOps](https://job-boards.greenhouse.io/andurilindustries/jobs/5090905007)
- [Front End Software Engineer, Intelligence Systems](https://builtin.com/job/front-end-software-engineer-intelligence-systems/6999240)
- [Front End Engineer, Imaging Interfaces](https://jobs.generalcatalyst.com/companies/anduril/jobs/61642011-front-end-engineer-imaging-interfaces)
- [Senior Frontend Software Engineer](https://jobs.generalcatalyst.com/companies/anduril-industries/jobs/23975404-senior-frontend-software-engineer)
- [Senior Front End Software Engineer, React (Discovery)](https://jobs.thrivecap.com/companies/anduril/jobs/83048554-senior-front-end-software-engineer-react)
- [Senior ATAK Engineer](https://builtin.com/job/senior-atak-engineer/7282165)
- [Software Engineer, Visual Simulation](https://builtinbristol.uk/job/software-engineer-visual-simulation-advanced-capabilities/7882503)
- [Software Engineer, Sensor Simulation](https://builtin.com/job/software-engineer-sensor-simulation/3706193)

**Peers**

- [Palantir, Software Engineer Internship, Infrastructure](https://jobs.lever.co/palantir/f221738b-e97c-4ce3-a12a-17ada2b855e4)
- [Palantir, Web Application Developer, Defense](https://www.employbl.com/jobs/web-application-developer-defense-palantir-584933)
- [Shield AI, Software Autonomy Middleware Engineer](https://careers.homebrew.co/companies/shield-ai/jobs/43857601-software-autonomy-middleware-engineer-temporary-r2969-r2970)
- [Shield AI, Senior C++ Engineer, Foundations](https://jobs.lever.co/shieldai/57c61eb1-b3cc-4ce8-8884-8f8f277164bb)
- [Helsing, Software Engineer, Rust](https://jobs.accel.com/companies/helsing-2/jobs/90472356-software-engineer-rust)
- [Helsing, Software Engineer, Frontend](https://www.wearedevelopers.com/jobs/ext/7135110/software-engineer-frontend)
- [TAK Server source mirror](https://www.github.com/ScriptTactics/TAK-Server)
- [TAK Protocol description (takproto)](https://takproto.readthedocs.io/en/latest/tak_protocols/)

**Benchmarks, licensing and press**

- [Liang et al., Zenoh vs MQTT, Kafka and DDS](https://arxiv.org/pdf/2303.09419)
- [Zhang et al., DDS, MQTT and Zenoh with ROS 2](https://arxiv.org/abs/2309.07496v2)
- [WP Tavern, Mapbox GL JS is no longer open source](https://wptavern.com/mapbox-gl-js-is-no-longer-open-source)
- [i-programmer, MapLibre launch](https://i-programmer.info/news/167-javascript/14357-maplibre-launches-open-source-mapbox-alternative.html)
- [MapLibre GL JS repository](https://github.com/solarissmoke/maplibre-gl-js)
- [Geoapify, Mapbox licence and alternatives](https://www.geoapify.com/mapbox-gl-new-license-and-6-free-alternatives)
- [Breaking Defense, Lattice coverage](https://breakingdefense.com/tag/lattice/)
- [Interesting Engineering, EagleEye](https://interestingengineering.com/military/anduril-ai-combat-helmet-us-army)
