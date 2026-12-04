# 0004. One binary, roles from certificates

- **Status:** Accepted
- **Date:** 2026-10-26

## Context

A fleet mixes vehicles, operator laptops, gateways and stores. Separate products per role multiply code, protocols
and failure modes, and a role chosen by a command-line flag can be lied about by a captured node.

## Decision

Every computer runs the same `c2-node`. Its role (asset, operator, gateway) and its rights (`data` to sign editions)
come from its certificate, issued by the group's CA with `c2-node pki`. Features are switched on by role and options;
vehicles run a smaller build of the same crate (`--features edge`).

## Consequences

- One codebase and one protocol for a mixed fleet; any node can take over another's function.
- Peers check what a node may publish against the role in its certificate, so a captured asset cannot pose as an
  operator.
- Adding a role means a certificate change, not a new program.

## Alternatives considered

- **Separate binaries per role:** smaller each, but diverging code and protocols, as with Lattice's separate products.
