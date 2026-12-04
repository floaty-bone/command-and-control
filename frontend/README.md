# frontend

The operator console (React 19, TypeScript, Cesium), the simulator that drives the demo, the multi-node drills, and
the launchers for the whole dev stack.

## Commands

| Command | Does |
| --- | --- |
| `npm run dev` | The whole demo: six nodes, the flight controller, MediaMTX, the simulator and the console |
| `npm run dev:web` | The console alone (Vite on `:5173`), against nodes already running |
| `npm run sim` | The simulator alone, as a workload of asset-1 |
| `npm run build` | Typecheck and production build |
| `npm run lint` | oxlint |
| `npm run check:<name>` | Unit checks of the console's logic ([docs/testing.md](../docs/testing.md#unit-checks-console)) |
| `npm run sim:<name>` | Multi-node drills ([docs/testing.md](../docs/testing.md#drills)) |
| `npm run revoke -- <node>` | Revoke a node's certificate |

Open the console as ops-1 at http://localhost:5173, or as ops-2 with `?node=7072`.

## Layout

```
frontend/
├── src/
│   ├── App.tsx         the workspace: rail, panels, map, inspector, top bar
│   ├── components/     panels, tables, the inspector, the map view
│   ├── map/            Cesium: terrain provider, basemaps, layers, zone drawing, tile workers
│   ├── data/           pure logic with checks beside it (*.check.ts): zones, geometry, time, identity, routes
│   ├── lib/            the node client (WebSocket + Protobuf), hooks over the node's picture, design tokens, menus
│   ├── proto/          conversions between wire types and the console's types
│   ├── gen/            generated from proto/ (npm run generate in proto/); never edited by hand
│   └── vehicles/       vehicle definitions the console and the simulator share
├── sim/                the simulator (main.ts) and the drills (sim:*), with testMesh.ts to start meshes
├── scripts/            launchers used by npm run dev: build and start the nodes, firmware and media
└── dev/                development pages (the planner's mesh viewer)
```

## Principles

- **The console only draws.** Who can take an order, what is wrong with an asset, how a team's order splits: the node
  decides, so every client gets the same answer.
- **Wire types come from `src/gen/`.** Conversions live in `src/proto/convert.ts`.
- **The design follows [CLAUDE.md](../CLAUDE.md):** dense, flat, quiet; 11px type; one accent colour.

## Configuration

`frontend/.env.local` (git-ignored), from [.env.example](.env.example):

| Variable | Default | Effect |
| --- | --- | --- |
| `VITE_BASEMAP` | `open` | Basemap source: `open` (no key) or `maptiler` |
| `VITE_MAPTILER_KEY` | | Key for `maptiler` |
