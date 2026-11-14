# Lattice Feature Benchmark

A feature-by-feature inventory of Anduril's **Lattice** platform, built from its entire public developer
documentation, for measuring this C2 app against.

- **Source:** every page indexed at <https://developer.anduril.com/llms.txt> (27 guide/reference pages), plus the
  REST reference for every Entities, Tasks, Objects, Video and OAuth endpoint and the gRPC streaming endpoints.
- **Captured:** 2026-10-11.
- **Scope:** only what the public docs describe. Lattice's UI is not documented as a product; UI behaviour below is
  inferred from what the guides show operators doing (Entity Explorer, Assets panel, Task Details, thumbnails, live feed).

### How to read the benchmark columns

| Mark | Meaning |
| ---- | ------- |
| ✅ | We have it |
| 🟡 | We have a partial or simplified version |
| ❌ | We don't have it |
| — | Not applicable to a front-end C2 app (SDK / infra concern) |

"Ours" reflects the app as of commit `116fc89`: simulated assets (air/sea/ground) near Imlil, a 3D terrain globe,
asset/task/detail panels, and a move-to task with a created → sent → wilco → executing → complete handshake.

---

## Contents

1. [Platform at a glance](#1-platform-at-a-glance)
2. [Entities — the common operating picture](#2-entities--the-common-operating-picture)
3. [Tasks — command and control](#3-tasks--command-and-control)
4. [Video](#4-video)
5. [Objects — distributed files](#5-objects--distributed-files)
6. [Platform, SDK and developer tooling](#6-platform-sdk-and-developer-tooling)
7. [Operator UI surfaces referenced in the docs](#7-operator-ui-surfaces-referenced-in-the-docs)
8. [Scorecard](#8-scorecard)
9. [Suggested roadmap](#9-suggested-roadmap)

---

## 1. Platform at a glance

Lattice is a software platform for building a **common operating picture (COP)** and **command-and-control
workflows**. Sensors, effectors and autonomous systems integrate through the Lattice SDK.

| API | What it does | Protocols |
| --- | ------------ | --------- |
| **Entities** | Model anything in the world that matters to an operator — assets, tracks, signals, zones | REST + gRPC |
| **Tasks** | Send sequential commands to taskable agents and track their lifecycle | REST + gRPC |
| **Objects** | Store and distribute binary files (images, CSVs, mission plans) across the mesh | REST only |
| **Video** | Ingest live camera/sensor feeds and re-publish them downstream | REST (+ gRPC messages) |

Core ideas that run through everything:

- **Composition over hierarchy.** An entity is a "bag of components"; what it *is* comes from which components are present.
- **Partial data is normal.** Entities can be incomplete at any time; consumers must tolerate missing components.
- **Mesh distribution.** Lattice runs as a mesh of nodes (edge to cloud); entities, tasks, objects and video replicate
  across it. Objects use a tiered CDN lookup; correlations and tasks have explicit replication semantics.
- **Edge and disconnected operation.** Air-gapped deployments, private CAs, delivery retries for intermittently
  connected assets, and MPEG-TS ingest that only works on closed edge networks.

---

## 2. Entities — the common operating picture

### 2.1 Entity model (required fields)

| Field | Type | Behaviour |
| ----- | ---- | --------- |
| `entityId` | string (GUID) | Unique ID; publishing an existing ID updates it |
| `isLive` | bool | `true` creates/updates; `false` on a live entity triggers a **DELETE** event |
| `expiryTime` | datetime | Must be in the future and **< 30 days** out; Lattice deletes the entity when it passes |
| `noExpiry` | bool | Persist indefinitely (for long-lived things like geo zones). Overrides `expiryTime` |
| `provenance.integrationName` | string | Name of the integration that produced the entity |
| `provenance.sourceUpdateTime` | datetime | **Must increase on every change**, otherwise the update is discarded |
| `aliases.name` | string | Human-readable display name |
| `description` | string | Debug description; auto-generated if empty |
| `createdTime` | datetime | When the producer first knew of it (e.g. drone power-on); never changes |

**Persistence caveat:** even with `noExpiry`, an entity must be republished at least every **5 minutes**, or it won't
be restored after a Lattice service restart.

**Ownership:** whoever publishes an entity owns it. Other sources, including the UI, cannot modify or delete it, except
through **overrides** (see 2.6).

### 2.2 Entity templates (`ontology.template`)

| Template | Represents | Required components |
| -------- | ---------- | ------------------- |
| `TEMPLATE_ASSET` | Something under your (or a friendly system's) control; may accept tasks | `ontology`, `location`, `milView` |
| `TEMPLATE_TRACK` | Something detected by an asset or integration, not under friendly control (radar hits, aircraft, vehicles, people, animals from cameras) | `ontology`, `location`, `milView` |
| `TEMPLATE_SENSOR_POINT_OF_INTEREST` (SPI) | A sensor detection at a specific location | `ontology`, `location`, `milView`, optional `sensors` |
| `TEMPLATE_SIGNAL_OF_INTEREST` (SOI) | A signal detection (emitter, frequency, lines of bearing) | `ontology`, `milView`, `signal`; `location` only if `signal.fixed` |
| `TEMPLATE_GEO` | A shape, region or point drawn on the map (airfields, control zones) | `ontology`, `geoDetails`, `geoShape`; `location` for ellipses |

The docs give worked examples for submarine, radar, UAV and drone assets, airplane and bird tracks, a radar SPI, a
satellite SOI, and point, polygon, ellipse and line geo-entities.

### 2.3 Platform types (iconography)

`ontology.platformType` drives the icon in the Lattice UI. The documented values are: **Airplane, Animal, Car, Person,
Radar, Satellite, Surface Vessel, Submarine, UAV, Vehicle**, plus **Camera** (used in the video guides).
`ontology.specificType` holds the exact model.

### 2.4 Lifecycle and events

| Event | Trigger |
| ----- | ------- |
| `EVENT_TYPE_PREEXISTING` | Sent first on a new stream for every live entity that already exists |
| `EVENT_TYPE_CREATED` | First publish |
| `EVENT_TYPE_UPDATE` | A publish with a newer `provenance.sourceUpdateTime` (full payloads are not diffed) |
| `EVENT_TYPE_DELETED` | `expiryTime` passed, or `isLive=false` |
| `EVENT_TYPE_POST_EXPIRY_OVERRIDE` | An override applied after the entity expired |

Consumers should drop every reference to an entity on delete.

### 2.5 Components (the full catalogue)

Every component is optional unless a template requires it. The enum values are listed in full because they define the
vocabulary a COP has to render.

#### Identity and classification

| Component | Fields / enums |
| --------- | -------------- |
| **`ontology`** | `template`, `platformType`, `specificType` |
| **`milView`** | **disposition:** `UNKNOWN`, `FRIENDLY`, `HOSTILE`, `SUSPICIOUS`, `ASSUMED_FRIENDLY`, `NEUTRAL`, `PENDING` · **environment:** `UNKNOWN`, `AIR`, `SURFACE`, `SUB_SURFACE`, `LAND`, `SPACE` · **nationality:** ~120 values (countries plus `NATO`, `UNITED_NATIONS`, `INTERNATIONAL_RED_CROSS`) |
| **`aliases`** | `name`; `alternateIds[]` with types `TRACK_ID_1/2`, `SPI_ID`, `NITF_FILE_TITLE`, `TRACK_REPO_ALERT_ID`, `ASSET_ID`, `LINK16_TRACK_NUMBER`, `LINK16_JU`, `NCCT_MESSAGE_ID`, `CALLSIGN`, `MMSI_ID`, `VMF_URN`, `IMO_ID`, `VMF_TARGET_NUMBER`, `SERIAL_NUMBER`, `REGISTRATION_ID`, `IBS_GID`, `DODAAC`, `UIC`, `NORAD_CAT_ID`, `UNOOSA_NAME`, `UNOOSA_ID` |
| **`symbology`** | `milStd2525C.sidc` — a MIL-STD-2525C symbol ID code |
| **`indicators`** | Flags: `simulated`, `exercise`, `emergency`, `c2`, `egressable` (share to external systems), `starred` (globally marked important for all users) |
| **`targetPriority`** | `threat.isThreat`; `highValueTarget` {`isHighValueTarget`, `targetPriority` (1 = highest), `targetMatches[]` (HVT list ID + description ID), `isHighPayoffTarget`} |
| **`dataClassification`** | `default` {level: `UNCLASSIFIED`, `CONTROLLED_UNCLASSIFIED`, `CONFIDENTIAL`, `SECRET`, `TOP_SECRET`; `caveats[]` like NOFORN} plus **per-field** classification by field path |
| **`status`** | `platformActivity` (e.g. "RECONNAISSANCE", "INTERDICTION", "RTB", "PREPARING FOR LAUNCH"), `role` (e.g. "Team Member", "Commander") |
| **`provenance`** | `integrationName`, `dataType` (e.g. ADSB, Link16), `sourceId`, `sourceUpdateTime`, `sourceDescription` (a user's email for manual edits) |

#### Position and motion

| Component | Fields |
| --------- | ------ |
| **`location`** | `position` {lat, lon, `altitudeHaeMeters`, `altitudeAglMeters`, `altitudeAsfMeters` (above sea floor), `pressureDepthMeters`}; `velocityEnu` (m/s); `speedMps`; `acceleration`; `attitudeEnu` (quaternion). No MSL: convert EGM-96/08 to HAE. If both attitude and velocity are set, **attitude wins** for heading |
| **`locationUncertainty`** | `positionEnuCov` and `velocityEnuCov` (3×3 covariance, upper triangle); `positionErrorEllipse` {probability, semi-major/minor axis m, orientation °} |
| **`kinematics`** (preferred for tracks; use instead of `location`) | `kinematicsGeodetic` (WGS84 + ENU) or `kinematicsGeocentric` (ECEF): location, location/velocity covariance, velocity, acceleration, attitude, **`measurementTime`**. Multiple altitudes: HAE, ASF, below sea surface, pressure altitude (QNE), pressure AMSL (QNH), EGM96 AMSL, AGL (QFE), each with a provenance: radar altimeter, laser altimeter, barometer, terrain conversion, GNSS, sonar, user input, INS |
| **`dimensions`** | `lengthM` |
| **`routeDetails`** | `destinationName`, `estimatedArrivalTime` |
| **`orbit`** | `orbitMeanElements` (CCSDS 502.0-B-3 style): metadata (originator, TEME frame, SGP4 theory), Keplerian elements (epoch, semi-major axis, mean motion, eccentricity, inclination, RAAN, arg. of pericenter, mean anomaly), TLE parameters (NORAD ID, B*, mean-motion derivatives…) |

#### Tracking and fusion

| Component | Fields |
| --------- | ------ |
| **`tracked`** | `trackQualityWrapper` (0–15), `sensorHits`, `numberOfObjects` (strength range, Link16 style e.g. "Strength: 4-5"), `radarCrossSection` (dBsm), `lastMeasurementTime`, `lineOfBearing` (bearing-only tracks with no 3D position yet) |
| **`correlation`** | Fuses N entities into one. `primary` {secondaryEntityIds}, `secondary` {primaryEntityId}, `membership` {correlationSetId, primary/non-primary}, `decorrelation` {all, or specific entities}. Metadata: **type** `MANUAL` or `AUTOMATED`, **replication** `LOCAL` or `GLOBAL`. A manual decorrelation outranks automated correlators, so they can't re-merge tracks an operator split |
| **`relationships`** | `relationships[]` {relatedEntityId, relationshipId, type}: **`trackedBy`** (which sensors are tracking it, last measurement), **`activeTarget`** (sensor → target being prioritised by a robot), **`groupChild` / `groupParent`** (entity groups), **`mergedFrom`** |

#### Sensors, signals and payloads

| Component | Fields |
| --------- | ------ |
| **`sensors`** | `sensors[]`: `sensorId` (e.g. COMINT, LWIR), **type** `RADAR`, `CAMERA`, `TRANSPONDER`, `RF`, `GPS`, `PTU_POS`, `PERIMETER`, `SONAR`; **operational state** `OFF`, `NON_OPERATIONAL`, `DEGRADED`, `OPERATIONAL`, `DENIED`; `lastDetectionTimestamp`; RF config (frequency/bandwidth ranges); **`fieldsOfView[]`** {projected ground frustum (4 corners), projected centre ray, centre-ray pose, horizontal/vertical FOV (rad), range (m), **mode** `SEARCH`, `TRACK`, `WEAPON_SUPPORT`, `AUTO`, `MUTE`}. Multiple simultaneous FOVs per sensor (e.g. radar search plus track beams) |
| **`signal`** | Centre frequency ± σ, frequency range, bandwidth, SNR, RSSI (dBm), `lineOfBearing` {angle of arrival pose plus bearing/elevation covariance, range estimate, max range}, `fixed`, `emitterNotations[]` (with confidence), pulse width, PRI, **scan characteristics** (circular, sector, conical, raster, agile beam, lobe switching… 16 types) plus scan period |
| **`transponderCodes`** | Mode 1, 2, 3 (ATC squawk), Mode 4 interrogation result, Mode 5 (code, platform ID, interrogation result), Mode S (ID, ICAO 24-bit address), Mode C altitude (ft) |
| **`payloads`** | `payloadConfigurations[]` {capabilityId, quantity, effectiveEnvironment[] (air/surface/subsurface/land/space), operational state `OFF`, `NON_OPERATIONAL`, `DEGRADED`, `OPERATIONAL`, `OUT_OF_SERVICE`, `UNKNOWN`, description} |

#### Health, power and logistics (assets only)

| Component | Fields |
| --------- | ------ |
| **`health`** | **connectionStatus** `ONLINE`/`OFFLINE`, set automatically: online on each update, **offline after 1 minute** with no updates. **healthStatus** `HEALTHY`, `WARN`, `FAIL`, `OFFLINE`, `NOT_READY` (a roll-up). **`components[]`** per-subsystem health (id, name, health, messages[], updateTime); the docs say to report at least one, e.g. battery. **`activeAlerts[]`** {alertCode, description, **level** `ADVISORY`/`CAUTION`/`WARNING`, activatedTime, activeConditions[]}. Only active alerts are listed; clear them when resolved |
| **`powerState`** | Map of power sources → {status `UNKNOWN`, `NOT_PRESENT`, `OPERATING`, `DISABLED`, `ERROR`; type `GAS`/`BATTERY`; level {capacity, remaining, **percentRemaining**, voltage, current, **runTimeToEmptyMins**, fuel consumption L/s}; messages[]; offloadable} |
| **`supplies`** | `munitions[]` {id, name, quantity}; `fuel[]` {gallons on hand, max authorised, operational requirement, reported date, per-fuel classification, source} |

#### Grouping, scheduling and tasking

| Component | Fields |
| --------- | ------ |
| **`groupDetails`** | `team` {entityId, members[]} — a taskable team of agents; `echelon` (Army: fire team → squad → platoon → company → battalion → regiment → brigade → division → corps → army); `platformSubcomponents` (a platform and its sub-systems, e.g. a radar) |
| **`schedules`** | `schedules[]` {scheduleId, **type** `ZONE_ENABLED` / `ZONE_TEMP_ENABLED`, windows[] {Quartz **cron expression** (UTC), durationMillis}} — e.g. a zone that's only active on weekdays from 07:00 |
| **`taskCatalog`** | `taskDefinitions[]` {`taskSpecificationUrl`: `type.googleapis.com/<pkg>.<Message>`}. An asset can only be assigned tasks its catalog advertises |

#### Geo-entities and display

| Component | Fields |
| --------- | ------ |
| **`geoShape`** | `point`, `line` (positions[]), `polygon` (rings[]: the first is exterior, the rest are holes; each ring has ≥ 4 points with the last equal to the first; per-point `heightM` extrusion; `isRectangle` hint), `ellipse` (semi-axes, orientation, `heightM` → elliptic cylinder; a circle is equal axes), `ellipsoid` (forward/side/up axes) |
| **`geoDetails`** | **type** `GENERAL`, `HAZARD`, `EMERGENCY`, `ENGAGEMENT_ZONE`, `CONTROL_AREA`, `BULLSEYE`, `ACM`. **controlArea.type** `KEEP_IN_ZONE`, `KEEP_OUT_ZONE`, `DITCH_ZONE`, `LOITER_ZONE`. **acm** {`LANDING_ZONE`, description}. **visualDetails** {fillColor, lineColor as RGBA} |
| **`visualDetails`** | `rangeRings` {min/max distance m, ringCount, ringLineColor} |
| **`media`** | `media[]` {itemIdentifier, **type** `IMAGE` / `VIDEO` / `INVALID` (other files), relativePath} — thumbnails, live video and attached files |
| **`overrides`** | Read-only record of overrides (see 2.6) |

### 2.6 Entity overrides (operator edits on entities you don't own)

- `PUT /api/v1/entities/{id}/override/{fieldPath}` sets one overridable field; `DELETE` on the same path clears it.
- Overrides are eventually consistent and **last writer wins**. Each records requestId, fieldPath, masked value,
  provenance, timestamp, and **status** `APPLIED`, `PENDING`, `TIMEOUT`, `REJECTED` or `DELETION_PENDING`.
- **Type** `LIVE` or `POST_EXPIRY`: overrides can persist after an entity expires.
- Canonical uses in the docs: an operator re-classifying disposition (e.g. → `HOSTILE`), attaching media
  (thumbnails, manifests, video) to someone else's track, and manual correlation.

### 2.7 Reading the COP

| Method | Behaviour |
| ------ | --------- |
| **GetEntity** | Fetch one entity by ID |
| **StreamEntities** (REST SSE) | Sends PREEXISTING entities, then CREATE/UPDATE/DELETE live. Options: `heartbeatIntervalMS` (default 30 s), `preExistingOnly` (snapshot then close), `componentsToInclude` (bandwidth trimming), **`filter`** (expression tree; an entity that starts matching arrives as CREATE, one that stops matching as DELETE). Resumes automatically after short disconnects |
| **StreamEntityComponents** (gRPC) | The same, with advanced filtering and **rate limiting** for high-volume feeds |
| **Poll entity events** (REST long-poll) | Session-token long poll: batches of 1–2000 (default 100), held for up to 5 min. The session is killed if it falls > 3× the entity count behind |

**Filter language (`Statement`)** — a boolean expression tree:

- Operators: `and`, `or`, `not`, `list` (`ANY_OF` over repeated fields such as `sensors.sensors`), `predicate`.
- Predicate = `{fieldPath} {comparator} {value}`. Comparators: `MATCH_ALL`, `EQUALITY`, `IN`, `<`, `>`, `<=`, `>=`,
  **`WITHIN`** (inside a polygon), `EXISTS`, case-insensitive equality / IN, `RANGE_CLOSED`.
- Value types: boolean, numeric, string, enum (integer), timestamp, **bounded shape (polygon)**, **position**,
  **heading (0–360)**, list, range.
- Example from the docs: "entity is hostile AND is an air vehicle", or "any sensor with id X that is OFF".

### 2.8 Publishing patterns

- **PublishEntity** (REST/gRPC unary): validated, with an error response. Suited to assets that update periodically.
- **PublishEntities** (gRPC client stream): high throughput with no validation feedback, and messages can be lost if
  the stream drops. Use it at ≥ 1 Hz or for many tracks (radar, passive sensors).
- **Heartbeat pattern**: republish every few seconds with an `expiryTime` a few minutes out, so the entity
  disappears on its own if the publisher dies.
- **Heading from velocity**: yaw = `atan2(vN, vE)`, quaternion `z = sin(yaw/2)`, `w = cos(yaw/2)`.

---

## 3. Tasks — command and control

### 3.1 Concepts

- A **task** is a deliberate, sequential action an operator executes on an asset or team of assets.
- A **taskable agent** is any asset, group, service or human that can accept tasks.
- **Task Manager** routes tasks, persists them across the mesh, and holds the latest status for the whole COP.
- Tasks suit work that needs a UI representation, asynchronous status and delivery guarantees. The docs contrast this
  with simple configuration ("settings").

### 3.2 Task model

| Field | Notes |
| ----- | ----- |
| `version` {taskId, `definitionVersion`, `statusVersion`} | Optimistic concurrency: updates carrying a stale `statusVersion` are rejected |
| `specification` (`google.protobuf.Any`) | The typed task payload, e.g. `type.googleapis.com/org.example.reconnaissance.v1beta.Objective` |
| `description` | Free text, up to 4096 characters (`displayName` is deprecated) |
| `createdBy`, `lastUpdatedBy` (Principal) | Audit trail |
| `relations` {`assignee` Principal, `parentTaskId`} | Routing plus **sub-task hierarchy** |
| `status` (TaskStatus) | See 3.4 |
| `initialEntities[]` {entity, snapshot} | Entities handed to an entity-aware task (an objective, a keep-in zone…) |
| `isExecutedElsewhere` | Mirror a task from an external system without triggering execution |
| `deliveryConstraints` {`deliverAfter`, `deliverBefore`, `requireAcknowledgement`} | When Lattice may deliver it |
| `executionConstraints` {`startAfter`, `completeBefore`} | When the agent may execute it |
| `retryStrategy` {fixedRetry interval, default 5 s} | Re-delivery to assets with intermittent links; needs `deliverBefore` |
| `deliveryState` {status `DELIVERED`, `PENDING_EXECUTE`, `PENDING_CANCEL`, `PENDING_COMPLETE`; error `UNAVAILABLE`, `TIMEOUT`, `REJECTED`, `NOT_ACKNOWLEDGED`} | Delivery is tracked separately from execution |
| `scheduledTime`, `createTime`, `lastUpdateTime` | Timing |
| `replication.staleTime`, `owner.entityId` | Mesh replication / write ownership |

**Principal** (who created, owns or is assigned a task): `system` {serviceName, entityId, managesOwnScheduling},
`user` {userId}, `team` {entityId, members}, and `onBehalfOf` (one principal acting for another — e.g. a gateway
routing to several agents).

### 3.3 Task catalog and custom task definitions

- Agents advertise tasks in the entity's `taskCatalog`; the UI only offers tasks an asset advertises.
- Tasks are **Protobuf messages** published to the **Lattice Schema Registry** (see 6.6). Packages are named
  `org.repository.package.version` (`v1`, `v1alpha`, `v2beta`…).
- Complexity ranges from a **simple toggle** (sensor on/off), through **entity-targeted** (track entity X), to
  **complex missions** (waypoints, speed limits, sensor config, priority).
- Documented examples: `Objective` (oneof `entity_id` or `lla` point), `VisualId`, `Orbit` (sample app), a
  flight-pattern mission (`FLIGHT_PATTERN_ORBIT`, `GRID`, `SECTOR_SEARCH`), track-entity, and camera `Start`/`Stop`.
- Task status sub-messages follow conventions: `progress` from `tasks/v*/progress`, `result` from `tasks/v*/result`,
  `estimate` from `tasks/v*/estimates`.
- Best practices: wrapper types for optional numbers, reserve enum value 0 as `INVALID`/`UNSPECIFIED`, document every
  field, start with `v1alpha`/`v1beta`.

### 3.4 Task lifecycle

Full status enum:

```
STATUS_CREATED → STATUS_SCHEDULED_IN_MANAGER → STATUS_SENT → STATUS_MACHINE_RECEIPT → STATUS_ACK
→ STATUS_WILCO → STATUS_EXECUTING ⇄ STATUS_WAITING_FOR_UPDATE → STATUS_DONE_OK | STATUS_DONE_NOT_OK

Side states: STATUS_REPLACED · STATUS_CANCEL_REQUESTED · STATUS_COMPLETE_REQUESTED · STATUS_VERSION_REJECTED
```

| Stage | Who sets it | Meaning |
| ----- | ----------- | ------- |
| `CREATED` | Lattice | Task created |
| `SCHEDULED_IN_MANAGER` | Lattice | Held for a delivery/execution window |
| `SENT` | Lattice | Delivered to the agent |
| `MACHINE_RECEIPT` | Agent | The software received it |
| `ACK` | Agent | Acknowledged |
| `WILCO` | Agent | "Will comply" — it intends to execute |
| `EXECUTING` | Agent | Actively executing; can report `progress`, `estimate`, `allocation.activeAgents[]`, `startTime` |
| `WAITING_FOR_UPDATE` | Agent | Paused, awaiting input |
| `DONE_OK` | Agent | Success (terminal; can report `result`) |
| `DONE_NOT_OK` | Agent | Failed (terminal) with `taskError` |
| `REPLACED` | Lattice | Superseded by another task |

**TaskError codes:** `CANCELLED`, `REJECTED`, `TIMEOUT`, `FAILED`, plus a message and `errorDetails` (Any).

**Rejection:** an agent validates parameters before executing and can refuse with `DONE_NOT_OK` + `ERROR_CODE_REJECTED`.

### 3.5 Operator actions on tasks

| Action | Behaviour |
| ------ | --------- |
| **Create** | Assign to a principal (`relations.assignee`). REST validates against JSON Schema downloaded from the registry; gRPC uses generated types |
| **Cancel** | If not yet sent: cancelled at once (`DONE_NOT_OK` + `CANCELLED`). If sent: routed to the agent, which **accepts** (`DONE_NOT_OK` + `CANCELLED`) or **rejects** (keeps its status and attaches `ERROR_CODE_REJECTED` with a reason) |
| **Complete** | The operator requests completion; the agent receives a `CompleteRequest` and finishes with `DONE_OK` or `DONE_NOT_OK` |
| **Query** | Filter by parent task (exclusive of other filters), status (inclusive/exclusive), update-time range; paginated |
| **Stream** (SSE) | Existing non-terminal tasks, then live events (`CREATED`, `UPDATE`, `PREEXISTING`). Filters: task type (exact URLs or prefix), assignee, status, parent, `updateStartTime`, `excludePreexistingTasks`, per-task `rateLimit` (≥ 250 ms), heartbeat |

### 3.6 Agent side

- **StreamAsAgent** (REST SSE) / **ListenAsAgent** (gRPC long-poll, up to 5 min): filtered by `agentSelector.entityIds`
  and delivers `executeRequest`, `cancelRequest` and `completeRequest`.
- Heartbeats: default 30 s, minimum 1 s; a missing heartbeat means a dead link, so reconnect. Delivery isn't
  acknowledged unless `requireAcknowledgement` is set.
- Update status with `UpdateTaskStatus`, incrementing `statusVersion` each time.

---

## 4. Video

| Feature | Detail |
| ------- | ------ |
| **Ingress protocols** | **RTSP** (Lattice pulls from an `rtsp://` URL), **SRT** (producer pushes to the returned URL + `sessionId`; optional passphrase gives **AES** encryption), **MPEG-TS** over UDP (Lattice allocates a port; edge/closed networks only) |
| **IngressStream** | `ingressId` (caller-supplied or GUID), `title` (≤ 64 chars, required), status, createdAt, updatedAt, `egressIds[]`; replicated across the deployment |
| **Stream status** | `LIVE`; `INACTIVE` (no frames for > 10 s); `UNAVAILABLE` (unknown/initial); `ARCHIVED` (stopped, still retrievable) |
| **Entity association** | Add a `MediaItem` {type `MEDIA_TYPE_VIDEO`, id = ingressId} to the asset's `media`, applied via override on `media.media`. Operators select the asset to watch the live feed |
| **Management** | List (only active streams; page size 50, max 100, token pagination), Get, Delete (= **archive**; also clear the media reference). The integration owns stream lifecycle: persist `ingressId` and reuse it on reconnect rather than creating duplicates |
| **Egress** | Re-publish a live ingress stream to downstream consumers over **RTSP or SRT** (create/list/get/delete egress streams) |
| **Camera asset pattern** | `TEMPLATE_ASSET` + platform `CAMERA` + EO sensor with FOV, republished every 5 s with a 5-minute expiry |

---

## 5. Objects — distributed files

| Feature | Detail |
| ------- | ------ |
| **What** | Any binary file under 1 GiB: track thumbnails, vessel/flight manifests (CSV), mission plans |
| **Distribution** | A CDN instance on every mesh node. Lookup goes local cache → same-layer peers → next layer up, caching on the way |
| **Upload** | `POST /objects/{path}` with an optional `Time-To-Live` (ns; default ~90 days) and `Distribution-Mode: force` (push to every node, size-limited) |
| **Path rules** | `A-Z a-z 0-9 . _ - /` only |
| **Metadata** | `HEAD` returns size, **SHA-256 checksum**, last-modified and expiry |
| **Download** | Optional `zstd` compression and an RFC 9218 `Priority` header |
| **List** | Prefix filter, `sinceTimestamp`, pagination, `allObjectsInMesh` (otherwise local node only) |
| **Delete** | Permanent; the integration must also remove the entity `media` reference |
| **Entity linking** | Override `media` with `MEDIA_TYPE_IMAGE` (shown as a thumbnail in the entity panel), or append extra items (e.g. a CSV manifest as `MEDIA_TYPE_INVALID`) |

---

## 6. Platform, SDK and developer tooling

### 6.1 Protocols

| | REST | gRPC |
| - | ---- | ---- |
| Languages | Python, TypeScript, Java, Go (+ Rust) | 16 languages via Buf plugins |
| APIs | Entities, Tasks, Objects, Video | Entities, Tasks (no Objects) |
| Streaming | SSE with component and filter options | Server/client streaming, advanced filters, rate limits |
| Retries | Built in for 5xx/408/409/429: exponential 1 s → 60 s, ±20% jitter, 2 retries, honours `Retry-After` | None — implement your own |
| Size | JSON (~2 Mbps for 50 drones at 10 Hz) | Protobuf (~1.3 Mbps, 30–50% smaller) |
| Browser | Good | Weak |

The docs recommend **REST for web C2 dashboards** (poll every ~1–5 s, create tasks on interaction) and **gRPC for
high-rate edge telemetry**; many systems mix both.

### 6.2 Authentication

- **Environment token:** a long-lived static bearer token; rotate it before expiry.
- **OAuth 2.0 client credentials** (beta): `POST /api/v1/oauth/token` returns a short-lived token (30 min in
  Sandboxes). REST SDKs refresh it automatically; gRPC refreshes it manually with a ~5 min buffer.
- **Sandboxes** also need the `anduril-sandbox-authorization` header.

### 6.3 Reliability

- Classify errors before retrying. **Retryable:** 404 (eventual consistency), 408, 409, 429, 5xx, transport errors;
  gRPC `UNAVAILABLE`, `DEADLINE_EXCEEDED`, `RESOURCE_EXHAUSTED`, `INTERNAL`, `ABORTED`, `UNKNOWN`, `NOT_FOUND`.
- **Terminal:** 400, 401, 403, 413; `INVALID_ARGUMENT`, `PERMISSION_DENIED`, `UNAUTHENTICATED`,
  `FAILED_PRECONDITION`, `ALREADY_EXISTS`.
- Don't stack retries: set the SDK's `max_retries=0` when you wrap calls in your own retry utility.

### 6.4 Offline / air-gapped

- Trust an Anduril-issued private CA (`LATTICE_CA_CERT_PATH`) with full TLS verification. Skipping verification
  (`SKIP_TLS_VERIFY`) is for development only.

### 6.5 Lattice Sandboxes

- Free, isolated, simulated environments with unlimited API calls. Sign-in is Okta with passkey MFA.
- Limits: 2 concurrent environments, 12 h lifetime, 2 h idle timeout.
- Simulated fixtures include `Demo-Sim-Asset1` (a taskable asset), `adsbEntity`, and a vessel called `N113PF`.

### 6.6 Lattice Schema Registry (LSR)

- A Buf-based Protobuf registry with organisations, members/admin roles, and private (default) or public repositories.
- Publish with `buf push`; schemas propagate to Sandboxes within 15 min.
- **Breaking-change detection is enforced** on every package, even alpha. To break compatibility, cut a new version
  directory (`v1` → `v2alpha`).
- Generates JSON Schema (for REST validation) and language bindings. CI tokens are supported. No ITAR or classified
  content.

### 6.7 Versioning and API lifecycle

- SDKs use semver; the previous major version gets 6 months of security fixes. v2 moved from gRPC-generated clients to
  REST-generated ones.
- API stages: **Preview** (stable but not in every environment), **Beta** (`v2beta` in the path or namespace),
  **GA**, **Deprecated**.

### 6.8 Sample apps (reference integrations)

| Sample | Shows |
| ------ | ----- |
| Raspberry Pi camera | Asset with EO sensor + FOV, SRT live video, 1 Hz publishing, health reporting, custom `Start`/`Stop` tasks |
| Entity visualizer | A web map of every entity in the environment |
| Auto-reconnaissance | Publishes an SPI track, a taskable asset with an `Orbit` task, and an automation that **watches the COP and auto-tasks** the asset |
| Objects CLI | Upload with TTL, download, metadata, prefix list, delete |
| AIS integration | Replays U.S. Coast Guard AIS vessel data as moving surface-vessel entities (gRPC and REST) |
| Entity thumbnail | Upload an image and link it as a track thumbnail |

### 6.9 AI tooling

- Official "Lattice SDK skills" plugin for coding agents (Codex, `npx skills`), using progressive disclosure and
  evaluated on an internal agent benchmark.

---

## 7. Operator UI surfaces referenced in the docs

These are the operator-facing behaviours the guides show or imply:

| UI surface | Behaviour |
| ---------- | --------- |
| **Entity Explorer** | Searchable table of all entities with an Entity ID column; search by `aliases.name`; opens a detail page |
| **Entity detail / panel** | Location, name and all components; **thumbnail** from media (click to expand); **live video** for camera assets |
| **Assets panel** | List of friendly assets; select one → **Task** → pick from its catalog |
| **Task Details panel** | Form generated from the task schema (e.g. pick a target entity or a lat/lon/alt point) → **Execute Task** |
| **Track panel** (example C2 app) | Search tracks by name; thumbnails |
| **Object Explorer** | Search objects by path and download them |
| **Map rendering** | Platform-type icons, MIL-STD-2525C symbols, disposition colouring, sensor FOV frustums and beams per mode, range rings, geo shapes with fill/line colours and extrusion, uncertainty ellipses, lines of bearing |
| **Status cues** | Online/offline (1 min timeout), health roll-up, per-component health, advisory/caution/warning alerts, simulated/exercise/emergency flags, starred entities |

---

## 8. Scorecard

### Entities / COP

| # | Feature | Lattice reference | Ours |
| - | ------- | ----------------- | ---- |
| E1 | Friendly assets on a map with position, altitude, heading, speed | `location`, `TEMPLATE_ASSET` | ✅ |
| E2 | Asset kinds and icons by platform type | `ontology.platformType` (10+ types) | 🟡 air/sea/ground only |
| E3 | Disposition / environment / nationality and colour coding | `milView` | ✅ disposition (no environment / nationality) |
| E4 | Tracks (non-friendly detected objects) | `TEMPLATE_TRACK` | ✅ |
| E5 | Sensor points of interest | `TEMPLATE_SENSOR_POINT_OF_INTEREST` | ✅ marked by sensors, TAK users and operators; investigated, made a track or dismissed |
| E6 | Signals of interest with lines of bearing | `TEMPLATE_SIGNAL_OF_INTEREST`, `signal` | ✅ RF receivers' lines of bearing, crossing bearings locate a signal, which can become a track |
| E7 | Geo-entities: point, line, polygon, ellipse, ellipsoid | `TEMPLATE_GEO`, `geoShape` | 🟡 polygon + circle, drawn by the operator |
| E8 | Control areas: keep-in, keep-out, loiter, ditch; hazard/engagement/bullseye/landing zone | `geoDetails` | 🟡 keep-in, keep-out, loiter + watch, with breach alerts |
| E9 | Entity expiry / staleness and delete handling | `expiryTime`, `isLive`, events | ✅ tracks stale at 5 s, drop at 30 s |
| E10 | Online/offline connection status (1 min timeout) | `health.connectionStatus` | ✅ 60 s timeout, last heard, orders refused |
| E11 | Health roll-up plus per-component health | `health.healthStatus`, `components` | ✅ battery, datalink, sensor, mobility |
| E12 | Active alerts (advisory / caution / warning) | `health.activeAlerts` | ✅ zone and asset-health alerts, three levels, acknowledge |
| E13 | Power: percentage, runtime-to-empty, voltage | `powerState` | 🟡 battery % and runtime; no voltage |
| E14 | Fuel and munitions | `supplies` | ✅ fuel in power, munitions by type, spent by Engage as each role says; running low is a problem |
| E15 | Sensor list with type and operational state | `sensors` | ✅ one sensor per asset: operational / degraded / off |
| E16 | Sensor field-of-view frustums (search/track modes) | `sensors[].fieldsOfView` | 🟡 ground disc or wedge that drives sensing; no modes |
| E17 | Range rings | `visualDetails.rangeRings` | ✅ the selected asset's weapon reach and return range; a threat's range on every screen |
| E18 | Location uncertainty ellipses | `locationUncertainty` | ✅ a 95% ellipse per track and located signal, growing while unseen |
| E19 | Velocity / attitude vectors | `velocityEnu`, `attitudeEnu` | 🟡 heading only |
| E20 | Track quality, sensor hits, RCS, strength | `tracked` | 🟡 quality + hits |
| E21 | Track correlation / decorrelation (manual and automated) | `correlation` | 🟡 manual merge and split, suggested merges; no automatic correlator |
| E22 | Relationships: tracked-by, active target, groups | `relationships` | 🟡 tracked-by |
| E23 | Teams / echelons (task a group) | `groupDetails` | ✅ teams of assets shared by every operator, given one order split between them |
| E24 | Threat and high-value-target flags | `targetPriority` | ✅ threat and high value, on the list, panel and map; no priority numbers or HVT lists |
| E25 | Simulated / exercise / emergency / starred indicators | `indicators` | ✅ all four: simulated from the publisher; star, exercise and emergency set by any operator (shared); emergency also from a 7500/7600/7700 squawk, raising a warning |
| E26 | Classification banners and per-field markings | `dataClassification` | ❌ |
| E27 | Activity and role text ("RECONNAISSANCE", "RTB") | `status` | 🟡 free-text `task` string |
| E28 | Alternate IDs (callsign, MMSI, Link16, NORAD…) | `aliases.alternateIds` | ✅ serial, ICAO, flight id, TAK uid, Lattice id, Link 16; every one searchable |
| E29 | Transponder codes (IFF modes 1–5, S, C) | `transponderCodes` | ✅ our aircraft's own codes; air tracks interrogated (Mode 3/A, 5, S): IFF suggests, a friend's Mode 5 refuses Engage; modes 1, 2, 4 carried, not shown |
| E30 | MIL-STD-2525C symbology | `symbology` | ✅ a map setting: every asset and track its 2525C symbol in the lit-mark style; a TAK or Lattice symbol kept |
| E31 | Route / destination / ETA | `routeDetails` | 🟡 task target + remaining distance; no ETA |
| E32 | Scheduled zones (cron windows) | `schedules` | ❌ |
| E33 | Orbital objects (TLE / Keplerian) | `orbit` | ❌ |
| E34 | Operator overrides of others' entities (e.g. re-classify) | Override API | ✅ classify, flag, merge and split tracks, each showing who and when |
| E35 | Provenance shown (source, last update) | `provenance` | 🟡 source on entities from TAK and Lattice |
| E36 | Entity search / explorer | Entity Explorer | 🟡 search in the asset, track and zone lists; no explorer table of everything |
| E37 | Filtered views (e.g. hostile air only, inside an area) | `Statement` filter | ✅ words that all must match, zone names for inside; the track filter applies to the map |
| E38 | Multiple altitude references (HAE / AGL / MSL) | `position`, `kinematics` | 🟡 a single alt, terrain-sampled |

### Tasks

| # | Feature | Lattice reference | Ours |
| - | ------- | ----------------- | ---- |
| T1 | Assign a task to an asset from the UI | CreateTask, Assets panel → Task | ✅ move-to |
| T2 | Ack handshake (sent → wilco → executing → done) | `STATUS_*` | ✅ simplified (no machine-receipt / ack) |
| T3 | Per-asset task catalog (only show valid tasks) | `taskCatalog` | ✅ per-kind catalog; the menu lists only it |
| T4 | Multiple task types (orbit, grid / sector search, investigate entity, sensor on/off) | Custom task definitions | ✅ move to, hold, orbit, search, investigate, return to base (no sensor on/off) |
| T5 | Entity-targeted tasks (task against a track or zone) | `Objective.entity_id`, `initialEntities` | ✅ investigate a track, search a zone |
| T6 | Schema-driven task form | Task Details panel | 🟡 a menu driven by the task definitions, not a form |
| T7 | Cancel task (with agent accept/reject) | CancelTask | ✅ stop; the asset accepts or refuses |
| T8 | Operator-requested completion | CompleteRequest | ✅ stopping a continuous order completes it |
| T9 | Failure / rejection with a reason | `DONE_NOT_OK` + `TaskError` | ✅ failed, rejected and cancelled, each with a reason |
| T10 | Progress, estimate and result reporting | `status.progress/estimate/result` | 🟡 remaining distance |
| T11 | Superseded tasks | `STATUS_REPLACED` | ✅ kept in history as Replaced |
| T12 | Sub-tasks / parent tasks | `relations.parentTaskId` | ✅ a team's order over one share per member, status rolled up |
| T13 | Team assignment / multiple active agents | `Principal.team`, `allocation` | ✅ search strips, spaced orbits, spread move-tos; members that can't are left out |
| T14 | Scheduled delivery / execution windows | Delivery / execution constraints | ✅ start and end times, kept by the asset's node; delivery deadlines (step 1) |
| T15 | Delivery state and retries for disconnected assets | `deliveryState`, `retryStrategy` | ✅ held as pending by the asset's node or the operator's, resent, deadline by order type |
| T16 | Task history / query (by status, time) | QueryTasks | 🟡 task table searched by number, order, asset, status and who; no time range |
| T17 | Author / audit trail (who created, last updated) | `createdBy`, `lastUpdatedBy` | ✅ each order's history: who gave, delivered, stopped, replaced it and each step, clock-ordered, same on every node |
| T18 | Automation: watch the COP → auto-task | Auto-recon sample | ✅ rules on zones: a track entering sends the nearest asset to investigate |

### Video, objects and platform

| # | Feature | Lattice reference | Ours |
| - | ------- | ----------------- | ---- |
| V1 | Live video feed per camera asset | Video ingress + `media` | ✅ WebRTC from MediaMTX, any RTSP camera plugs in; placeholder feeds until then |
| V2 | Stream status (live / inactive / archived) | `StreamStatus` | 🟡 live and inactive; no archive |
| O1 | Entity thumbnails (click to expand) | Objects + `MEDIA_TYPE_IMAGE` | ✅ stills on tracks from the object store, fetched across the mesh; placeholder camera |
| O2 | File attachments on entities (manifests, plans) | Objects + `media` | ❌ |
| O3 | Object explorer | Object Explorer | ❌ |
| P1 | Real-time push updates (stream with heartbeat, reconnect) | StreamEntities / StreamTasks | ✅ the node's WebSocket stream, 5 s heartbeat, reconnects |
| P2 | Connection / data-link health indicator | Heartbeats | ✅ top bar counts links down |
| P3 | Lattice SDK integration (talk to a real or Sandboxes environment) | REST SDK (TypeScript) | 🟡 the gateway mirrors the picture to Lattice; tried only against a stand-in |
| P4 | Auth, TLS, retries, schema registry | §6 | — (not counted; the mesh has mTLS, signed commands and revocation) |

**Tally:** ✅ 40 · 🟡 19 · ❌ 5 of 64 operator-relevant features, after item 12 (✅ 36 · 🟡 20 · ❌ 8 after item 11; ✅ 31 · 🟡 20 · ❌ 13 after item 8; ✅ 30 · 🟡 20 · ❌ 14 after item 8 step 5; ✅ 29 · 🟡 20 · ❌ 15 after item 8 step 4; ✅ 26 · 🟡 21 · ❌ 17 after item 8 step 3; ✅ 26 · 🟡 20 · ❌ 18 after item 8 step 2; ✅ 25 · 🟡 20 · ❌ 19 after item 8 step 1; ✅ 24 · 🟡 20 · ❌ 20 after item 6; ✅ 22 · 🟡 19 · ❌ 23 after item 5; ✅ 19 · 🟡 18 · ❌ 27 after the node core; ✅ 18 · 🟡 17 · ❌ 29 after item 4; ✅ 13 · 🟡 20 · ❌ 31 after item 3; ✅ 6 · 🟡 20 · ❌ 38 after item 2; ✅ 6 · 🟡 18 · ❌ 40 after item 1; ✅ 3 · 🟡 15 · ❌ 46 at the start).

---

## 9. Suggested roadmap

Grouped so each step builds on the last, and ordered by how much each makes the app read as a real C2 picture.

1. ✅ **The adversary picture: tracks + disposition** (E3, E4, E20, E9) — done, see [ADVERSARY_PICTURE_PLAN.md](../items/01-adversary-picture/ADVERSARY_PICTURE_PLAN.md). Assets' sensors create tracks when something
   enters range; colour everything by disposition; tracks age out when no longer sensed.
2. ✅ **Zones** (E7, E8) — done, see [ZONES_PLAN.md](../items/02-zones/ZONES_PLAN.md). Draw keep-in, keep-out and loiter zones; show breaches as alerts.
3. ✅ **Real tasking vocabulary** (T3, T4, T5, T6, T7, T9). A per-asset catalog with Investigate track, Orbit, Grid
   search and Return to base; cancel with accept/reject; failure reasons. Done, see [TASKING_PLAN.md](../items/03-tasking/TASKING_PLAN.md).
4. ✅ **Asset health done properly** (E10–E13, E15, E16, P2) — done, see [HEALTH_PLAN.md](../items/04-asset-health/HEALTH_PLAN.md). Online/offline, component health, three-level alerts,
   power runtime, and real sensor FOV cones on the map.
5. ✅ **Operator decisions on tracks** (E24, E34, E21, E36, E37) — done, see [TRACK_DECISIONS_PLAN.md](../items/05-track-decisions/TRACK_DECISIONS_PLAN.md). Mark as threat or re-classify, merge/split tracks,
   search and filter the picture.
6. ✅ **Media** (O1, V1) — done, see [MEDIA_PLAN.md](../items/06-media/MEDIA_PLAN.md). Thumbnails on tracks, then a live video tile for camera assets.
7. **Connect to Lattice Sandboxes** (P1, P3). Swap the local simulator for the TypeScript REST SDK so the same UI runs
   against `Demo-Sim-Asset1` and simulated ADS-B traffic.

---

## Source pages

Guides: [Install](https://developer.anduril.com/guides/getting-started/set-up) ·
[Authenticate](https://developer.anduril.com/guides/getting-started/authenticate) ·
[Quickstart](https://developer.anduril.com/guides/getting-started/quickstart) ·
[Sandboxes](https://developer.anduril.com/guides/developer-tools/sandboxes) ·
[SDK skills](https://developer.anduril.com/guides/developer-tools/skills) ·
[Schema Registry](https://developer.anduril.com/guides/developer-tools/registry) ·
[Choose a protocol](https://developer.anduril.com/guides/best-practices/choose-a-protocol) ·
[Offline environments](https://developer.anduril.com/guides/best-practices/configure-certificates) ·
[Retry connections](https://developer.anduril.com/guides/best-practices/retry-connections) ·
[Entities overview](https://developer.anduril.com/guides/entities/overview) ·
[Watch entities](https://developer.anduril.com/guides/entities/watch) ·
[Publish entities](https://developer.anduril.com/guides/entities/publish) ·
[Tasks overview](https://developer.anduril.com/guides/tasks/overview) ·
[Define a task](https://developer.anduril.com/guides/tasks/define-a-task) ·
[Integrate an agent](https://developer.anduril.com/guides/tasks/integrate-an-agent) ·
[Command and operate](https://developer.anduril.com/guides/tasks/command-and-operate) ·
[Video overview](https://developer.anduril.com/guides/video/overview) ·
[Stream a video](https://developer.anduril.com/guides/video/stream-a-video) ·
[Manage streams](https://developer.anduril.com/guides/video/manage-streams) ·
[Objects overview](https://developer.anduril.com/guides/objects/overview) ·
[Upload](https://developer.anduril.com/guides/objects/upload) ·
[Download](https://developer.anduril.com/guides/objects/download) ·
[Manage objects](https://developer.anduril.com/guides/objects/manage) ·
[Sample apps](https://developer.anduril.com/samples/overview)

Reference: [The Lattice API](https://developer.anduril.com/reference/overview/overview) ·
[API lifecycle](https://developer.anduril.com/reference/overview/api-lifecycle) ·
[Migrate to v2](https://developer.anduril.com/reference/overview/versioning/migrating-to-v2) ·
[Publish entity (full Entity schema)](https://developer.anduril.com/reference/rest/entities/publish-entity) ·
[Override entity](https://developer.anduril.com/reference/rest/entities/override-entity) ·
[Stream entities](https://developer.anduril.com/reference/rest/entities/stream-entities) ·
[Poll entity events](https://developer.anduril.com/reference/rest/entities/long-poll-entity-events) ·
[Create task](https://developer.anduril.com/reference/rest/tasks/create-task) ·
[Update task status](https://developer.anduril.com/reference/rest/tasks/update-task-status) ·
[Query tasks](https://developer.anduril.com/reference/rest/tasks/query-tasks) ·
[Stream tasks](https://developer.anduril.com/reference/rest/tasks/stream-tasks) ·
[Stream as agent](https://developer.anduril.com/reference/rest/tasks/stream-as-agent) ·
[Listen as agent](https://developer.anduril.com/reference/rest/tasks/listen-as-agent) ·
[Cancel task](https://developer.anduril.com/reference/rest/tasks/cancel-task) ·
[Objects API](https://developer.anduril.com/reference/rest/objects/list-objects) ·
[Video API](https://developer.anduril.com/reference/rest/video/create-ingress-stream) ·
[OAuth token](https://developer.anduril.com/reference/rest/oauth/get-token)
