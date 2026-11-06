//! The route planner on the asset's node (ROUTE_PLANNING_PLAN.md). Step 1.2 brings its settings: the one table of
//! named, documented, bounded settings that the operator's screen, the agent's tools and the node all read, the
//! built-in presets made of them, and the authority rules an agent's changes are held to.
//!
//! Plain data with no I/O and no wire types, so every rule is a unit test; the node maps its protobuf messages
//! onto these.

pub mod settings;
