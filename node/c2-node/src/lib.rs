pub mod pb {
    include!(concat!(env!("OUT_DIR"), "/c2.v1alpha.rs"));
}

pub mod agent_proc;
pub mod alerts;
pub mod backoff;
pub mod capable;
pub mod cot;
pub mod crash;
pub mod db;
pub mod fits;
pub mod history;
pub mod hlc;
pub mod identity;
pub mod impair;
pub mod jobs;
pub mod lattice;
pub mod mcu;
pub mod mesh;
pub mod node;
pub mod objects;
pub mod onboard;
pub mod perf;
pub mod pki;
pub mod presets;
pub mod problems;
pub mod route;
pub mod rules;
pub mod server;
pub mod sources;
pub mod store;
pub mod symbology;
pub mod tasks;
pub mod team_orders;
pub mod teams;
pub mod uncertainty;
pub mod weather;
pub mod zones;
