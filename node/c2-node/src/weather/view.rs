//! What a node's operators are looking at with weather drawn (WEATHER_PLAN.md step 2). Each operator's browser
//! sends its view (`WeatherView`) as it moves; the node keeps the latest of each and publishes them together as one
//! entity of its own, `wxview-<node>`, carrying `WeatherWanted`. A gateway with internet reads every such entity
//! and fetches the fine grid over the boxes for the run it holds (`wanted` in this module's parent). The entity
//! expires a quarter of an hour after the last view, so a closed browser stops costing fetches by itself.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use crate::node::Node;
use crate::pb::{Aliases, Entity, WeatherBox, WeatherWanted};
use crate::sources::{publish, timestamp};

/// How long a view counts after it was last sent, and how long the entity lives after the last.
const VIEW_LIFE_MS: i64 = 15 * 60_000;
/// The most boxes one node asks for, and the widest a box may be: zoomed out, the world grid is drawn instead.
const MAX_BOXES: usize = 6;
const MAX_SPAN_DEG: f64 = 30.0;

/// Each node's operators' views, by the operator's client: when sent, and the boxes. Keyed by node so the nodes of
/// a test mesh in one process keep theirs apart.
type Views = HashMap<String, HashMap<String, (i64, Vec<WeatherBox>)>>;
static VIEWS: LazyLock<Mutex<Views>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn entity_id(node_id: &str) -> String {
    format!("wxview-{node_id}")
}

/// Takes one operator's view, and publishes the node's views as they now are.
pub async fn take(node: &Node, client: &str, boxes: &[WeatherBox]) -> Result<String, String> {
    let boxes: Vec<WeatherBox> = boxes.iter().filter_map(clean).take(MAX_BOXES).collect();
    let now = Node::now_ms();
    let all: Vec<WeatherBox> = {
        let mut views = VIEWS.lock().map_err(|_| "views poisoned")?;
        let mine = views.entry(node.node_id.clone()).or_default();
        if boxes.is_empty() {
            mine.remove(client);
        } else {
            mine.insert(client.to_string(), (now, boxes));
        }
        mine.retain(|_, (at, _)| now - *at < VIEW_LIFE_MS);
        mine.values().flat_map(|(_, b)| b.iter().cloned()).take(MAX_BOXES).collect()
    };
    let id = entity_id(&node.node_id);
    publish(node, entity(&id, all, now)).await;
    Ok(id)
}

fn entity(id: &str, boxes: Vec<WeatherBox>, now: i64) -> Entity {
    Entity {
        entity_id: id.to_string(),
        is_live: true,
        // Empty, it lives a moment, so it is withdrawn everywhere rather than kept.
        expiry_time: Some(timestamp(now + if boxes.is_empty() { 1_000 } else { VIEW_LIFE_MS })),
        aliases: Some(Aliases {
            name: "Weather in view".into(),
            ..Default::default()
        }),
        weather_wanted: Some(WeatherWanted { boxes }),
        ..Default::default()
    }
}

/// A box made sane: finite, latitudes in order and on the globe, no wider than `MAX_SPAN_DEG`; None if it can't be.
fn clean(b: &WeatherBox) -> Option<WeatherBox> {
    let ok = [b.south, b.west, b.north, b.east].iter().all(|v| v.is_finite());
    if !ok {
        return None;
    }
    let south = b.south.clamp(-90.0, 90.0);
    let north = b.north.clamp(-90.0, 90.0);
    let west = c2_wx::wrap_lon(b.west);
    let east = c2_wx::wrap_lon(b.east);
    let width = (east - west).rem_euclid(360.0);
    if north <= south || north - south > MAX_SPAN_DEG || width > MAX_SPAN_DEG {
        return None;
    }
    Some(WeatherBox { south, west, north, east })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_cleaned_or_refused() {
        let b = |s, w, n, e| WeatherBox { south: s, west: w, north: n, east: e };
        assert_eq!(clean(&b(30.0, -10.0, 35.0, -5.0)), Some(b(30.0, -10.0, 35.0, -5.0)));
        // Across the dateline: west past east, a narrow box all the same.
        assert!(clean(&b(10.0, 175.0, 15.0, -175.0)).is_some());
        // Too wide (zoomed out: the world grid is drawn), upside down, or not numbers.
        assert_eq!(clean(&b(0.0, -40.0, 10.0, 0.0)), None);
        assert_eq!(clean(&b(35.0, -10.0, 30.0, -5.0)), None);
        assert_eq!(clean(&b(f64::NAN, -10.0, 35.0, -5.0)), None);
    }
}
