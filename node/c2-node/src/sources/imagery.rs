//! Satellite pictures (WEATHER_PLAN.md step 4): Meteosat's, GOES's and Himawari's infrared, each from its own map
//! service, stitched by longitude where the satellites meet. They are for the operator to look at, not decision
//! data (the storm cells, the models' cloud and the radar are), so nothing is held on board: the node publishes the
//! source and checks every few minutes that its service answers, and the operator's browser asks the service for
//! a picture of its view.

use std::sync::Arc;
use std::time::Duration;

use super::file::SourceFile;
use super::{entity_of, http, publish, source_of, timestamp, Status};
use crate::node::Node;
use crate::pb::{Imagery, SourceState};

/// A picture of a corner of the source's area, small, as a check that the service answers with one.
fn probe_url(f: &SourceFile) -> String {
    let [s, w, _, _] = f.bounds.expect("checked when read");
    format!(
        "{}{}SERVICE=WMS&REQUEST=GetMap&VERSION=1.3.0&LAYERS={}&STYLES={}&CRS=EPSG:4326&BBOX={},{},{},{}&WIDTH=16&HEIGHT=16&FORMAT=image/png&TRANSPARENT=TRUE",
        f.url,
        if f.url.contains('?') { "&" } else { "?" },
        http::encode(f.wms_layer.as_deref().unwrap_or_default()),
        http::encode(f.wms_style.as_deref().unwrap_or_default()),
        s,
        w,
        s + 1.0,
        w + 1.0
    )
}

/// Publishes the source, and checks its service every `every`, for as long as the node runs.
pub async fn keep(node: Arc<Node>, f: SourceFile) {
    let every = f.every().expect("checked when read");
    crate::sources::lease::turn(&node, &f.id).await;
    tokio::spawn(crate::sources::lease::renew(node.clone(), f.id.clone()));
    let mut status = Status { state: SourceState::Starting, counts: vec![0; f.layers.len()], ..Default::default() };
    loop {
        crate::sources::lease::turn(&node, &f.id).await;
        let url = probe_url(&f);
        let req = http::Request { url: &url, form: None, timeout: Duration::from_secs(60), max_bytes: 2_000_000, range: None };
        match http::fetch(&req).await {
            Ok(body) if body.starts_with(b"\x89PNG") => {
                status.state = SourceState::Ok;
                status.error.clear();
                status.fetched_ms = Node::now_ms();
            }
            Ok(body) => {
                status.state = SourceState::Unreachable;
                status.error = format!("answered without a picture: {}", String::from_utf8_lossy(&body[..body.len().min(120)]).trim());
            }
            Err(why) => {
                status.state = SourceState::Unreachable;
                status.error = why;
            }
        }
        let mut source = source_of(&f, &status);
        let [south, west, north, east] = f.bounds.expect("checked when read");
        source.imagery = Some(Imagery {
            wms_layer: f.wms_layer.clone().unwrap_or_default(),
            wms_style: f.wms_style.clone().unwrap_or_default(),
            south,
            west,
            north,
            east,
            kind: f.imagery.clone().unwrap_or_else(|| "infrared".into()),
        });
        if status.fetched_ms > 0 {
            source.fetched_time = Some(timestamp(status.fetched_ms));
        }
        publish(&node, entity_of(&f.id, source)).await;
        tokio::time::sleep(every).await;
    }
}
