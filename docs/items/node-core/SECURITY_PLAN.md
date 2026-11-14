# Node core: security

Phase 5 of [ARCHITECTURE.md §14](../../architecture/ARCHITECTURE.md#14-from-todays-app-to-this). Builds on the three-node mesh from
[REPLICATION_PLAN.md](./REPLICATION_PLAN.md). The threat model is §10's: **assume an asset will be captured.**

**Goal:** a node can't be impersonated. A captured or rogue node can't speak for another, can't issue orders it
isn't entitled to, and is shut out of the mesh once revoked. A relay can't tamper with what it passes on. All of
it is visible in the link popover, and the three-node demo still runs with one command.

---

## Decisions

| Topic | Choice | Why |
| --- | --- | --- |
| Identity | Each node has an **Ed25519** key pair and a certificate signed by the group's CA: `{node_id, role, public key, issued, expires, serial}`, as Protobuf | Small (≈150 bytes, fits a narrow link), fast to verify, pure Rust (`ed25519-dalek`, no C toolchain on Windows). X.509 only where TLS demands it (step 6) |
| Where trust is checked | **Every message is signed by its sender** and checked against its certificate, end to end, not only per hop | Messages cross relays (§5.2). mTLS alone proves who the *next hop* is, not who *wrote* the message. A relay could otherwise forge anything |
| Role | Taken from the certificate, never from the node's own presence or `--role` claim | A captured asset can say it's an operator; its certificate can't |
| Forwarded records | A record passed on by store-and-forward travels inside its **owner's original signed message** | A relay can withhold a record but not change it. Zones are the exception: any operator may edit them, so a zone is accepted from any operator |
| Commands | Signed by the issuing node, with an expiry (`deliver_before`) and a nonce; the owner checks the issuer's role per request type before it acts | §6: authenticated, late orders rejected, replays refused |
| Revocation | A list signed by the CA, spread as a durable record (newest serial wins) | §10: reaches every node without a gateway. Revoked nodes' messages are dropped everywhere |
| Dev keys | `c2-node pki` makes a CA and the three demo nodes' keys in `node/pki/` (git-ignored); `npm run dev` runs it first, and it does nothing if they exist | The demo keeps working with one command |
| Unsigned mode | None. A node without keys doesn't join the mesh | Two modes would mean testing both, and the insecure one is what ends up deployed |

**Workflow:** one commit per step, with the step marked ✅ here and an *As built* note, and `docs/PROGRESS.md`
updated.

---

## Steps

### Step 1 — Node identities ✅

- `security.proto`: `NodeCertificate` and `SignedCertificate { certificate (bytes), signature }`.
- `src/pki.rs`: make a CA, issue a certificate, verify one against the CA key (signature, node id, expiry).
- `c2-node pki --dir node/pki --node asset-1:asset --node ops-1:operator …` writes `ca.key`, `ca.pub`,
  `<node>.key`, `<node>.cert`, skipping any that exist. Nodes take `--pki node/pki` and refuse to start without
  their key and certificate.
- Presence carries the node's certificate. A peer whose certificate doesn't check out is never counted as up.

*Visible:* a node started with another CA's keys never appears in the popover, and the node logs why once. Test:
issue/verify round trip; a wrong CA, a wrong node id and an expired certificate are refused.

*Superseded in part by item 19 step 2 (2026-11-14): a certificate also carries rights beyond its role (`data`, to sign
data editions), issued with `c2-node pki --node <id>:<role>:data`; see
[CRITICAL_DATA_PLAN.md](../19-critical-data/CRITICAL_DATA_PLAN.md).*

*As built:* `security.proto` holds `NodeCertificate` (node id, role, group, public key, issued, expires, serial)
and `SignedCertificate`. `src/pki.rs` signs and checks them with `ed25519-dalek`. A certificate checks out only if
the group's CA signed it and it names the sender's node id and group and hasn't expired. Certificates are valid for
30 days. `c2-node pki --dir node/pki --node asset-1:asset …` makes the CA and each node's key and certificate,
keeps keys that exist, and re-issues a certificate that is missing, for another role, or within a day of expiry.
Nodes load theirs with `--pki` and won't start without them. **`--role` is gone:** the role is the certificate's.
Presence carries the certificate, and a peer comes up only once it checks out, with the certificate's role. The
popover is unchanged, because every peer it lists is now verified, and a "Verified" mark on every row would say
nothing. `npm run dev` runs `c2-node pki` after the build; `node/pki/` is git-ignored. Tests: three in `pki.rs`
and `a_node_whose_certificate_does_not_check_out_never_comes_up`; the mesh tests take certificates from a fixed test
CA. Live, on spare ports: three nodes came up with their certificate roles, and `sim:smoke` passed from ops-2.

### Step 2 — Every message signed ✅

- On the wire, a `PeerMessage` is wrapped in `Sealed { message (bytes), signature }`. The receiver looks up the
  sender's certificate (learned from presence, or carried in the first message), checks the signature and that
  `origin_node` matches the certificate, then decodes. Anything else is dropped and counted.
- Size limit: a sealed message over 1 MiB is dropped before decoding (§10 untrusted input).
- `LinkStatus.rejected` counts dropped messages; the popover shows it when non-zero.

*Visible:* a test node with its own key, using a real node's id, can't move that node's assets. The popover reads
"3 rejected". Test: forged, altered and oversized messages are all dropped; the honest mesh is unaffected.

*As built:* Every `PeerMessage` goes out inside a `Sealed` (`security.proto`) with the sender's Ed25519 signature
over its exact bytes. A receiver checks it against the key of the node the message names as its origin, so it holds
across relays: a forgery sent to ops-1 was rejected by ops-2 too. Payloads over 1 MiB are dropped unread.
**Changed from the plan:** the plan had keys learned only from presence. Then every digest, record or link setting
that beat the sender's first presence was lost, and six mesh tests failed. Now every message except positions also
carries the sender's certificate (about 150 bytes), so it can be checked at once. Positions go without it, because
they are most of the traffic and the next one replaces a dropped one. A message from an unknown node with no
certificate is dropped without counting it. A node whose certificate fails is logged once, not counted every two
seconds. `LinkStatus.rejected` counts what was dropped, and the popover adds "· 4 rejected" to its status line
when it isn't zero. **Found and fixed:** the link status a client gets when it subscribes was half-built, with
`queued`, `syncing` and the interval always 0. It is now the node's own `link_status`. `examples/rogue.rs` is a
Zenoh client with no certificate. It sends three messages claiming to be asset-1, signed with the wrong key, and one
oversized message. Test: `forged_altered_and_oversized_messages_are_dropped` covers a wrong key, bytes changed after
signing, and an oversized payload. The same message signed with the right key then gets through. Live, on spare
ports: ops-1 and ops-2 each reported `rejected=4` after the rogue ran, and `sim:smoke` passed from ops-2. Not
checked in Chrome: the extension wasn't connected.

### Step 3 — Signed commands and roles ✅

- `PeerCommand` gains `deliver_before` and `nonce`; it is sealed like any message. The owning node refuses a
  command that is late, already seen, or from a node whose role may not make it.
- Roles (from the certificate): operators may issue tasks, stops, classifications, zone deletes and link settings;
  an asset node may publish only its own entities and alerts, and answer for its own tasks.
- The role check moves from the client role to the certificate role for everything that comes from a peer.

*Visible:* a node with an asset certificate that sends a task gets "Not permitted: asset nodes can't issue
orders". Test: replayed, late and wrong-role commands are refused with a reason.

*As built:* A routed command (`PeerCommand`) now carries `deliver_before_ms` (10 s ahead on the asking node's
clock) and a random `nonce`. It travels sealed and signed, always with the asker's certificate. Before any of it
reaches the task manager, the owning node checks four things, and a refusal comes back as the reason:
- it is signed by the node named in `owner` ("not signed by ops-1");
- that node's certificate says operator ("Not permitted: asset nodes can't give orders");
- it isn't past its deadline, allowing 30 s of clock skew ("Arrived too late"), nor implausibly far ahead;
- its nonce hasn't been carried out before ("Already carried out"). Nonces are kept until their deadline passes.

Before this, `carry_out` ran every routed command as an operator's, whoever sent it. Records from peers are
checked against the role in the sender's certificate. Corrections must come from an operator. Zones and link
settings are taken only from an operator, whoever relays them, and digests of zones from other nodes aren't asked
of. A task update must come from the node that owns its assignee, and before this any node could rewrite any task.
Refusals count in `LinkStatus.rejected`. The role comes from the certificate the message carried, not only from the
peer table. As in step 2, records arrive before the sender's presence, and four mesh tests caught it.
**Consequence:** a zone drawn by a workload on an asset node stays on that node. Zones are an operator's to draw.
`a_node_keeps_only_what_is_in_its_scope` now uses a durable entity with no position, not a zone. The rogue example
also orders asset-1 about in ops-1's name and prints the refusal. Tests:
`only_operators_give_orders_and_each_is_carried_out_once_and_in_time` (an asset node's order, a replay, a late
order, a wrong key) and `zones_from_an_asset_node_are_not_taken`. Live, on spare ports: the rogue's order came back
"refused: not signed by ops-1", and `sim:smoke` (from ops-2), `sim:partition` and `sim:partition -- --three`
passed.

### Step 4 — Forwarded records keep their owner's signature ✅

- A node keeps, beside each record it holds for another owner, the owner's sealed message that brought it (a
  `seals` table). Anti-entropy forwards that sealed message instead of re-signing the record as its own.
