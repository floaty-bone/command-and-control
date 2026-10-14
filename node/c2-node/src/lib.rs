//! The C2 node core: the process that holds the picture on one node.
//!
//! See `docs/ARCHITECTURE.md` (§2.2) for what it is for, and `docs/plans/NODE_CORE_PLAN.md` for
//! how it is being built.

/// The schema from `proto/`, compiled by `build.rs`.
pub mod pb {
    include!(concat!(env!("OUT_DIR"), "/c2.v1alpha.rs"));
}

pub mod hlc;
pub mod store;
pub mod tasks;
