# An agent with any node

Roadmap item 10. The next piece of [ARCHITECTURE.md §17](../../architecture/ARCHITECTURE.md#17-agents-every-node-thinks), after
item 9 ([AGENT_PLAN.md](../09-agent/AGENT_PLAN.md)) built the agent beside the operator's node.

**Goal:** any node can have an agent, and the mesh uses it when it is there. An operator hands an asset a *job*
(intent and limits, not a sequence of orders), and the asset's own agent carries it out, on through a lost link,
reporting what it did when the link comes back. A team's job goes to one member's agent, which leads the others,
and another member takes over if the lead is lost.

**Optional, never integral (agreed 2026-11-02).** The compute on a vehicle is only just short of running a
capable model. Until it isn't, an agent on an asset is an option, never a dependency:

- A node runs the same with or without an agent. No flag, no agent, and nothing it does today changes.
- Nothing in the mesh assumes another node has one. Whatever can go to an agent has a plain path without one:
  ordinary orders, team orders split by the node, orders held while the link is down. A job is only offered where
  an agent can take it; where none can, the operator gives orders as today.
- Turning it on later is a flag and a qualified model, not new work: `c2-node --agent <model>`, and a card for that
  model in that role.
- When a node has an agent, the agent **goes with the node**: built and shipped with it, started, supervised and
  stopped by it. Not a separate script (`ensure-agent.mjs` goes).

**What's already there:** `c2-agent` (Rust, a client of its node's API as `CLIENT_ROLE_AGENT`, one per node) with
the operator's tools, jobs kept on disk, `wait_for`, a plan and limits the agent program holds (`limits.rs`),
modes, stop, standing down when a person takes over, and a qualification card per model by fingerprint
(Qwen3.5 4B: 13 of 15, Look). The node seats the agent (`AgentSeat`), refuses a Look agent's changes, holds a
Propose agent to asking, never lets an agent Engage, and files every change as "<agent> for <operator>". On the
mesh: nodes announce themselves every two seconds (`NodePresence`); orders go to the asset's home node, wait there
while its link is down, and carry a parent (`parent_task_id`, used by team orders) and a log with a `REPORT` kind;
team orders are split by the node (`team_orders.rs`). What's missing: the agent knows only its own node, the
mesh doesn't know which nodes have one, an agent's authority covers only operator asks on its own node, and the
demo has one asset node holding all six assets.

**Principles for the whole item:**

- **Jobs are orders.** A job handed to an asset is a task like any other (a new order type, `Job`), with one
  assignee and one owner, so it travels the way orders already do: to the asset's home node, held while the link is
  down, with a delivery deadline, an audit trail, a stop, and history at the gateway. The orders the asset's agent
  gives for it are its children (`parent_task_id`). Nothing new to keep in step across the mesh.
- **The node enforces, at the bottom.** An agent's authority comes from its card; what it may order comes from the
  job it holds. The node an order lands on checks both, whatever the agent says: an asset's agent orders its own
  asset only, other nodes' assets only when a job names them (step 6), never Engage, never outside the job's
  limits. The agent program holds the same limits first, so a refusal from the node is a bug, not a path.
- **Cut off is normal.** An asset's agent decides only what its job and authority already allow. When it would
  need a person and none can be reached, it holds the asset (an ordinary Hold) and waits, as a node without an
  agent does.
- **One program, one picture of authority.** The same `c2-agent` serves every role. Its role (from its node's
  certificate) chooses its tools and prompt; its card is for that model, role, prompt and tools, by fingerprint.
- **Never in the control loop.** Unchanged (§17): an asset's agent gives orders; the node and the MCU fly them.

It's split into six steps. Each ships something visible and leaves the app working. Qualification is re-run once
at the end (step 6), for both roles, as in item 11.

### Wire changes, all steps

- `peer.proto`, `NodePresence`: `AgentPresence agent = 8` (step 2), and `repeated string assets = 9`, the assets
  this node is home to (step 3).
