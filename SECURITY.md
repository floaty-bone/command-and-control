# Security policy

Command and Control is built on the assumption that a vehicle will be captured: every node has its own identity,
every link is mutually authenticated, commands and critical data are signed, and anything arriving from a radio is
parsed by memory-safe code with size limits before it reaches the store. The model is described in
[docs/security.md](docs/security.md).

## Reporting a vulnerability

**Please do not open a public issue for a security problem.**

Report it privately through GitHub's
[private vulnerability reporting](https://github.com/floaty-bone/command-and-control/security/advisories/new) for this
repository. Include:

- the component (`c2-node`, `c2-agent`, the console, the firmware, the schemas),
- the commit you tested against,
- what an attacker needs (a peer certificate, a client connection, radio access, physical access to a node),
- steps to reproduce, and the impact you observed.

You will get an acknowledgement within five working days, and a fix or a mitigation plan as soon as the problem is
understood. Credit is given in the fix's commit and the changelog unless you ask otherwise.

## Scope

In scope:

- Bypassing mutual TLS, certificate roles or revocation on the mesh.
- Forging, replaying or reordering signed commands or data editions.
- Crashing or taking over a node through mesh traffic, the client API, a data file (`c2-node data import`) or an
  outside data source.
- A client acting beyond its role (operator, agent, workload) on the client API.
- The flight controller accepting a setpoint outside its envelope, or losing its contingency.

Out of scope:

- Limits already documented in [docs/security.md](docs/security.md#known-limits): the demo's CA made on the
  developer's machine, and the client API's lack of client authentication.
- Denial of service by flooding a link you already control.
- Findings in third-party dependencies without a demonstrated impact here (report those upstream).

## Supported versions

The project is pre-release. Fixes go to `master`; there are no maintained release branches.
