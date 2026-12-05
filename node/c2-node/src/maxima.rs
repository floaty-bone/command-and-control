//! Each terrain square's block maxima (`c2_route::dem::Maxima`), made here once for every square held: the highest
//! post in each block of 32 × 32 posts, 3.4 KB a square. The planner's coarse looks (the track pass's 8 km cells, the
//! reach) read these instead of decoding every square they cross (a 5,400 km order over Morocco's 1,900 squares spent
//! 130 s of its budget decoding them). Derived from the posts, never sent: every node makes its own, in the
//! background, for squares however they came (fetched, loaded from a peer, imported), the ones held before included.
//! A square with none yet is read from its posts, as before.

use std::sync::Arc;
use std::time::Duration;

use c2_route::dem::MAXIMA_BLOCK;

use crate::node::Node;
use crate::weather::terrain::TERRAIN_TILE;

/// Between passes once every square has its maxima.
const EVERY: Duration = Duration::from_secs(60);
/// The first pass waits a little for the node to start.
const FIRST_AFTER: Duration = Duration::from_secs(10);
/// Squares asked for at once.
const BATCH: usize = 64;

/// Passes for as long as the node runs.
pub async fn run(node: Arc<Node>) {
    tokio::time::sleep(FIRST_AFTER).await;
    loop {
        let made = pass(&node).await;
        if made > 0 {
            tracing::info!(made, "terrain block maxima made");
        }
        tokio::time::sleep(EVERY).await;
    }
}

/// Makes the maxima of every square held that has none, and lets go of those whose square is gone. Returns how many
/// were made.
pub async fn pass(node: &Node) -> usize {
    let mut made = 0;
    loop {
        let ids = match node.state.lock().await.db.without_maxima(TERRAIN_TILE, BATCH) {
            Ok(ids) => ids,
            Err(e) => {
                tracing::warn!(error = %e, "couldn't list the squares without block maxima");
                return made;
            }
        };
        if ids.is_empty() {
            break;
        }
        for id in ids {
            // Read as every reader does: checked against its id before its first use. A square that fails its check
            // is dropped, and gets its maxima when a good copy is held.
            let Some((_, bytes)) = node.local_object(&id).await else { continue };
            let enc = tokio::task::spawn_blocking(move || {
                crate::onboard::decode_square(&bytes).map(|s| s.maxima(MAXIMA_BLOCK).encode())
            })
            .await
            .ok()
            .flatten()
            // One that doesn't decode is marked done (empty: read as none), so it isn't tried again each pass.
            .unwrap_or_default();
            if let Err(e) = node.state.lock().await.db.put_maxima(&id, &enc) {
                tracing::warn!(error = %e, "couldn't keep a square's block maxima");
                return made;
            }
            made += 1;
        }
    }
    let _ = node.state.lock().await.db.drop_orphan_maxima();
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_square_held_gets_its_maxima_once_and_loses_them_with_it() {
        let node = Node::new("n");
        let mut tile = c2_wx::Tile::new(c2_wx::TERRAIN, 0, (31.0, -8.0), (0.01, 0.01), (40, 40), vec![0], Vec::new());
        tile.field_mut("elev").values = (0..40 * 40).map(|k| (k % 97) as f32 * 10.0).collect();
        let bytes = tile.encode();
        let sq = crate::onboard::decode_square(&bytes).expect("a square");
        let id = crate::objects::id_of(&bytes);
        node.state.lock().await.db.put_object(&id, TERRAIN_TILE, &bytes, usize::MAX).unwrap();
        assert_eq!(pass(&node).await, 1);
        assert_eq!(pass(&node).await, 0, "made once");
        let kept = node.state.lock().await.db.maxima(&id).expect("kept");
        assert_eq!(c2_route::dem::Maxima::decode(&kept), Some(sq.maxima(MAXIMA_BLOCK)));
        node.state.lock().await.db.drop_object(&id).unwrap();
        pass(&node).await;
        assert!(node.state.lock().await.db.maxima(&id).is_none(), "let go with its square");
    }
}