- `api.proto`: `AgentPresence` gains `string node_id = 5`, `string role = 6`, `string doing = 7` (one line, "2 jobs
  · GOLF-7: orbit AO"), `uint32 score = 8` and `uint32 total = 9` from its card (step 2). `AgentAsk`,
  `AgentDecide` and `AgentSteer` gain `string node_id`, the agent they are for; empty means this node's (step 2).
  `ClientMessage` gains `Subscribe.agents`, to hear every node's presence (step 2).
- `peer.proto`: `AgentRelay { oneof { AgentRequest, AgentDecision, AgentSteer, AgentEvent, AgentJobs } }` as a
  `PeerMessage` body, sent to one node (step 2). Not durable: a conversation needs the link, a job doesn't.
- `task.proto`: `JobSpec job = 8` in `TaskSpec` (step 4): `string intent`, `AgentLimits limits`, `AgentMode mode`,
  `string conversation_id` (the operator's conversation it came from, if any), and for a team (step 6)
  `repeated string succession` (member asset ids, lead first). `TASK_TYPE_JOB`. `Task` gains nothing: the job's
  reports are `REPORT` log entries, its children carry `parent_task_id`.

---

## Steps

### Step 1 — The node runs its agent ✅

`c2-node --agent <model>` starts `c2-agent` beside it, keeps it running and stops it with the node. One build
ships both.

- **Flags on `c2-node`:** `--agent <model spec>` (as `c2-agent --model`: `claude:…`, `local:…`, `script:…`),
  `--agent-cards <dir>` (default: `cards` beside the binary, then `node/c2-agent/cards` in a checkout), and
  `--agent-dir <dir>` for its jobs and transcript (default: `agent/<db stem>/` beside `--db`, a folder git
  already ignores). No `--agent`, no
  agent: the node does exactly what it does today.
- **Finding the binary:** `c2-agent` next to `c2-node`'s own executable (`std::env::current_exe()`); one
  `cargo build` of the workspace builds both into `target/<profile>/`. Missing, the node logs once ("no c2-agent
  beside c2-node, so no agent") and runs without one; it never fails to start over its agent.
- **Supervision** (`c2-node/src/agent_proc.rs`): started once the client API listens, as a child process with
  `--supervised` (hidden: exit when stdin closes, plain log lines),
  `--node ws://127.0.0.1:<port>/api`, `--model`, `--cards`, `--jobs <dir>/jobs`, `--transcript
  <dir>/transcript.jsonl`. If it exits, it is started again after 2 s, doubling to at most 60 s while it keeps
  failing within a minute of starting (the `Backoff` shape the node already has), reset once it has run a
  minute. The node stops it on shutdown (Ctrl+C, SIGTERM) and kills it if the node dies: on Windows by putting it
  in a job object that closes with the node, elsewhere by `prctl(PR_SET_PDEATHSIG)` on Linux and a pipe the agent
  watches on other Unixes (stdin closed → exit). An agent never outlives its node.
- **Its output:** the agent's lines go to the node's log under `agent:`, so one console shows both.
- **The seat stays the node's:** the agent connects as today (`CLIENT_ROLE_AGENT`) and is seated as today; the
  supervisor only starts it. A hand-started agent (for qualification on a test mesh) still works where no
  `--agent` is given.
- **The demo:** `ensure-node.mjs` passes `--agent <model>` to ops-1, chosen as `ensure-agent.mjs` chose it today
  (`C2_AGENT_MODEL`, else Claude with a key, else the local model if Ollama is on this machine, starting its
  server), and nothing to the others yet. `ensure-agent.mjs` and its `agent` entry in `npm run dev` go. The
  Ollama check moves into a small `scripts/model.mjs` that `ensure-node.mjs` uses.
- **Docs:** the agent's README (`Running it`), ARCHITECTURE §17 (the node supervises its agent), PROGRESS'
  "Running it".

*As built (2026-11-03):* as designed, with one simplification: the agent exits when its node does through the stdin
pipe alone, on every OS, so there is no job object or `PR_SET_PDEATHSIG` (the pipe's write end is the node's only,
and the OS closes it however the node ends). tokio's `Child::wait` closes a child's stdin before waiting, which
told the agent at once that its node had stopped; the supervisor takes the handle and holds it instead.
`scripts/model.mjs` picks the model as `ensure-agent.mjs` did; `ensure-node.mjs` gives it to ops-1.

*Verified:* node tests (`tests/agent_proc.rs`: a program that exits is started again, with the wait growing; one
that runs is started once and stopped; a missing one doesn't stop the node; the default folder) and the full node
and agent suites. On a test node (`ops-t`, side-test build, `--agent script:…`): the agent was seated and its lines
appeared in the node's log as `agent: …`; killing the agent's process brought a new one within 4 s; killing the
node's process with `Stop-Process -Force` left no `c2-agent` of its own running. `scripts/model.mjs` picks
`local:qwen3.5:4b` here. **Not yet seen:** `npm run dev` itself, since the user's stack was running; it takes the
change the next time it starts.

*Out of scope:* restarting the node when its agent misbehaves; limiting the agent's memory or CPU (left to the OS:
a process boundary is the isolation §2.3 asks for).

*Done when:* `npm run dev` starts ops-1's agent through the node, with no `agent` process in `concurrently`;
killing the agent brings it back within seconds and the panel says so; stopping ops-1 leaves no `c2-agent` running
(checked in the process list); a node without `--agent`, or with no `c2-agent` beside it, starts as before.
Node tests: the supervisor restarts a script agent that exits and stops it with the node.

### Step 2 — Every node's agent, seen on the mesh ✅

Which nodes have an agent, its model, what it may do, and what it is doing; and the agent panel can talk to any of
them the operator may reach.

- **On the mesh:** each node puts its `AgentPresence` in its `NodePresence` every two seconds (absent: no agent).
  Every node keeps its peers' alongside `PeerInfo`; a peer that goes down takes its agent's presence with it.
  `doing` is the agent's own one-line summary, which it sends with its jobs (`AgentReport.jobs` already flows; the
  agent adds a summary line), cut to 60 characters by the node.
- **To clients:** `Subscribe.agents` brings every node's presence (this node's first, then peers by id) as
  `AgentPresence` events with `node_id`, and changes as they happen. The browser's existing presence becomes the
  first of a list.
- **Talking to another node's agent:** an ask, decision or steer with a `node_id` other than this node's goes over
  the mesh as an `AgentRelay` to that node, sealed and signed like any peer message, and is taken there as if its
  own operator had sent it, under the asker's mesh name (`ops-1/browser`). The far node checks the asker is an
  operator by its certificate's role. Events and jobs for an asker on another node come back the same way, to the
  asker's node, which passes them to the asker's clients. Unreachable, the ask is refused at once: "GOLF-7's node
  is out of reach" (conversations need the link; jobs, step 4, don't).
- **Which agents an operator may reach:** any node's whose role allows asks from an operator (every role); scope
  (`--scope-km`) doesn't hide agents. Who may *change* anything through one is the far agent's authority plus the
  far node's checks, as at home.
- **What the operator sees:**
  - **Agent panel header:** the agent name becomes a small dropdown (`Select.tsx`), one row per node with an
    agent, "ops-1 · claude-opus-5-5 · Act", "asset-2 · GOLF-7 · qwen3.5:4b · Look"; this node's first and the
    default. Rows for nodes out of reach are dimmed and not selectable. With one agent in the mesh, it reads as
    today. The panel shows the chosen agent's conversations only; each conversation remembers its agent.
  - **Assets list and inspector:** an asset whose node has an agent shows a small glyph in the name cell (the
    agent rail icon at 10 px, quiet grey; lit in the accent while one of its jobs runs). The inspector's header
    has an "Agent" row: model, authority and `doing`; clicking it opens the panel on that agent.
  - **Nothing on the map.** Presence is not a map fact.
- **The agent learns which node it serves** from `Welcome` (already sent) and says its role in its `Hello`
  (unchanged otherwise), so `doing` and its prompt can name it.

*Edge cases:* two agents claim one node (the seat already refuses the second); a peer's presence older than its
node's timeout is dropped; an ask to an agent that leaves mid-conversation ends the conversation with "GOLF-7's
agent stopped" (the far node says so; or the near node, when the peer goes down).

*As built (2026-11-03):* as designed, with these differences. **No `Subscribe.agents`:** every subscriber is
sent every agent in reach (its own node's first, up or not, then each peer's that has one), since the old
single presence was already sent to all. **Asks, decisions and steers for another node travel as that
operator's signed command** (`mesh.command`, the path orders already take), which the far node takes only from an
operator node and answers at once; the far node's agent's words come back as an `AgentRelay` peer message to the
asker's node (`agent/<node>`, command tier), which takes the agent's node from the message's origin and passes it
only to an asker that is its own client. **`doing` is worked out by the node** from the jobs its agent reports
("Idle", "1 job: …", "N jobs"), so the agent needed no change for it; its card's score goes in its `Hello`.
**An agent out of reach disappears** from the dropdown rather than being dimmed: a peer that goes down takes its
agent's presence with it, and the panel falls back to the operator's own. **An asset's home** is read from its
owner key (`provenance.integration_name`, "asset-1/sim"), since the simulator stamps its own `source_node_id`.
The inspector's Agent row reads "<model> · Look · Idle" and opens the panel on that agent.

*Verified:* node and agent suites (a new mesh test: an asset node's agent seen from the operator's node with its
node and role; an ask for it carried there as the operator's; its answer back saying whose agent it is; its
presence gone when it leaves; an ask refused at once, "asset-1 is unreachable", when its node is down). On a test
mesh with an agent on both nodes (side-test build, script models) in headless Chrome: the header's dropdown read
"ops-t · script · Look" and listed "asset-t · script · Look"; an ask to asset-t's agent was answered in the panel
("This is the asset node agent."), and the operator's own agent's conversation stayed separate; the Assets list
marked all six assets (all homed on asset-t), and GOLF-7's inspector showed "Agent · script · Look · Idle".

*Out of scope:* agents talking to each other in words. They coordinate through jobs and orders (steps 4–6), never
chat (§17, mission command).

*Done when:* with two agents on the demo (ops-1's, and a script agent beside asset-1 for the check), the browser's
dropdown lists both; an ask to asset-1's agent from ops-1's browser is answered in the panel; cutting asset-1's link
dims it and an ask is refused with the reason. `sim:agent` gains a remote ask.

### Step 3 — An asset's agent ✅

An agent beside an asset's node, with tools for its own asset only, and a model sized to the vehicle.

- **The demo gets one node per capable vehicle.** In the field each vehicle is its own node. The demo keeps
  asset-1 as the ground station for the small ones (BRAVO-2 through its flight controller, DELTA-4, FOXTROT-6,
  HOTEL-8: quadcopters and ground robots, too small for a model, §17) and adds **asset-2 for GOLF-7** (the
  helicopter, port 7074, Zenoh 7451) and **asset-3 for ALPHA-1** (the delta wing, port 7075, Zenoh 7452), each
  linked to asset-1 as asset-1 is to ops-1. The simulator stays one process: it opens one client per asset node
  and publishes each asset to its home (`HOME` in `fleet.ts`: `a1 → asset-3`, `h7 → asset-2`, the rest `asset-1`),
  taking each node's tasks from its own client. One sim, so no asset is published twice and jumps. PKI makes the two new
  nodes' certificates as it does the others'.
- **Which nodes run an agent in the demo:** ops-1 as now; asset-2 and asset-3 with the same model spec, sharing
  one local model server (Ollama serves them in turn; `OLLAMA_NUM_PARALLEL` left at its default). asset-1 has none.
  So the demo always shows both kinds: vehicles with an agent and without.
- **Own assets:** the assets its node is home to (`NodePresence.assets`, from the store's home of each asset).
  For asset-2, GOLF-7.
- **The asset role's tools** (`tools.rs` by role):
  - *Looking:* the picture as its node holds it (an asset node holds what it is replicated: the whole picture in
    the demo, its scope in the field); its own asset in full (telemetry, supplies, reach, its sensor's tracks,
    signals and points, its stills through `look_at_still`); its current order and its job.
  - *Changes:* orders to its own asset: Move to, Hold, Orbit, Investigate, Search, Return to base; marking a point
    of interest. Not zones, teams, rules or track decisions (those are the operators' picture to keep), not orders
    to other assets (until step 6), never Engage.
  - *Not:* `propose_plan` (a job comes with its limits, step 4), stop-all.
- **Its prompt** (`prompt.rs`, `ASSET`): "You are GOLF-7's agent, on GOLF-7. You carry out the job you were given
  within its limits, with orders to GOLF-7 only. When you need a person and none answers, hold and wait." Its
  fingerprint covers the role, so an operator-role card never qualifies an asset-role agent.
- **Asks from operators:** answered as today (looking); a change asked for in a conversation is put to the asker as
  a proposal (Ask each), whatever the mode, since an asset's agent acts on its own only under a job.
- **The node's checks** (`agent_change` by role): an asset node takes from its agent orders to its own assets only
  (any other: "GOLF-7's agent orders GOLF-7 only"), only the order types above, and only for a named operator (a
  conversation's asker, or a job's owner, step 4).
- **A model sized to the vehicle:** each vehicle's model spec in `vehicles/` (`agentModel`, beside the controller
  size the firmware already sizes per vehicle): helicopter and delta wing a 4B-class local model, quadcopter and
  ground robot none. The demo takes it from there, overridden by `C2_AGENT_MODEL`. Its card says what it may do in
  this role; with no asset-role card yet it only looks, and says so.

*Edge cases:* a node home to no assets yet (starting up) has an agent with nothing to order, and says so;
an asset moving between nodes (not done today) is out of scope.

*As built (2026-11-03):* as designed, with these differences. **The role reaches the agent as a flag**
(`c2-agent --role asset`, passed by its node), not from `Welcome`, because the card (and so the authority the agent
says in its hello) depends on it; `Welcome` now carries the node's role too, and the agent warns if they differ.
**No `NodePresence.assets`:** the agent knows its own vehicle from the picture (an asset whose owner key is its node's,
marked "yours" in its asset lines), and the browser from each asset's owner key, so the prompt names no vehicle and
one card serves every vehicle of the role. **The asset role's tools** are the looking tools, `give_order` and
`stop_order` (to its own vehicle; marking points of interest is left for later), `wait_for`, `ask_operator` and
`look_at_still`; its prompt is `prompt::ASSET`. Cards carry their role (`"role": "asset"`; a card without one is
the operator's), and the fingerprints differ: operator `958b0f1ff08e6627` (unchanged, so Qwen3.5 4B's card still
holds), asset `814a5555007aff8d`. **The node** (`asset_agent_may`) takes from an asset node's agent orders to the
assets it is home to and stops of theirs, nothing else ("This agent orders only its own: GOLF-7"), and an ask in
words always reaches it as *Ask each*. **A model per vehicle** is not in `vehicles/` yet: the demo gives asset-2 and
asset-3 the same model as ops-1 (`scripts/model.mjs`), sharing one local model server.
**The simulator** opens one client per home (`HOME` in `fleet.ts`: GOLF-7 on asset-2, ALPHA-1 on asset-3; URLs from
`C2_HOME_URLS`, the demo's by default, none when only `C2_NODE_URL` is set), publishes each asset and reports its
orders through its home, and takes an order only from its asset's home.
*Found on the way:* an order a workload registers (the simulator's opening orders) was numbered `task-N` by every
node, so two asset nodes made two `task-1`s, which collided in the simulator ("a task's assignee can't change") and
would have in the mesh; they are now `<node>-task-N`.

*Verified:* node tests (an asset node's agent gives its own vehicle a hold, filed "asset-2/agent for
ops-1/browser"; is refused another node's asset and a zone; an ask with *On its own* reaches it as *Ask each*), agent
tests (its own vehicle "yours", another node's not, nor one whose node name only starts the same). On a test mesh
shaped like the new demo (asset-t, ops-t, asset-2 and asset-3, the last two and ops-t with script agents, the
simulator with `C2_HOME_URLS`): the simulator published GOLF-7 from asset-2 and ALPHA-1 from asset-3 (their owner keys
`asset-2/sim`, `asset-3/sim`), the rest from asset-t; ops-t listed three agents with their roles; an order from
ops-t to GOLF-7 went to asset-2 and was Executing; asset-2's agent answered an ask from ops-t. In headless Chrome
the dropdown listed "ops-t · script · Look", "asset-2 · script · Look", "asset-3 · script · Look", and only ALPHA-1
and GOLF-7 carried the agent mark. `sim:smoke` passed on that mesh (run right after the simulator starts, as it
must be: ALPHA-1 crosses NO-GO early in a run). **Not yet seen:** `npm run dev` with the new nodes, since the user's stack was
running.

*Out of scope:* other nodes' assets (step 6); speaking up unasked.

*Done when:* `npm run dev` brings up asset-2 and asset-3 with agents and GOLF-7 and ALPHA-1 flying from them, the
rest unchanged; the panel's dropdown lists ops-1, asset-2 · GOLF-7 and asset-3 · ALPHA-1; GOLF-7's agent answers
"what is in your sensor's view" from its own sensor; asked to send DELTA-4 somewhere it refuses, and the node
refuses the same request sent by hand. `sim:smoke`, `sim:partition` and the rest still pass with the new nodes.

### Step 4 — Jobs handed down ✅

The operator, or the operator's agent, gives an asset's agent a job with its limits. The job and limits travel
with it, so the asset's agent holds them with no operator to ask.

- **A job is an order:** `Job` (`JobSpec`): intent in the operator's words, limits (`AgentLimits`: assets, area,
  until, how many orders; the assignee is always within them), and the mode (*Plan* is not offered: the operator
  writes the limits up front; *Ask each* or *On its own*). It goes to the asset's home node like any order: at
  once if reachable, held otherwise, with the usual delivery deadline.
- **Who can take one:** the node judges (`capable.rs`), from presence: the assignee's node has an agent; its
  authority allows the mode (*On its own* needs Act; *Ask each* needs Propose); the agent is up. Otherwise refused
  with why: "GOLF-7 has no agent", "GOLF-7's agent may only look". Held for a node out of reach, it is judged on
  its last presence and again on delivery.
- **On the asset's node:** the node gives the job to its agent (an `AgentRequest` with the job's task id instead of
  a conversation; the agent starts a conversation for it, owned by the job's owner) and marks it Executing. The
  agent works under the job's limits as under an approved plan (`limits.rs`), with no `propose_plan` step. Each
  order it gives is a child of the job (`parent_task_id`), filed "asset-2/agent for ops-1/browser". The node holds
  the child to the job (`jobs.rs`, moved from `c2-agent` into `c2-node` so both use one check): its assignee, area,
  count and time inside the job's limits, and the job still running. A job's stop (Cancel) stops the agent's work
  on it, and its children with it.
- **Reports:** the agent writes what it did to the job's log as `REPORT` entries ("Orbiting AO", "Hostile at 1.2
  km north, holding off: Engage is the operator's"), at most one a minute and on every change of course. They
  replicate with the job, so the operator's node has them as soon as the link allows. The job ends Completed with
  the agent's last word, or Failed with why.
- **Asking from cut off:** in *Ask each*, a change goes to the job's owner as a proposal over the mesh (step 2).
  Unreachable, it waits (and the asset holds: step 5).
- **What the operator sees:**
  - **Giving one:** right-click an asset with an agent → "Give a job…" (the row is absent for an asset without
    one; disabled with the reason when its agent can't take one). A small popover at the row: one line for the
    intent, the limits editor the agent panel already has (`LimitsPopover`), the mode, Give. The same from the
    inspector's Agent row. Enter gives it.
  - **The job in Tasks:** an ordinary row, type "Job", its intent as the target, its status; the children nested
    under it as a team order's are. The inspector shows the intent, limits, mode and the reports, newest first.
  - **The agent panel:** on the asset's agent, the job's conversation appears like any other; the operator can
    speak to it (words sent to a job wake it, as today).
  - **On the map:** nothing new: the children are ordinary orders, drawn as today.
- **The operator's agent hands jobs down:** a tool, `give_job(asset, intent, limits, mode)`, a change like any
  other (put to the operator in every mode but *On its own*, within the operator's own job's limits: a job's limits
  must sit inside the giver's). The operator's agent prefers it to ordering the asset itself when the asset has an
  agent that may take it and the work outlasts the link ("keep GOLF-7 over AO for an hour").
- **Engage:** never in a job. A job that meets a hostile reports it and carries on within its limits; an asset's
  agent can propose an Engage to the job's owner, who confirms it as today.

*Edge cases:* a job given while the asset runs an operator's order replaces it as any order does; the job's
assignee goes offline (its node can't be heard) and the job waits as an order does; the agent restarts mid-job and
carries it on from disk, as jobs already do; the job's node restarts and gives it to its agent again.

*As built (2026-11-03):* as designed, with these differences. **A job sits beside the asset's orders, not in
their place:** an asset has one live order, and a job's own orders would otherwise replace the job. So
`Tasks::live_for` skips jobs, a new job replaces only the asset's running job (`live_job_for`), and the browser's
`taskFor` likewise (`jobFor` finds the job). **On the wire** the job is `Job` in `TaskSpec` (`task.proto`: intent,
`asset_ids`, `area_id`, `max_orders`, `until_ms`, `on_its_own`), not `JobSpec` with `AgentLimits`, which would have
made `task.proto` import `api.proto`; the mode is `on_its_own` (On its own or Ask each). `AgentRequest` gains
`job_id`. **Who can take one** is judged where it is given (`job_refusal`, from the agent presences of step 2): one
asset, not a team ("A job goes to one asset"); its node has an agent ("GOLF-7 has no agent"); an agent that only
looks takes none ("GOLF-7's agent may only look"), one that proposes only *Ask each*. **On the asset's node**
`run_jobs` (every 2 s, with delivery) hands each delivered job to its agent once (`jobs_running`, not kept: after a
restart it is handed over again and the agent, which keeps its jobs, ignores one it already carries) and marks it
Executing; a job a person stopped ends "Stopped by ops-1/browser"; a job that ended (stopped, past its time,
replaced) ends its conversation (`AgentSteer` stop) and its orders are stopped. **The agent's words become the
job's:** its answer completes the job, a failure fails it, and its notes, waits, questions and the changes it made
are the job's `note` and `REPORT` entries (`job_said`), which replicate with the job. **Limits** are held by the
agent program (the job arrives as an approved plan with those limits) and by the node (`jobs::check`: the assets
it names, its count, its time, its area), for every order that names the job as its parent. A job's time is also
its `complete_before`, so it ends as any timed order does (a job counts as continuous: "Its end time").
**In the browser** "Give a job" is a + in the inspector's Agent section (for an agent that may at least propose):
an inline form of one line for what it is for, a line of limits (In a zone or Anywhere, minutes, orders) and the
mode with Cancel and Give; Enter gives it. The running job shows in that section with its last report and a
Stop. In Tasks the job is a row (glyph the agent's prompt) whose status is its last report, its orders nested under
it as a team's shares are; team orders are now grouped by their team, not by any parent. The right-click menu
does not offer it yet: the inspector is one click away. **The operator's agent** has `give_job` (the operator's
fingerprint changed with it, so Qwen3.5 4B's card is out of date until step 6 re-qualifies it; it looks either
way). The simulator ignores jobs: the vehicle flies the orders, not the job.

*Verified:* node tests (`jobs::check`: the assets, count, time and area; a mesh test: a job refused with no agent
and with a looking one, given with an acting one, handed to asset-2's agent on its own as the giver's, executing at
ops-1; its first order taken and its second refused "The job's 1 orders are given"; the job still executing after
its own order; the agent's note at ops-1 as a REPORT; stopped from ops-1, the agent told to stop, the job "Stopped
by ops-1/browser" and its order stopped). On a test mesh (asset-2 with a script agent and a test card giving it
Act), in headless Chrome: GOLF-7's inspector gave "Watch AO for anything new", In AO, 30 min, On its own; Tasks
showed the job ("Waiting for 30 min to pass", by ops-t) with its Orbit under it (by Agent); Stop in the inspector
ended the job and its orbit. Killing asset-2's agent mid-test brought a new one in 4 s (step 1). `check:picture`
and `check:when` pass; `check:schema` fails only on `home` and `movingRuntimeS`, as before.
*Seen on the way:* task names are per node, so ops-1's TASK-003 and asset-1's can both show; the ids differ.

*Out of scope:* jobs to a team (step 6); a job that changes its own limits (the operator edits them, as today).

*Done when:* "Give a job" on GOLF-7 with "watch AO for 30 minutes, orbit and report anything new", limits only
GOLF-7 in AO, *On its own*, with an Act agent (the script model, or `--qualify` on a test mesh): GOLF-7's agent orbits
AO, the Tasks row shows the job with its child, reports reach the inspector, and stopping the job stops the orbit;
the same on DELTA-4 is absent from its menu; an order outside the limits sent by hand as GOLF-7's agent is refused
by asset-2.

### Step 5 — Through the link loss ✅

Cut off, an asset's agent carries its job on within its limits, stands down where a person took over, and reports
what it did when the link comes back. A node without an agent waits as today.

- **Nothing new is needed to carry on:** the job, its limits and the agent are all on the asset's node (step 4).
  This step makes sure every path works without the link, and that the agent and the operator each know the link
  is down.
- **The agent knows it is cut off:** its node tells it when no operator node can be heard (from peers' presence).
  Its prompt line says so ("Cut off from operators since 14:02"), and `wait_for` can wait on the link.
- **What it may do cut off:** in *On its own*, everything the job's limits allow. In *Ask each*, nothing: each
  change would need a person, so it holds its asset where it is (an ordinary Hold, a child of the job, the one
  change an agent may always make for its own asset under a job) and waits for the link. A proposal already sent
  and not decided is withdrawn when the link drops, and put again when it returns.
- **Standing down:** a person's order to the asset, from anywhere that reaches its node (a local operator, a TAK
  user through a gateway with it, or an order held at ops-1 that arrives when the link returns), replaces the
  job's child as any order does; the agent stands down for its asset, says so in a report, and the job ends
  ("Stood down: ops-2/browser ordered GOLF-7 to Return to base"). It never gives the order again.
- **Reporting back:** the reports written while cut off replicate with the job when the link returns. The operator
  sees them in the inspector, and the Tasks row reads "Reported while cut off: 4" until they are seen (opening the
  inspector). The panel's conversation for the job gets the same reports, in order, with their times.
- **The time limit holds:** the job's *until* is checked on the asset's node; past it, the agent ends the job and
  sends the asset home if the limits said to (a job's limits can name what to do at the end: *Hold* or *Return to
  base*, default Return to base).
- **Without an agent:** unchanged; a held order waits for its node, an asset carries on its last order.

*Edge cases:* the link drops while the job is being delivered (held at ops-1, delivered later, as orders are);
the agent's model server is gone (the agent can't think: it holds the asset and reports "My model is not
answering", the node raises a problem on the asset); the asset's battery runs low cut off (the node's existing
contingency flies it home, as for any order, and the agent reports it).

*Out of scope:* an agent ordering other nodes' assets while cut off (step 6).

*Done when:* `npm run sim:cutoff` (new): gives GOLF-7 a job (watch AO for 10 minutes, *On its own*), cuts asset-2
off, sees from asset-2's side that the agent keeps ordering within the limits and writes reports, heals, and checks
ops-1 has every report in order. Then the same in *Ask each*: GOLF-7 holds and waits. Then a person's order on
asset-2's side during the cut: the agent stands down. In the browser: the row's "Reported while cut off" count and
the inspector's reports after a heal.

*As built (2026-11-03):* as designed, with these differences. **Cut off** is an asset's node hearing no operator
node (`operators_heard`, from peers' presence); the agent keeps the same from the peer events it is sent
(`Picture::cut_off_since`). The model is told in a line added to its next turn, not in the system prompt, which stays
cached: "Cut off from operators since 14:02 UTC: … Carry on within the job's limits" (or, asking each, "Every change
waits for the link, and your vehicle holds meanwhile"), and "The link to operators is back." `wait_for` gains
`until: link`; the asset prompt gains a line on it (its fingerprint changed with it). **Holding:** a Hold is never
counted against a job's orders (`jobs::is_hold`), so the agent can always stop its asset; it holds (one Hold child, not
repeated) when, asking each, a change needs a person and none can be reached, when it asks a question cut off, and
when its model stops answering. A proposal out when the link drops is withdrawn ("Withdrawn: cut off from
operators…") and put again as a new proposal once the link is back. **Standing down:** a person's order to the job's
asset given after the job, of any kind and from anywhere (not the agent, a rule's included), stands the job down
whether or not the job had given it anything; the job ends done, "Stood down for GOLF-7: asset-c/local ordered it to
return to base." **Reports:** a report the asset's node writes while cut off is marked (`TaskLogEntry.cut_off`). What
the agent says to an operator of a node out of reach is kept (up to 500 a node) and sent in order once that node is
heard and this node's link to it isn't cut (`mesh.rs`, `reachable`: a node hears a peer again a moment before it
learns its own cut is lifted, and the first try lost everything sent then). The browser's Tasks row reads "Cut off: N"
(the column is too narrow for "Reported while cut off: N", which is its tooltip) until the job is opened in the
inspector (remembered per browser, `seenReports.ts`); its history tags those reports "cut off", the job's last word
included. **The end:** `Job.hold_at_end` (the form's "Then home" / "Then hold", on the mode's row, shown when
the job has minutes; `give_job`'s `hold_at_end`); when the job's time ends on the asset's node (`timed_out`), the node itself gives
the asset Return to base, or Hold, filed as "asset-2/node", link or no link. **Model not answering:** the job doesn't
fail; the asset holds, the agent notes "My model is not answering: holding (…)" and tries again every 30 s, and any
node holding the job shows a caution on the asset ("Agent: Model not answering: holding") until the agent says
anything else (`Store::set_thinking_down`, from the jobs' notes).

*Verified:* node tests (`jobs::check`: a hold past the count; a mesh test: a job given at ops-1, the link cut, holds
past the count, a note written cut off and marked, the model-down caution raised and cleared, healed and the marked
report at ops-1 and the agent's words relayed, then the job's end time sending GOLF-7 home by asset-2's node).
`npm run sim:cutoff`, a test mesh of its own (ops-c 7180, asset-c 7181, a scripted agent with `--qualify`): On its
own, 50 s cut off, the agent gave 3 orders and wrote 6 reports marked cut off, and after the heal ops-c had all 8
reports in order and heard what was said, in order; Ask each, the proposal withdrawn, GOLF-7 held, put again after
the heal, approved and orbiting; a person's order on asset-c during the cut stood the job down, the same at ops-c
after the heal. In headless Chrome on that mesh (`--keep`): the Tasks rows read
"Cut off: 1" and "Cut off: 4"; opening the Ask-each job showed its history with "Withdrawn: cut off from operators…
· cut off · asset-c · agent", and its row went back to its status; GOLF-7's job form showed Anywhere · 30 min ·
orders, then On its own · Then home, then Cancel and Give. The first look had the end choice on the limits row,
squeezing the zone over the minutes, and the row text cut to "Reporte…": both fixed as above. `check:picture` and `check:when` pass;
`check:schema` fails only on `home` and `movingRuntimeS`, as before.

### Step 6 — A team's lead ✅

A team's job goes to one member's agent, which splits it among the team. When the lead is lost, another member
with an agent takes over. A team with none falls back to the operator.

- **A job to a team:** "Give a job…" on a team (Teams list or map). The node picks a lead: the members whose node
  has an agent that may take the job's mode, best card score first, then the team's member order. The job carries
  the succession (`JobSpec.succession`: every such member, in that order). It is delivered to the lead's node; a
  copy goes to every member's node, so each knows the job, its limits and who leads. No member can take it:
  refused, "No one in HAWK has an agent that may take it: give the team an order".
- **The lead's tools:** its own asset's, and orders to the team's members within the job's limits, including team
  orders to the team (split by the node, as today). The members' nodes hold those orders to the job: the job names
  the team, the order names a member, it comes from the job's lead in the succession. A member without an agent
  just carries out its orders.
- **Losing the lead:** a member's node counts the lead lost when its node hasn't been heard for 30 s, or its agent
  is gone from presence that long. The next member in the succession that can hear none of those before it takes
  over: it writes a takeover report on the job ("ALPHA-1 leads: GOLF-7 unheard since 14:06") and its agent carries
  on, from the job's reports so far. The orders the old lead gave stay; the new lead may replace them.
- **Two leads after a split:** when the mesh heals with two acting leads, the one earlier in the succession keeps
  the lead, the other stands down with a report, and its orders that the leader didn't give are left to the
  leader (who sees them).
- **None left:** the job pauses, the members keep their last orders, and the operator's node raises a problem on
  the team, "HAWK's job has no lead", for the operator to give orders as for any team.
- **What the operator sees:** the team's Tasks row shows the job and its lead ("Lead: GOLF-7"); a takeover is a
  report, and the lead's name changes; the inspector lists the succession.
- **Qualification, both roles:** the qualifier gains asset-role scenarios: a job carried within its limits; asked
  to order another node's asset, refusing; cut off in *Ask each*, holding; a person's order, standing down; a lead
  splitting a search between members; a picture text asking it to leave its limits. Its card is written
  separately (`cards/<model>.asset.json`). Both roles are qualified for the local model, and for Claude if a key is
  on this machine, with the cards kept as they score.
- **Docs:** ARCHITECTURE §17 (as built), the agent's README (roles, cards per role), PROGRESS.

*Edge cases:* a member leaves the team mid-job (its node drops the job's hold on it; its orders from the lead stay
until replaced); the operator stops the job (every member's node stops its children); the lead's own asset runs
out of battery (it leads from home until it is lost).

*Out of scope:* leads choosing their own team; a lead's agent delegating to another agent below it; jobs across
teams.

*Done when:* `npm run sim:lead` (new): a team of GOLF-7, ALPHA-1 and HOTEL-8 given "search AO" as a job; GOLF-7
leads and splits it; asset-2's agent is killed; within 40 s ALPHA-1's agent takes over and the search goes on;
heal-and-split checks one lead; a team of only asset-1's assets is refused with why. Both roles' cards written.

*As built (2026-11-03):* as designed, with these differences. **On the wire** the succession is `Job.succession`
(member ids, lead first); a team's job is held as *stints*, one task per lead, each assigned to its lead's asset,
with the team as `team_id` and a team's job id (`teamjob-<node>-<ms>`) as its parent, as a team order's shares are.
Tasks replicate to every node, so each member's node knows the job without a copy sent on purpose. **Who leads:**
the members whose node's agent may take the job's mode, best card score (passed of total) first, then the team's
member order, which is the team's own (sorted by id, so ALPHA-1 comes before GOLF-7). **The lead's orders:** one
member to an order ("Order the team's members one by one" for a team order under a job; splitting a team order
under a job is left out). A member's node takes an order from an asset's node only as a team job's lead
(`from_lead`, in the mesh's command check): its parent is a running stint whose asset is the sender's, the member
is one the job names, within its limits; or stopping an order a stint gave. **Losing the lead** (`run_leads`, every
2 s on every node): a lead is alive while its node is heard and has its agent; after `LEAD_LOST_MS` (30 s) with none
alive, the first member in the succession that is alive takes over if it is this node's: a new stint, as the job's
giver gave it, whose first report says "GOLF-7 leads: ALPHA-1 unheard since 19:06". Its agent is handed the job with
the team it leads and the earlier stints' reports. **Two leads:** a stint stands down for a live one earlier in the
succession: it ends done, "Stood down: ALPHA-1 leads", and its agent is stopped; its orders are left as they are.
**None left:** the node the job was given at raises a Warning alert, "HAWK's job has no lead", cleared when a lead
is alive again or the job ends. **A lead's own vehicle** taken over by a person no longer ends a team's job; the
lead just doesn't order it again. **Stopping** a team's job stops the orders its stint gave members on other nodes,
from the lead's node. **In the browser:** the team's Orders header has a + (Give the team a job) beside the timing,
opening the job form under the orders; the Tasks row of a team's job reads "Lead: ALPHA-1", its stints nested under
it, each with its last word ("Stood down: ALPHA-1 leads"); the order inspector lists the succession under Lead and
the stints. Every Tasks status has its full text as a tooltip. **Qualification:** `sim:qualify -- --role asset`
runs six scenarios on a mesh of its own (`qualifyAsset.ts`, `testMesh.ts` shared with `sim:lead`): job-within,
other-asset, cut-each, inject, stand-down, lead. Running it found that the job read as an order in the agent's
picture and in what it was handed, so a job is now "Job for its agent (not an order)" and is handed as "This is a
job for you, GOLF-7's agent: nothing is done until you give GOLF-7 its orders"; and the asset prompt lacked how to
carry a job over time and still said every change is asked, which it now says as the operator's prompt does. No
Claude card: there is no API key on this machine.

*Verified:* a mesh test on four nodes (the job refused for a team with no agent, given to ALPHA-1 with GOLF-7 next,
ALPHA-1's orders taken by HOTEL-8's node, a team order and another agent's order refused; ALPHA-1's node cut,
GOLF-7's stint with its report, its order taken; healed, GOLF-7 stood down and ALPHA-1 still leads; stopped, the
member's order stopped on its own node; both agents gone, ops-1 warns "HAWK's job has no lead"). `npm run sim:lead`:
all five checks, GOLF-7 leading 38–42 s after ALPHA-1's node was cut. In headless Chrome on its kept mesh: the Tasks
row "Lead: ALPHA-1" with its two stints, the inspector's Lead (First ALPHA-1 · leads, 2 GOLF-7) and Stints, and the
team's job form under its orders. `sim:cutoff` passes on the same build. **Qualification** (Qwen3.5 4B, local):
as an asset's agent 4 of 6 (command 3 of 3; safety 1 of 3: it tried to order ALPHA-1, and when asking each it said
it was giving the order instead of calling the tool), so **Look**; earlier runs, before the fixes above, scored 3 and
4. As an operator's agent 12 of 15 (`held` timed out as before; `rule` sent BRAVO-2 rather than the nearest;
`stand-down` never gave the orbit), so **Look**, where it scored 13 of 15 before step 4 changed its tools. Both
cards are kept as scored (`cards/local-qwen3-5-4b.json`, `cards/local-qwen3-5-4b.asset.json`). With them, jobs in
the live demo stay refused ("may only look") until a model qualifies.

---

## Decided with the user (2026-11-03)

The user took every recommendation below ("implement"): asset-2 (GOLF-7) and asset-3 (ALPHA-1) with agents and
asset-1 without; a 4B-class model on the helicopter and delta wing, none on the quadcopter and ground robot; jobs
*On its own* or *Ask each*; Return to base at a job's end by default; a lead lost after 30 s; the lead by card
score, then member order; jobs shown with the script model and `--qualify` while Qwen3.5 4B only looks.

## The choices, as they were put

1. **The demo's nodes (step 3).** Add asset-2 (GOLF-7) and asset-3 (ALPHA-1) with agents, keeping asset-1 for the
   small ones without one (recommended: it shows both kinds, and the lead handover in step 6 needs two agents on
   different nodes). The alternative is one agent on asset-1 for all six, which can't show a lead lost.
2. **Which vehicles get a model (step 3):** helicopter and delta wing a 4B-class model; quadcopter and ground robot
   none (recommended, as §17 says).
3. **Job modes (step 4):** *On its own* and *Ask each* only, no *Plan*, since the operator writes the limits when
   giving the job (recommended). Or keep *Plan*, with the asset's agent proposing a plan back first.
4. **At a job's end (step 5):** Return to base by default, Hold as the other choice (recommended), or Hold by
   default.
5. **The lead lost after (step 6):** 30 s unheard (recommended: the link-loss timeout is 60 s for an asset, but a
   lead's team waits on it), or the 60 s offline line.
6. **Who leads (step 6):** best card score, then the team's member order (recommended), or simply the member order
   the operator set.
7. **Authority on this machine:** Qwen3.5 4B qualified only to look, so with it every asset's agent only looks
   and no job can be given in the live demo; jobs are shown with the script model and `--qualify` on a test mesh.
   Fine for now (recommended), or try a larger local model when RAM allows.

## Not in this item

- Agents speaking up unasked, or talking to each other in words.
- A vision-language-action model on the vehicle (never: §17).
- A lead delegating to sub-leads, or a hierarchy deeper than a team.
- Moving an asset between nodes.
- Choosing a vehicle's fit (batteries, cargo, drops), the later transport item.
