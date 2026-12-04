# Security model

The threat model starts from one assumption: **a vehicle will be captured.** Its node, keys and storage are then in
an adversary's hands, so no single node is trusted with more than its role needs, and nothing a node says is believed
without a signature that checks out. The design is in [ARCHITECTURE.md §10](architecture/ARCHITECTURE.md#10-security);
this page is the operational view.

## Identity

- **A private CA per group.** `c2-node pki` makes the group's CA, then a key and certificate per node. The CA key never
  leaves the machine that made it.
- **The role is in the certificate.** A node is `asset`, `operator` or `gateway` because its certificate says so, not
  because of a flag. Extra rights are granted per certificate: `gw-1:gateway:data` may sign data editions;
  `:data/terrain` limits that to one source.
- **Revocation spreads peer to peer.** `c2-node pki --revoke <node>` (or `npm run revoke -- <node>`) adds the node to
  the CA-signed `revoked.bin`, which travels like any durable data. Every node drops a revoked peer from its links and
  refuses its publications, with no gateway needed.

## Links

- **Mutual TLS on every Zenoh link** (`tls/` endpoints), with certificates from the group's CA. A peer without one
  cannot join.
- **Links are configured, not discovered.** A node only talks to the endpoints it is given (`--listen`, `--connect`).
- **A patched Zenoh TLS link.** `node/vendor/zenoh-link-tls` carries a fix for a data race in upstream 1.10.x that
  crashed nodes; it is applied through `[patch.crates-io]` in `node/Cargo.toml`.

## Messages

- **Every message is sealed (ed25519) by the node that owns it.** A node can publish only what its role allows, about
  the entities it owns; others correct through overrides that carry who and when.
- **Commands are signed, acknowledged and expiring.** An order carries `deliverBefore` and `completeBefore`, arrives
  with the issuer's signature, and is checked against the issuer's role before it is received. A late order is
  rejected, never executed. Commands are never merged.
- **Untrusted input is parsed by Rust with size limits** before it reaches the store, removing the memory-safety bug
  class behind most remote exploits in network parsers.
- `cargo run --example rogue` in `node/` sends forged and oversized messages at a node to show them refused.

## Data

- **Critical data travels as signed editions.** Terrain (and every source in a critical tier) is published as an
  edition signed by a node with the `data` right; the signature covers every sheet and part by hash. Every node
  verifies it on arrival and wherever it is held, and re-hashes held data periodically, fetching a bad copy again.
  A captured drone cannot forge the ground.
- **Data files are checked as if they came over the network.** `c2-node data import` keeps a file only if every
  signature and hash checks out, all or nothing.
- **`--no-internet`** refuses every outside fetch, for operation in a denied environment.

## The vehicle

The flight controller accepts only validated setpoints and a heartbeat from its node, never tasks. It checks each
setpoint against the vehicle's envelope and its fences, and when the heartbeat stops it flies its armed contingency
on its own. A compromised or crashed node cannot fly the vehicle outside its envelope.

## Known limits

The repository is a development system; these are deliberate in the demo, or not yet built:

- The demo's CA and keys are made on first run in `node/pki/` (git-ignored) on the developer's machine.
- **The client API (`--port`, WebSocket and HTTP) listens on every interface (`0.0.0.0`) without authentication,** and
  a client declares its own role (operator, agent, workload). Anyone who can reach the port can act as an operator.
  Run nodes on a trusted network or behind a host firewall until client authentication is built; the mesh links
  themselves are mutually authenticated.
- Storage is not yet encrypted at rest, and keys are not yet held in a secure element or TPM.
- Certificates are renewed by re-running `c2-node pki`; automatic short-lived renewal through a gateway is designed
  but not built.

Report vulnerabilities as described in [SECURITY.md](../SECURITY.md).
