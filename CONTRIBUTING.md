# Contributing

How work is planned, built, checked and documented in this repository. Read [docs/getting-started.md](docs/getting-started.md)
first to get the demo running.

- [Development environment](#development-environment)
- [How work is organised](#how-work-is-organised)
- [Making a change](#making-a-change)
- [Code conventions](#code-conventions)
- [Testing](#testing)
- [Documentation](#documentation)
- [Commits and pull requests](#commits-and-pull-requests)

## Development environment

| Tool | Version | For |
| --- | --- | --- |
| Rust | stable, edition 2024 | `node/` (the node, planner, weather, agent) |
| Node.js | 22+ | `frontend/` (console, simulator, drills), `proto/` (Buf) |
| CMake + Ninja, MSVC or a C++20 compiler | | `firmware/` host builds and tests |
| Arm GNU toolchain, QEMU | optional | Firmware for STM32 and its emulated tests (`firmware/build-stm32.cmd`) |
| Ollama, or `ANTHROPIC_API_KEY` | optional | The agent |

Building the node runs with `-j 2` in the docs because the demo's six nodes and a full build compete for memory on
a laptop; raise it on a bigger machine.

## How work is organised

Work is planned as numbered **roadmap items** ([docs/PROGRESS.md](docs/PROGRESS.md)). Each item has a folder in
[docs/items/](docs/items/) with:

- `*_PLAN.md`: the design, broken into numbered steps, written and agreed before code;
- `LOG.md`: what each step built, how it was checked, and the fixes along the way.

Code comments cite plans by name and step (`ROUTE_PLANNING_PLAN step 4.2`), so plan files keep their names. When an
item changes what an earlier one built, follow **Changing earlier work** in [docs/README.md](docs/README.md#changing-earlier-work).

Known problems are [GitHub issues labelled `known-issue`](https://github.com/floaty-bone/command-and-control/issues?q=is%3Aissue+is%3Aopen+label%3Aknown-issue), closed from the commit that fixes them; ideas
for later go in [docs/FUTURE.md](docs/FUTURE.md).

## Making a change

1. Find or write the plan step the change belongs to. Small fixes outside an item are logged in
   [docs/items/general/LOG.md](docs/items/general/LOG.md).
2. Build it, keeping the [principles](docs/architecture/ARCHITECTURE.md#1-principles): local first, one writer per
   thing, commands are not state, the UI is just another client.
3. Check it: unit tests for logic, a `sim:*` drill for behaviour across nodes, and a look at the console for anything
   an operator sees.
4. Update the docs in the same commit (see [Documentation](#documentation)).
5. Open a pull request; CI must be green.

## Code conventions

**Rust (`node/`).** Logging goes through `tracing`. Errors are returned as `Result` (mostly `Result<_, String>` with
a message an operator can read). Anything that arrives from a peer, a file or a client is size-checked and validated
before it reaches the store, and must never panic the node. Loops run as their own tasks; work that can exhaust memory
(route searches) runs in its own supervised process. New code should not add `cargo clippy` warnings.

**TypeScript (`frontend/`).** Strict TypeScript, React function components, `oxlint` (`npm run lint`). Wire types come
from the generated Protobuf code in `src/gen/` (never hand-written); conversions live in `src/proto/convert.ts`. The
console only draws: judgements (who can take an order, what is wrong with an asset) come from the node.

**C++ (`firmware/`).** C++20, freestanding: no exceptions, no RTTI, no heap. One folder per vehicle and per board.
See [firmware/README.md](firmware/README.md).

**Schemas (`proto/`).** Changes are additive within `v1alpha`; `npm run breaking` shows what would break. Regenerate
the TypeScript with `npm run generate` and commit it with the schema change. The Rust types are generated at build
time.

**UI.** The console follows the [UI guidelines](docs/ui-guidelines.md): Ableton Live's density and restraint,
Cubase's fixed zones and inspector; 11px type, one line per item, one accent colour. [CLAUDE.md](CLAUDE.md) imports
the same page for AI coding agents.

## Testing

| Layer | Command | Where |
| --- | --- | --- |
| Rust unit and integration tests | `cargo test --workspace` | `node/` |
| Console unit checks | `npm run check:<name>` | `frontend/` |
| Multi-node drills | `npm run sim:<name>` | `frontend/`, most on a mesh of their own |
| Firmware host tests | `build.cmd` (or CMake + `ctest`) | `firmware/` |
| Schema lint | `npm run lint` | `proto/` |

What each drill proves is in [docs/testing.md](docs/testing.md). CI runs the unit tests, lint, typecheck, build and
firmware tests on every push and pull request ([.github/workflows/ci.yml](.github/workflows/ci.yml)); the drills
need a running mesh and are run by hand for the change they cover.

## Documentation

Docs change in the same commit as the behaviour they describe. `docs/` is published as the
[documentation site](https://floaty-bone.github.io/command-and-control/) by [.github/workflows/docs.yml](.github/workflows/docs.yml) on every push to
`master`; pages are listed in [docs/SUMMARY.md](docs/SUMMARY.md). The same workflow fails a pull request with a
relative link that leads nowhere. To preview the site, install [mdBook](https://rust-lang.github.io/mdBook/) and run,
from the repository root:

```sh
python .github/scripts/prepare-book.py && mdbook serve target/book-src
```

| You changed | Update |
| --- | --- |
| A step of an item | Its `LOG.md`, and [docs/PROGRESS.md](docs/PROGRESS.md) when the step is done |
| Something an operator sees or does in the console | The [operator guide](docs/operator-guide/README.md), and [shortcuts](docs/operator-guide/shortcuts.md) for a key |
| A command-line option | [docs/reference/cli.md](docs/reference/cli.md) |
| How to run something | [docs/RUNNING.md](docs/RUNNING.md) |
| How a part works | [docs/architecture/](docs/architecture/README.md), and its diagram |
| A decision with lasting consequences | A new record in [docs/adr/](docs/adr/README.md), listed in [docs/SUMMARY.md](docs/SUMMARY.md) |
| A new page in `docs/` | [docs/SUMMARY.md](docs/SUMMARY.md) and [docs/README.md](docs/README.md) |
| Something users will notice | [CHANGELOG.md](CHANGELOG.md) under *Unreleased* |

## Commits and pull requests

Commit subjects say what changed, in the imperative or as a statement, prefixed with the item and step when there is
one:

```
Item 22 step 3: altitude and time scales read as instruments
Item 20 fix: long routes no longer run the planner out of memory
```

One logical change per commit. Pull requests use the [template](.github/pull_request_template.md): what and why, how
it was checked, and the docs touched. `master` is always runnable.
