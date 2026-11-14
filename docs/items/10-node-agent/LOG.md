# Item 10 — An agent with any node: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

**Step 6 done (2026-11-03): a team's lead; item 10 is done.** A team's job goes to the member whose node has the
best-qualified agent that may take it, with the others after it in a succession; the lead orders every member, and
their nodes take orders from an asset's node only as a team job's lead. When no lead has been heard with its agent
for 30 s, the next member that is alive takes over and says so on the job; after a split heals, the earlier one in
the succession keeps the lead and the other stands down; with no one left, the operator is warned. In the browser:
a + in a team's Orders header gives it a job; its Tasks row reads "Lead: ALPHA-1" with its stints under it, and the
inspector lists who leads and who is next. `npm run sim:lead` checks it on a mesh of its own; `sim:qualify -- --role
asset` qualifies an asset's agent. Qwen3.5 4B: 4 of 6 as an asset's agent, 12 of 15 as an operator's, Look in both.

**Step 5 done (2026-11-03): through the link loss.** Cut off from every operator node, an asset's agent carries a job
on within its limits *On its own*, or holds its asset and waits *Asking each* (a proposal out is withdrawn and put
again once the link is back); a person's order to the asset stands the job down and ends it saying so; reports
written cut off are marked, reach the operator's node with the job, and the agent's words follow in order once the
link is back; the Tasks row says "Cut off: N" until the job is opened. At its end time the asset's own node sends it
home, or holds it, as the job said ("Then home" / "Then hold"). A model that stops answering holds the asset and
shows a caution on it. `npm run sim:cutoff` checks it on a test mesh of its own. Next is step 6, a team's lead.

*Fixed 2026-11-03: the mesh froze a few seconds after `npm run dev` started.* Two new nodes with empty databases
(asset-2 and asset-3, step 3) asked every peer for the whole picture at once. Each node took peers' messages from
Zenoh's default subscriber channel, which holds 256 and then blocks Zenoh's own receive thread; with a SQLite write
per record the channel filled, keep-alives stopped being read, and every link timed out for good. Peers' messages
now land in an unbounded queue (`mesh.rs`, `read`), and presence has a lane of its own so a peer is never counted
down while its heartbeat waits behind a sync. Checked on the demo with asset-2 and asset-3 reset: no peer down in
two minutes, where every peer went down after eight seconds before.

The vision ([ARCHITECTURE.md §17](../../architecture/ARCHITECTURE.md#17-agents-every-node-thinks)) is that every node can think for
itself. Today the compute on a vehicle is only just short of running a capable model; in months to years it will
be, and an agent on every node will be the obvious choice. Until then the agent is **optional, never integral**: a
node runs the same with or without one, and nothing in the mesh assumes another node has one. Turning it on, once
the hardware allows, is a flag and a qualified model, not new work. When a node has one, the agent **goes with the node**: built and shipped with it, started,
supervised and stopped by it, not by a separate script. Every step is designed in
[NODE_AGENT_PLAN.md](NODE_AGENT_PLAN.md) (2026-11-03), with seven choices left for the user before it is built.

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | The node runs its agent: `c2-node --agent <model>` starts `c2-agent` beside it, restarts it if it stops, stops it with the node; one build ships both. No flag, no agent, nothing else changes (`ensure-agent.mjs` goes) | ✅ | `cbb4b52` |
| 2 | Every node's agent seen on the mesh: which nodes have one, its model, its authority from its card, what it is doing; the agent panel can talk to any node's agent the operator may reach | ✅ | `8c43d76` |
| 3 | An asset's agent: its tools scoped to its own asset (orders, telemetry, its sensor's picture and stills); other nodes only by delegation; a model sized to the vehicle, from its card | ✅ | `063a506` |
| 4 | Jobs handed down: the operator (or the operator's agent) gives an asset's agent a job with its limits; the job and limits travel with it, so the asset's agent holds them even with no operator to ask | ✅ | `a74e28f` |
| 5 | Through the link loss: cut off, an asset's agent carries its job on within its limits, stands down where a person took over, and reports what it did when the link comes back; a node without an agent waits as today | ✅ | `97b548a` |
| 6 | A team's lead: a team's job goes to one member's agent, which splits it among the team; when the lead is lost another member with an agent takes over, and a team with none falls back to the operator | ✅ Qwen3.5 4B: Look in both roles | `3e3182d` |
