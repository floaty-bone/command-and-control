//! History in a build without the bridges (MESH_DATA_PLAN.md step 7): a drone's node keeps none, and says so. The
//! same names as `history.rs`, so the node is written once; a gateway's build has the real one (Parquet).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::node::Node;
use crate::pb::TrailPoint;

const NONE: &str = "this build keeps no history: a gateway's does";

/// Never made: `node.history` stays unset, and the node asks a gateway.
pub struct Recorder;

impl Recorder {
    pub fn trail(&self, _entity_id: &str, _since_ms: i64, _until_ms: i64) -> Result<Vec<TrailPoint>, String> {
        Err(NONE.into())
    }
}

/// As `history.rs` reports a table.
#[derive(Debug, PartialEq)]
pub struct Summary {
    pub table: String,
    pub files: usize,
    pub rows: i64,
    pub span: Option<(i64, i64)>,
}

pub fn summarize(_dir: &Path) -> Result<Vec<Summary>, String> {
    Err(NONE.into())
}

/// Said and gone on: the node runs without one, asking a gateway for history.
pub fn spawn(_node: Arc<Node>, _dir: PathBuf) -> Result<(), String> {
    tracing::warn!("{NONE}; ignoring --history");
    Ok(())
}
