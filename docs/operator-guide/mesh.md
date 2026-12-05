# The mesh and lost links

Every vehicle, laptop and gateway runs a node, and the nodes share one picture over an encrypted mesh with no central
server. The console makes the mesh visible, and lets you break it on purpose to see what happens.

## Nodes and links

**Live / N nodes** in the top bar opens the mesh: every node, how it is reached (directly or through another node),
over what class of link (cable, cellular, radio, satcom), and each node's disk, power and internet. Click a node for
the terrain and data it holds.

Each link can be set to a preset to rehearse a bad day:

| Preset | Link |
| --- | --- |
| **Good** | As it is |
| **Lossy** | Drops packets |
| **Radio** | Slow, as over a radio |
| **Cut** | Gone |

## What happens when a link drops

| Situation | What you see |
| --- | --- |
| An asset can't be heard | Its orders wait as **Pending**; it keeps its last position on the map |
| The asset's node is gone | Its flight controller flies the contingency set under **If link lost** (see [Giving orders](orders.md#if-the-link-is-lost)) |
| The mesh splits | Each side carries on. When it heals, the nodes settle on one picture; orders and audit agree |
| The internet is cut | Nodes run on what they hold and what their peers hold. Terrain keeps working; satellite imagery and some map labels don't |

More on running without the internet: [Operating without the internet](../offline.md).

## A second operator

Every operator laptop runs its own node. In the demo, open the console with `?node=7072` in the address
(http://localhost:5173/?node=7072) to be the second operator: it sees the same picture, through its own node.

## A second screen

An asset's telemetry can be opened in a window of its own, for a second screen:
`?view=telemetry&asset=<asset id>`.

## Simulated and Exercise

The top bar says **Simulated** when the picture comes from the simulator, and **Exercise** when things marked as an
exercise are in it. Both are there so a rehearsal can never be mistaken for the real thing.
