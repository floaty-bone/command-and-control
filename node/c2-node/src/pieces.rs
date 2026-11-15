//! Large objects travel in pieces (MESH_DATA_PLAN.md step 2).
//!
//! An object is still named by the SHA-256 of the whole and stored whole. A holder splits one over `--piece-over-kb`
//! into `--piece-kb` pieces when it is asked, and answers with a manifest (each piece's SHA-256) and then piece by
//! piece; the asker checks each piece against the manifest, keeps it until the whole is in (so a cut transfer resumes
//! where it stopped), and checks the whole against its id. A lying manifest only fails at assembly: its pieces are
//! dropped and another holder's manifest used.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::pb::ObjectManifest;

/// One piece's size, bytes (`--piece-kb`).
static PIECE: AtomicUsize = AtomicUsize::new(64 * 1024);
/// Objects larger than this travel in pieces (`--piece-over-kb`).
static OVER: AtomicUsize = AtomicUsize::new(256 * 1024);

/// Sets the split this node serves with, from `--piece-kb` and `--piece-over-kb`.
pub fn set_sizes(piece_kb: usize, over_kb: usize) {
    PIECE.store(piece_kb.max(1) * 1024, Ordering::Relaxed);
    OVER.store(over_kb * 1024, Ordering::Relaxed);
}

/// Objects larger than this travel in pieces: bulk, which only a cable carries (MESH_DATA_PLAN.md step 3).
pub fn over() -> usize {
    OVER.load(Ordering::Relaxed)
}

/// Pieces of one object asked for at once.
pub const IN_FLIGHT: usize = 4;
/// A read on demand (a route check, an order's acceptance, the browser) waits this long, as a command does, then
/// stops, keeping the pieces that came.
pub const ON_DEMAND: Duration = Duration::from_secs(5);
/// After a read on demand runs out of time, or while a transfer has run longer than one may wait, reads on demand take
/// only what is held for this long, while the loader carries on.
pub const TOO_SLOW: Duration = Duration::from_secs(30);
/// How far back the arrival rate looks.
const RATE_WINDOW: Duration = Duration::from_secs(30);

/// The manifest this node answers with for an object it holds: the whole of a small one, the pieces' hashes of a
/// large one.
pub fn manifest(data: &[u8], content_type: &str) -> ObjectManifest {
    manifest_with(data, content_type, PIECE.load(Ordering::Relaxed), OVER.load(Ordering::Relaxed))
}

fn manifest_with(data: &[u8], content_type: &str, piece: usize, over: usize) -> ObjectManifest {
    if data.len() <= over {
        return ObjectManifest { content_type: content_type.into(), size: data.len() as u64, whole: data.to_vec(), ..Default::default() };
    }
    ObjectManifest {
        content_type: content_type.into(),
        size: data.len() as u64,
        piece_size: piece as u32,
        pieces: data.chunks(piece).map(|c| Sha256::digest(c).to_vec()).collect(),
        whole: Vec::new(),
    }
}

/// Piece `n` of an object split as `m` says, if there is one.
pub fn piece<'a>(data: &'a [u8], m: &ObjectManifest, n: usize) -> Option<&'a [u8]> {
    let size = m.piece_size as usize;
    if size == 0 || n >= m.pieces.len() {
        return None;
    }
    data.get(n * size..((n + 1) * size).min(data.len()))
}

/// Whether `bytes` are piece `n` of the manifest.
pub fn piece_ok(m: &ObjectManifest, n: usize, bytes: &[u8]) -> bool {
    m.pieces.get(n).is_some_and(|h| Sha256::digest(bytes).as_slice() == &h[..])
}

/// Whether a manifest is well formed: pieces that add up to its size. Checked before any piece is asked for.
pub fn sane(m: &ObjectManifest) -> bool {
    if !m.whole.is_empty() {
        return m.whole.len() as u64 == m.size;
    }
    let size = u64::from(m.piece_size);
    size > 0
        && m.pieces.iter().all(|h| h.len() == 32)
        && m.size <= crate::objects::max_for(&m.content_type) as u64
        && m.pieces.len() as u64 == m.size.div_ceil(size)
}

/// The whole object from its pieces in order, if they are all there and it hashes to `id`.
pub fn assemble(id: &str, pieces: &[Vec<u8>]) -> Option<Vec<u8>> {
    let whole: Vec<u8> = pieces.concat();
    (crate::objects::id_of(&whole) == id).then_some(whole)
}

/// The same manifest from two holders: same split, same pieces.
pub fn same(a: &ObjectManifest, b: &ObjectManifest) -> bool {
    a.content_type == b.content_type && a.size == b.size && a.piece_size == b.piece_size && a.pieces == b.pieces
}

