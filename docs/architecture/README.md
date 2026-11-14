# Architecture

How the system is built, for an engineer new to it. Read in this order:

| | |
| --- | --- |
| [diagrams/views.html](./diagrams/views.html) | **Start here.** Five diagrams: the mesh and its boundaries, inside a node, the shared picture, the life of an order, what happens when links fail. Open it in a browser. |
| [diagrams/system-map.html](./diagrams/system-map.html) | Every process, every module inside `c2-node`, the mesh key space, the client API and the data model, each one clickable. |
| [ARCHITECTURE.md](./ARCHITECTURE.md) | The design and the reasons behind it: principles, the data model, transport, security, where we differ from Lattice. |
| [DATA_SOURCES.md](./DATA_SOURCES.md) | Outside data (terrain, weather, reports): the five tiers, signed editions, ageing, running without the internet. |

## As built, or intended

- **The diagrams and DATA_SOURCES.md describe the code as it stands.** Each diagram's header names the commit it was
  checked against.
- **ARCHITECTURE.md is the target design.** Most of it is built, but parts are ahead of the code and parts have been
  overtaken by it. When ARCHITECTURE.md and the code disagree, the code is right.

## How these pages are kept

- **They live in the repo,** so they change in the same commit as the code they describe, and git keeps their
  history.
- **A doc changes in the same commit as the change it describes.** For a new subsystem, add a page here and a line to
  the table above.
- **The diagrams are HTML.** They are also published as private claude.ai pages so they can be viewed and shared
  without the repo:
  [views](https://claude.ai/artifact/ALybV9L5L4ndRCsKZY6mzM),
  [system map](https://claude.ai/artifact/V3ieDWnKMgidjcUptfNmjV). The files here are the source; after
  editing one, publish it again to the same link.
- **Plans are history, not architecture.** How each part was designed and built, step by step, is in
  [../items/](../items/). Pages here link to the plan behind them instead of repeating it.
