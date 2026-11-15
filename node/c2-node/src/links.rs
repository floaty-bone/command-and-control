//! What kind of link a node is on (MESH_DATA_PLAN.md step 3).
//!
//! A connection's class comes from configuration, a `#radio` after its endpoint (`--connect tls/10.0.0.2:7447#radio`,
//! `--listen tls/0.0.0.0:7447#radio`); cable when not said. A node's class is that of its best live connection, read
//! from Zenoh's open links, or the harness's when it sets one. Bulk (an object sent in pieces) moves only between two
//! nodes on a cable; everything below commands keeps to its class's budget.

use crate::pb::LinkClass;

/// An endpoint as configured, split from its class: `tls/10.0.0.2:7447#radio` is the endpoint Zenoh is given and
/// radio. Cable when no class is said.
pub fn parse(configured: &str) -> Result<(String, LinkClass), String> {
    let Some((endpoint, class)) = configured.rsplit_once('#') else {
        return Ok((configured.to_string(), LinkClass::Cable));
    };
    let class = match class.to_ascii_lowercase().as_str() {
        "cable" => LinkClass::Cable,
        "radio" => LinkClass::Radio,
        "satcom" => LinkClass::Satcom,
        "cellular" => LinkClass::Cellular,
        other => return Err(format!("{configured}: unknown link class {other:?} (cable, radio, satcom, cellular)")),
    };
    Ok((endpoint.to_string(), class))
}

/// The class's name, as the browser and the logs say it.
pub fn name(class: LinkClass) -> &'static str {
    match class {
        LinkClass::Unspecified | LinkClass::Cable => "cable",
        LinkClass::Radio => "radio",
        LinkClass::Satcom => "satcom",
        LinkClass::Cellular => "cellular",
    }
}

/// How good a class is for data, higher better: cable, then cellular, radio, satcom.
fn rank(class: LinkClass) -> u8 {
    match class {
        LinkClass::Cable => 4,
        LinkClass::Cellular => 3,
        LinkClass::Radio => 2,
        LinkClass::Satcom => 1,
        LinkClass::Unspecified => 0,
    }
}

/// The best of some classes; unspecified when there are none.
pub fn best(classes: impl IntoIterator<Item = LinkClass>) -> LinkClass {
    classes.into_iter().max_by_key(|&c| rank(c)).unwrap_or(LinkClass::Unspecified)
}

/// Bytes a second a class may spend on everything below commands; 0 for no budget. The plan's settings table.
pub fn budget(class: LinkClass) -> u32 {
    match class {
        LinkClass::Unspecified | LinkClass::Cable => 0,
        LinkClass::Radio => 2_048,
        LinkClass::Satcom => 200,
        LinkClass::Cellular => 20_480,
    }
}

/// Whether bulk may move on this class: only a cable carries it (the user, 2026-11-14).
pub fn carries_bulk(class: LinkClass) -> bool {
    matches!(class, LinkClass::Cable | LinkClass::Unspecified)
}

/// An endpoint's protocol and port, which is what a link's local end shows of a listening endpoint (one listening on
/// `0.0.0.0` shows the address the link came in on).
fn proto_port(endpoint: &str) -> Option<(&str, &str)> {
    let endpoint = endpoint.split(['?', '#']).next()?;
    let (proto, addr) = endpoint.split_once('/')?;
    Some((proto, addr.rsplit_once(':')?.1))
}

/// The class of one open link, from its two ends: a link this node opened is known by its remote end among the
/// `connect` endpoints, one it accepted by its local end among the `listen` ones. Cable when neither says.
pub fn class_of_link(src: &str, dst: &str, connect: &[(String, LinkClass)], listen: &[(String, LinkClass)]) -> LinkClass {
    let strip = |s: &str| s.split(['?', '#']).next().unwrap_or(s).to_string();
    if let Some((_, c)) = connect.iter().find(|(e, _)| strip(e) == strip(dst)) {
        return *c;
    }
    if let Some((_, c)) = listen.iter().find(|(e, _)| proto_port(e).is_some() && proto_port(e) == proto_port(src)) {
        return *c;
    }
    LinkClass::Cable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_says_its_class() {
        assert_eq!(parse("tls/10.0.0.2:7447#radio").unwrap(), ("tls/10.0.0.2:7447".into(), LinkClass::Radio));
        assert_eq!(parse("tls/10.0.0.2:7447").unwrap(), ("tls/10.0.0.2:7447".into(), LinkClass::Cable));
        assert_eq!(parse("tcp/[::1]:7447#SATCOM").unwrap().1, LinkClass::Satcom);
        assert!(parse("tls/10.0.0.2:7447#wifi").is_err());
    }

    #[test]
    fn a_node_is_on_its_best_live_link() {
        let connect = vec![("tls/127.0.0.1:7447".to_string(), LinkClass::Radio)];
        let listen = vec![("tls/0.0.0.0:7448".to_string(), LinkClass::Cable), ("tls/0.0.0.0:7449".to_string(), LinkClass::Satcom)];
        // Opened by us to a radio peer.
        let radio = class_of_link("tls/127.0.0.1:53001", "tls/127.0.0.1:7447", &connect, &listen);
        assert_eq!(radio, LinkClass::Radio);
        // Accepted on the satcom port, the local end showing the address it came in on.
        let satcom = class_of_link("tls/192.168.1.4:7449", "tls/192.168.1.9:61000", &connect, &listen);
        assert_eq!(satcom, LinkClass::Satcom);
        assert_eq!(best([radio, satcom]), LinkClass::Radio);
        // Plugged in: a link on the cable port.
        let cable = class_of_link("tls/127.0.0.1:7448", "tls/127.0.0.1:62000", &connect, &listen);
        assert_eq!(best([radio, satcom, cable]), LinkClass::Cable);
        assert_eq!(best([]), LinkClass::Unspecified);
    }

    #[test]
    fn only_a_cable_carries_bulk_and_the_rest_keep_to_a_budget() {
        assert!(carries_bulk(LinkClass::Cable));
        assert!(!carries_bulk(LinkClass::Radio) && !carries_bulk(LinkClass::Satcom) && !carries_bulk(LinkClass::Cellular));
        assert_eq!(budget(LinkClass::Cable), 0);
        assert_eq!(budget(LinkClass::Radio), 2_048);
    }
}