- A record arriving with `record_owner` set must be inside a seal from that owner. Zones are accepted from any
  operator.

*Visible:* nothing changes on a healthy mesh. Test: a relay that alters a record it forwards (a track's position,
a task's status) is caught; the three-node partition test still passes.

*As built:* **Simpler than the plan.** A relay doesn't wrap the record with a signature of its own. It sends the
owner's original `Sealed` bytes as they arrived. The receiver checks them like any message, against the owner's
signature and the certificate inside, so it can't tell, and doesn't need to know, that they came the long way.
A node keeps, for each record it holds for another node, the sealed message that brought it, in `State::seals` and
a new `seals` table. It does so only when the record was accepted, so the seal is always the version held.
`Mesh::offered` lists what a node can pass on: its own records, every zone, and other nodes' records it holds a
seal for. Digests offer only those, and `on_want` sends the seal for another node's record. `record_owner` is
retired: a message that sets it is refused, which shuts the hole. Before this, any node with a good certificate
could say "this is ops-1's correction" and be believed. Zones are still signed by whoever passes them on, since
anyone may edit them, and are taken only from operators (step 3). **Known gap:** a record held from a database
older than this step has no seal, so it isn't passed on until its owner sends it again. Test:
`a_record_passed_on_keeps_its_owners_seal_and_a_relay_cant_write_for_another`. asset-1 leaves; ops-2 joins through
ops-1 and gets the record in asset-1's seal, which survives a restart. An operator node with a good certificate then
sends a changed copy "for asset-1" and is refused. The existing store-and-forward tests pass through seals now.
Live, on the databases from earlier runs: `sim:smoke`, `sim:partition` and `sim:partition -- --three` passed, and
after a sync round all three nodes read "In sync" with nothing rejected.

### Step 5 — Revocation ✅

- `RevocationList { serial, revoked: [node_id], issued }`, signed by the CA. `c2-node pki revoke <node>` writes a
  new list; an operator node loads it with `PublishRevocations` from a client, or from `--pki` on start.
- It spreads as a durable record (anti-entropy, newest serial wins). On receipt, every node drops the revoked
  node's peer entry and its future messages and commands, and stores the list.

*Visible:* revoke `ops-2`: within a sync round every node's popover shows it as "Revoked", and its orders and zone
edits stop arriving. Test: revocation reaches a node two hops away and survives a restart.

*As built:* `RevocationList { group, serial, issued, revoked }` and `SignedRevocations` live in `security.proto`.
`c2-node pki --revoke ops-2` adds ops-2 to the CA's list in `revoked.bin`, with a new serial, and needs
`ca.key`. A list reaches the mesh in two ways: `PublishRevocations` from an operator client, or `revoked.bin`
in a node's `--pki` folder at start. `Mesh::adopt` takes a list up if the CA signed it and its serial beats the one
held. It stores the list (`meta`), marks every listed peer down and revoked, and passes the list on. Anti-entropy
carries it as `RECORD_KIND_REVOCATIONS`, a single record stamped with its serial that anyone may pass on.
From then on a revoked node's messages are dropped on arrival. They aren't counted as rejected, since the node is
expected to keep trying. Its commands are refused with "ops-2 is revoked". `PeerEvent.revoked` makes the popover
row read "Revoked", grey, with no Cut button, and the top bar doesn't count the node as unreachable. `npm run
revoke -- ops-2` does both halves: the CA's list, then the hand-off to ops-1. `C2_PKI` points it at another key
folder. **Known gap:** a revoked node can still *listen*. Every node ignores what it says, but nothing stops its
peers' publications reaching it. That needs the link layer to drop it (step 6) or encryption to members only.
Test: `a_revocation_reaches_every_node_and_shuts_the_revoked_one_out`. The list is handed to ops-2 and reaches
asset-1 two hops away. ops-1 then shows asset-1 revoked and takes no more of its updates. An older list doesn't
replace it, it survives a restart, and a workload can't publish one. A `pki.rs` test covers signing, serials and
the group. Live, with a copy of the demo keys: `npm run revoke -- ops-2` against ops-1 turned ops-2 "revoked" on
ops-1 and asset-1 within 3 s. The smoke test from ops-2 then failed at its order with "ops-2 is revoked", and
`node/pki` was left untouched.

### Step 6 — mTLS on the links ✅

- Zenoh's TLS transport (`tls/…` endpoints) with mutual authentication. Each node gets an X.509 certificate for its
  key from the same CA (`rcgen`), and `npm run dev` switches to `tls/` endpoints.
- If Zenoh's TLS build needs a C toolchain this machine lacks, record that and stop at the signature layer, which
  already gives end-to-end authenticity; TLS then only adds link confidentiality.

*Visible:* a plain `tcp/` connection to a node's port is refused. Then: `sim:smoke`, `sim:partition` and
`sim:partition -- --three` pass; update ARCHITECTURE.md §14 (phase 5 done) and PROGRESS.md's **Now** line.

*As built:* The C-toolchain worry was unfounded. Zenoh's TLS uses `ring`, which builds with the MSVC compiler the
SQLite build already needs. The X.509 side is **a second CA beside the Ed25519 one**, made by `rcgen` (ECDSA
P-256), not the same key. Turning an Ed25519 key into the PKCS#8 that rcgen and ring take would have bought
nothing: the Ed25519 certificate is still what a node is judged by, end to end, and TLS only decides who may open
a link. `c2-node pki` writes `tls-ca.pem` / `tls-ca.key.pem` and `<node>.tls.pem` / `<node>.tls.key.pem`. It issues
a node's link certificate with its own, with the same 30 days, and adds the missing files to an older folder.
`Identity` carries the PEM text (`Tls`). `Mesh::start` hands it to Zenoh inline (`*_base64`). It sets
`enable_mtls` so both ends must show a certificate from the group's link CA, and `close_link_on_expiration`.
`verify_name_on_connect` is off: a radio address says nothing about who is at it, and the Ed25519 layer settles
that. `npm run dev` now links over `tls/`. Test: `links_run_mutual_tls_and_turn_away_anyone_without_the_groups_certificate`.
Two nodes link over TLS and the picture crosses. A client with the group's link certificate gets a session, which
shows the next three checks mean something. Plain TCP, TLS with no certificate, and a certificate from another CA
are all turned away. Live, on fresh keys: `sim:smoke`, `sim:partition` and `sim:partition -- --three` passed over
TLS, and the rogue can no longer open a session at all. **Still open:** a revoked node keeps its TLS certificate
until it expires (up to 30 days), so it can still link and *listen*. Its words are ignored everywhere (step 5).
Closing it needs Zenoh's access control by certificate name, which is fixed when a session opens: a node would
reopen its session when a list arrives. That is the first thing to pick up if it matters before the gateway.

---

## Out of scope

Keeping a revoked node from *listening* (see step 6), encryption at rest (SQLCipher needs OpenSSL here; revisit
with the gateway), key renewal through a gateway,
authenticating browser and workload clients on the local WebSocket API (they run on the node's own host), and
per-key-expression ACLs inside Zenoh (the role checks run in the node, which sees every message anyway).
