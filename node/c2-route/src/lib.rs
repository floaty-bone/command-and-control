//! The route planner on the asset's node (ROUTE_PLANNING_PLAN.md). Step 1.2 brings its settings: the one table of
//! named, documented, bounded settings that the operator's screen, the agent's tools and the node all read, the
//! built-in presets made of them, and the authority rules an agent's changes are held to.
//!
//! Step 2.1 brings each vehicle's performance model (`perf`): what a leg costs it through the wind and the day's
//! temperature, from its file in `node/vehicles/`.
//!
//! Step 3.1 brings the corridor `mesh` and the compiled constraints (`compile`): zones, the briefing, the models'
//! hazards, storm cells, terrain and threats as volumes in 4D, in the frame of the direct line (`geo`).
//!
//! Step 3.2 brings terrain masking (`mask`): where a line-of-sight threat can't see, ray by ray, worked out lazily.
//!
//! Step 3.3 brings `reach` (how far through the wind, and what any point costs to get to or back from) and the
//! `divert` table (every landing site filtered and ranked).
//!
//! Step 3.4 brings the 4D route `check`: a route walked ahead through the wind, both models and every constraint.
//!
//! Step 4.1 brings the `search`: a time-dependent multi-label A* over the mesh and its levels, through the wind.
//!
//! Step 4.2 brings Range and Fastest (`search::options`): the route described point by point with why, the same
//! corridor at other cost indices, the direct line at its best altitude, and an arrival time met by the cost index
//! and then a hold.
//!
//! Plain data with no wire types, so every rule is a unit test; the node maps its protobuf messages onto these.

pub mod check;
pub mod compile;
pub mod dem;
pub mod divert;
pub mod geo;
pub mod geoid;
pub mod geoid2008;
pub mod mask;
pub mod mesh;
pub mod minco;
pub mod par;
pub mod perf;
pub mod reach;
pub mod replan;
pub mod search;
pub mod settings;
pub mod shape;
pub mod tube;
pub mod view;