/// How long to wait for one piece: its airtime and the others in flight before it, at the slower of the two links'
/// rates, there and back, with room to spare; ten seconds and the latency where neither is capped.
pub fn piece_timeout(piece_size: usize, rate_bytes_per_s: u32, latency_ms: u32) -> Duration {
    let there_and_back = Duration::from_millis(2 * u64::from(latency_ms));
    if rate_bytes_per_s == 0 {
        return there_and_back + Duration::from_secs(10);
    }
    let airtime = (IN_FLIGHT * piece_size) as f64 / f64::from(rate_bytes_per_s);
    there_and_back + Duration::from_secs_f64(airtime * 1.5) + Duration::from_secs(5)
}

/// What this node has taken in from peers: for the loading lines' rate, and the total.
#[derive(Default)]
pub struct Received {
    recent: Mutex<VecDeque<(Instant, String, usize)>>,
    total: AtomicU64,
}

impl Received {
    pub fn add(&self, id: &str, bytes: usize) {
        self.total.fetch_add(bytes as u64, Ordering::Relaxed);
        let mut r = self.recent.lock().expect("received");
        r.push_back((Instant::now(), id.to_string(), bytes));
        while r.front().is_some_and(|(at, ..)| at.elapsed() > RATE_WINDOW) {
            r.pop_front();
        }
    }

    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }

    /// Bytes a second over the last 30 s, by object id.
    pub fn rates(&self) -> HashMap<String, f64> {
        let mut out: HashMap<String, f64> = HashMap::new();
        let r = self.recent.lock().expect("received");
        for (at, id, n) in r.iter() {
            if at.elapsed() <= RATE_WINDOW {
                *out.entry(id.clone()).or_default() += *n as f64 / RATE_WINDOW.as_secs_f64();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 % 251) as u8).collect()
    }

    #[test]
    fn a_large_object_splits_and_assembles() {
        let data = object(10_000);
        let id = crate::objects::id_of(&data);
        let m = manifest_with(&data, "image/png", 4_096, 2_048);
        assert!(m.whole.is_empty() && sane(&m));
        assert_eq!(m.pieces.len(), 3);
        let pieces: Vec<Vec<u8>> = (0..3).map(|n| piece(&data, &m, n).unwrap().to_vec()).collect();
        assert_eq!(pieces[2].len(), 10_000 - 2 * 4_096);
        assert!((0..3).all(|n| piece_ok(&m, n, &pieces[n])));
        assert_eq!(assemble(&id, &pieces).as_deref(), Some(&data[..]));
        assert!(piece(&data, &m, 3).is_none());
    }

    #[test]
    fn a_small_object_comes_whole() {
        let data = object(1_000);
        let m = manifest_with(&data, "image/png", 4_096, 2_048);
        assert_eq!(m.whole, data);
        assert!(m.pieces.is_empty() && sane(&m));
    }

    #[test]
    fn half_the_pieces_held_the_rest_complete_it() {
        // Resuming is taking the pieces held and asking for the rest: what is held checks against the manifest.
        let data = object(20_000);
        let id = crate::objects::id_of(&data);
        let m = manifest_with(&data, "image/png", 4_096, 2_048);
        let held: Vec<(usize, Vec<u8>)> = (0..2).map(|n| (n, piece(&data, &m, n).unwrap().to_vec())).collect();
        assert!(held.iter().all(|(n, b)| piece_ok(&m, *n, b)));
        let missing: Vec<usize> = (0..m.pieces.len()).filter(|n| !held.iter().any(|(h, _)| h == n)).collect();
        assert_eq!(missing, [2, 3, 4]);
        let mut all: Vec<Vec<u8>> = held.into_iter().map(|(_, b)| b).collect();
        all.extend(missing.iter().map(|&n| piece(&data, &m, n).unwrap().to_vec()));
        assert_eq!(assemble(&id, &all).as_deref(), Some(&data[..]));
    }

    #[test]
    fn a_wrong_piece_or_a_lying_manifest_is_caught() {
        let data = object(10_000);
        let id = crate::objects::id_of(&data);
        let m = manifest_with(&data, "image/png", 4_096, 2_048);
        let mut bad = piece(&data, &m, 1).unwrap().to_vec();
        bad[0] ^= 1;
        assert!(!piece_ok(&m, 1, &bad), "a piece not matching its hash");
        // A manifest of other bytes: every piece matches it, and the whole fails its id.
        let mut other = data.clone();
        other[5] ^= 1;
        let lie = manifest_with(&other, "image/png", 4_096, 2_048);
        let pieces: Vec<Vec<u8>> = (0..3).map(|n| piece(&other, &lie, n).unwrap().to_vec()).collect();
        assert!((0..3).all(|n| piece_ok(&lie, n, &pieces[n])));
        assert!(assemble(&id, &pieces).is_none());
        assert!(!same(&m, &lie));
        // Pieces that don't add up to the size.
        let mut short = m.clone();
        short.pieces.pop();
        assert!(!sane(&short));
    }

    #[test]
    fn a_piece_waits_by_the_link() {
        // Four 64 KB pieces at 2 KB/s: 128 s of airtime, half again, and 5 s.
        let t = piece_timeout(65_536, 2_048, 0);
        assert_eq!(t.as_secs(), 197);
        assert_eq!(piece_timeout(65_536, 0, 100), Duration::from_millis(10_200));
    }
}
