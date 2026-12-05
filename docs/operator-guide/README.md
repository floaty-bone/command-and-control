# Operator guide

How to use the console: reading the picture, giving orders, drawing zones, working with alerts, tasks and the agent,
and what happens when links fail. For installing and starting the system, see [Getting started](../getting-started.md).

The console is a client of the operator's own node. Everything it shows comes from that node, and every action it
takes is a request to that node, which signs it and shares it with the mesh. Two operators on two laptops see the same
picture and the same audit trail.

## The window

```
┌──────────────────────────── top bar: Simulated · Exercise · Alerts · Tasks · Live / N nodes ───────────────────────┐
│ rail │ panel                     │                  the map (3D globe, terrain)              │ inspector           │
│      │ Assets · Tracks · Zones · │                                                           │ whatever is         │
│      │ Alerts · Tasks · Agent    │                                                           │ selected            │
│ ⚙    │ (Settings)                │                         weather strip (when weather is on)│                     │
└──────┴───────────────────────────┴───────────────────────────────────────────────────────────┴─────────────────────┘
```

| Zone | What it is for |
| --- | --- |
| **Rail** | Picks what the panel shows. Badges count tracks, alerts (coloured by the worst level) and tasks. **Settings** sits apart at the foot and holds the route presets |
| **Panel** | One dense table per kind of thing, with search and filters. Selecting a row selects it on the map |
| **Map** | The picture on a 3D globe with real terrain. Select by clicking; right-click for what can be done here |
| **Inspector** | Everything about the one selected thing, and the controls that act on it |
| **Top bar** | Whether the picture is *Simulated* or an *Exercise*, the alert and task counts, and the mesh (**Live / N nodes**) |

Panels and the inspector can be resized by dragging their edges; dragged shut, a panel opens again from the rail.

## Ways to act

The console has three ways to do most things. They do the same thing; use whichever is nearest.

1. **The inspector**: select something, then use its controls.
2. **The context menu**: right-click an asset, a track, a zone, an alert or a task, on the map or in a table. Right-click
   empty map for *New Zone*, *Add Track*, *Mark Point*, *Mark Landing Site* and *Copy Coordinates*.
3. **The keyboard**: see [Keyboard shortcuts](shortcuts.md).

## In this guide

| Page | Covers |
| --- | --- |
| [The picture](picture.md) | Assets, tracks, signals, points; the map, layers and weather; identity and flags |
| [Giving orders](orders.md) | The orders, targets, teams, scheduled orders, contingencies, Pending |
| [Zones and rules](zones.md) | Drawing zones, their kinds and limits, rules that respond on their own |
| [Alerts and tasks](alerts-and-tasks.md) | Alert levels, acknowledging, the task list and its filters |
| [The agent](agent.md) | Asking questions, giving jobs, approving its plans, its limits |
| [The mesh and lost links](mesh.md) | Nodes and links, cutting and degrading them, a second operator, a second screen |
| [Keyboard shortcuts](shortcuts.md) | Every key |
