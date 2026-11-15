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

/// What this node has taken in from peers: for the loading lines' rate and holder, and the total.
#[derive(Default)]
pub struct Received {
    /// When, which object, from which holder ("" when not known), how many bytes.
    recent: Mutex<VecDeque<(Instant, String, String, usize)>>,
    total: AtomicU64,
}

impl Received {
    pub fn add(&self, id: &str, from: &str, bytes: usize) {
        self.total.fetch_add(bytes as u64, Ordering::Relaxed);
        let mut r = self.recent.lock().expect("received");
        r.push_back((Instant::now(), id.to_string(), from.to_string(), bytes));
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
        for (at, id, _, n) in r.iter() {
            if at.elapsed() <= RATE_WINDOW {
                *out.entry(id.clone()).or_default() += *n as f64 / RATE_WINDOW.as_secs_f64();
            }
        }
        out
    }

    /// Bytes over the last 30 s by object and holder (MESH_DATA_PLAN.md step 4).
    pub fn holders(&self) -> HashMap<String, HashMap<String, usize>> {
        let mut out: HashMap<String, HashMap<String, usize>> = HashMap::new();
        let r = self.recent.lock().expect("received");
        for (at, id, from, n) in r.iter() {
            if at.elapsed() <= RATE_WINDOW && !from.is_empty() {
                *out.entry(id.clone()).or_default().entry(from.clone()).or_default() += n;
            }
        }
        out
    }
}

/// A holder of an object as the asker sees it (MESH_DATA_PLAN.md step 4).
#[derive(Debug, Clone, PartialEq)]
pub struct Holder {
    pub id: String,
    /// An asset's node: it serves only what no other holder has, its link and time being its own.
    pub asset: bool,
    /// Reached through another node rather than directly: its bytes cross two links.
    pub via: bool,
    /// Bytes a second its pieces came at, measured; None until one has.
    pub rate: Option<f64>,
}

/// A holder at less than this share of the best measured rate is slow.
const SLOW: f64 = 1.0 / 3.0;

/// Holders best first: not an asset, then direct, then not slow, then by id. Each with its rank, equal for holders
/// that share it.
pub fn rank(holders: &[Holder]) -> Vec<(u8, &Holder)> {
    let best = holders.iter().filter_map(|h| h.rate).fold(0.0, f64::max);
    let key = |h: &Holder| {
        let slow = h.rate.is_some_and(|r| r < best * SLOW);
        u8::from(h.asset) << 2 | u8::from(h.via) << 1 | u8::from(slow)
    };
    let mut out: Vec<(u8, &Holder)> = holders.iter().map(|h| (key(h), h)).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    out
}

/// Whom to ask for piece `n`: of the holders not yet tried for it, those sharing the best rank, the pieces spread
/// over them. None when every holder has been tried.
pub fn pick<'a>(n: usize, ranked: &[(u8, &'a Holder)], tried: &[String]) -> Option<&'a Holder> {
    let left: Vec<&(u8, &Holder)> = ranked.iter().filter(|(_, h)| !tried.contains(&h.id)).collect();
    let best = left.first()?.0;
    let top: Vec<&Holder> = left.iter().take_while(|(r, _)| *r == best).map(|(_, h)| *h).collect();
    Some(top[n % top.len()])
}

/// A running average of a holder's rate: the new measure weighs a quarter.
pub fn blend(was: Option<f64>, now: f64) -> f64 {
    was.map_or(now, |w| w * 0.75 + now * 0.25)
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

    fn holder(id: &str, asset: bool, via: bool, rate: Option<f64>) -> Holder {
        Holder { id: id.into(), asset, via, rate }
    }

    #[test]
    fn an_asset_last_direct_before_via_slow_behind_and_unmeasured_counted_fast() {
        let hs = [
            holder("ops-2", false, false, None),
            holder("asset-1", true, false, Some(1e6)),
            holder("ops-1", false, false, Some(60_000.0)),
            holder("store-2", false, true, Some(1e6)),
            holder("store-1", false, false, Some(1e6)),
        ];
        let order: Vec<&str> = rank(&hs).iter().map(|(_, h)| h.id.as_str()).collect();
        // ops-2, unmeasured, counts as fast; ops-1 at 6% of the best is slow; the asset's node last, however fast.
        assert_eq!(order, ["ops-2", "store-1", "ops-1", "store-2", "asset-1"]);
    }

    #[test]
    fn pieces_spread_over_the_best_and_the_next_rank_only_once_they_failed() {
        let hs = [
            holder("store-1", false, false, Some(1e6)),
            holder("store-2", false, false, Some(9e5)),
            holder("ops-1", false, false, Some(5e4)),
            holder("asset-1", true, false, None),
        ];
        let ranked = rank(&hs);
        let asked: Vec<&str> = (0..4).map(|n| pick(n, &ranked, &[]).unwrap().id.as_str()).collect();
        assert_eq!(asked, ["store-1", "store-2", "store-1", "store-2"]);
        let tried = vec!["store-1".to_string(), "store-2".to_string()];
        assert_eq!(pick(0, &ranked, &tried).unwrap().id, "ops-1");
        let tried = vec!["store-1".into(), "store-2".into(), "ops-1".into()];
        assert_eq!(pick(0, &ranked, &tried).unwrap().id, "asset-1");
        let tried = vec!["store-1".into(), "store-2".into(), "ops-1".into(), "asset-1".into()];
        assert!(pick(0, &ranked, &tried).is_none());
        // The only holder is asked, an asset's node or not.
        let only = [holder("asset-1", true, true, Some(10.0))];
        assert_eq!(pick(3, &rank(&only), &[]).unwrap().id, "asset-1");
    }

    #[test]
    fn a_piece_waits_by_the_link() {
        // Four 64 KB pieces at 2 KB/s: 128 s of airtime, half again, and 5 s.
        let t = piece_timeout(65_536, 2_048, 0);
        assert_eq!(t.as_secs(), 197);
        assert_eq!(piece_timeout(65_536, 0, 100), Duration::from_millis(10_200));
    }
}
