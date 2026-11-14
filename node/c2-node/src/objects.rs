//! The object store's rules (MEDIA_PLAN.md): pictures an entity's media points at, kept by the SHA-256 of their bytes.
//!
//! Because an object's id is its hash, any copy checks itself: a node that fetches one from a peer needs no signature
//! to know it got the right bytes, only the id from an entity it already trusts.

use sha2::{Digest, Sha256};

/// The largest object taken. Under the mesh's message cap, so one fits in a peer's reply with room to spare.
pub const MAX_OBJECT: usize = 768 * 1024;
/// The largest terrain square: GLO-30's posts kept exact (TERRAIN_PLAN.md) are about 4 MB a square, flat or not, as
/// Float32 heights barely compress. An object travels as a reply of its own, not a sealed message, so the mesh's
/// message cap doesn't bind it; the id, its hash, checks it.
pub const MAX_TERRAIN_OBJECT: usize = 12 << 20;

/// The largest object of this content type.
pub fn max_for(content_type: &str) -> usize {
    if content_type == crate::weather::terrain::TERRAIN_TILE { MAX_TERRAIN_OBJECT } else { MAX_OBJECT }
}

/// What may be stored: images a browser shows in an `<img>`. Not SVG, which can carry script.
/// And a reference source's snapshot (`sources::FEATURES`) and a weather tile (`weather::TILE`), which the browser
/// decodes and never shows as is.
pub const CONTENT_TYPES: &[&str] = &[
    "image/jpeg",
    "image/png",
    "image/webp",
    crate::sources::FEATURES,
    crate::weather::TILE,
    crate::weather::RADAR,
    crate::weather::terrain::TERRAIN_TILE,
    crate::weather::overview::MAP_TILE,
    crate::editions::EDITION_SHEET,
];

/// How many objects of one content type a node keeps; the oldest of that type go first.
pub const KEEP: usize = 2000;
/// Radar: a picture every five minutes over each square in view, kept for about two hours of a busy view.
pub const KEEP_RADAR: usize = 600;
/// Terrain: a square is made once and never changes; a 500 km reach is about 1,300 of them.
pub const KEEP_TERRAIN: usize = 20_000;

/// The budget for objects of a content type.
pub fn keep_for(content_type: &str) -> usize {
    match content_type {
        crate::weather::RADAR => KEEP_RADAR,
        crate::weather::terrain::TERRAIN_TILE => KEEP_TERRAIN,
        _ => KEEP,
    }
}

/// An object's id: the SHA-256 of its bytes, in lowercase hex.
pub fn id_of(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Whether `id` could be an object's id at all, before it is looked up anywhere.
pub fn is_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Why an object is refused, if it is.
pub fn check(data: &[u8], content_type: &str) -> Result<(), String> {
    if data.is_empty() {
        return Err("empty object".into());
    }
    let max = max_for(content_type);
    if data.len() > max {
        return Err(format!("larger than {} KiB", max / 1024));
    }
    if !CONTENT_TYPES.contains(&content_type) {
        return Err(format!(
            "{content_type} isn't stored; images and source snapshots only"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_the_hash_of_the_bytes() {
        // SHA-256 of "abc", from FIPS 180-2.
        assert_eq!(
            id_of(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(is_id(&id_of(b"abc")));
        assert!(!is_id("../../etc/passwd"));
        assert!(!is_id(&"A".repeat(64)));
    }

    #[test]
    fn only_images_of_a_sensible_size_are_taken() {
        assert!(check(b"x", "image/jpeg").is_ok());
        assert!(check(b"", "image/jpeg").is_err());
        assert!(check(b"<svg/>", "image/svg+xml").is_err());
        assert!(check(&vec![0; MAX_OBJECT + 1], "image/png").is_err());
        // A terrain square of GLO-30's exact posts (about 4 MB) is taken; past its own cap it isn't.
        let square = crate::weather::terrain::TERRAIN_TILE;
        assert!(check(&vec![0; 4 << 20], square).is_ok());
        assert!(check(&vec![0; MAX_TERRAIN_OBJECT + 1], square).is_err());
    }
}
