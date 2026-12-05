## What and why

<!-- What this changes and the reason. Link the roadmap item and step (e.g. FLEET_PLAN step 2) or the issue. -->

## How it was checked

<!-- Unit tests, the sim:* drills or checks run, and what you looked at in the console. -->

- [ ] `cargo test --workspace` (node/)
- [ ] `npm run lint` and `npm run build` (frontend/)
- [ ] Drills relevant to the change (`npm run sim:*`)

## Docs

- [ ] The item's `LOG.md` records what was built and how it was checked
- [ ] Changed behaviour is reflected in `docs/` (operator guide, architecture, running, CLI reference) in this same PR
- [ ] Operator-visible changes are under *Unreleased* in `CHANGELOG.md`
- [ ] Schema changes are additive, or the breaking change is called out (`npm run breaking` in proto/)
