//! Copies of critical data (MESH_DATA_PLAN.md step 5): which nodes hold a whole copy of what a node holds for, from
//! the holdings each announces (whole sheets, and a bitmap for each sheet held in part), and the settings: `--store`
//! (hold every square of each critical edition, not only the reach) and `--copies` (how many are enough).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::pb::SheetHeld;

static STORE: AtomicBool = AtomicBool::new(false);
static COPIES: AtomicU32 = AtomicU32::new(2);

/// `--store`: this node holds every square of each critical edition in force.
pub fn set_store(on: bool) {
    STORE.store(on, Ordering::Relaxed);
}

pub fn is_store() -> bool {
    STORE.load(Ordering::Relaxed)
}

/// `--copies N`: whole copies the mesh should hold; fewer raises an alert.
pub fn set_wanted(n: u32) {
    COPIES.store(n.max(1), Ordering::Relaxed);
}

pub fn wanted() -> usize {
    COPIES.load(Ordering::Relaxed) as usize
}

/// A bitmap of which of a sheet's parts are held: bit i, least significant first, byte by byte.
pub fn bitmap(held: impl IntoIterator<Item = bool>) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, h) in held.into_iter().enumerate() {
        if i % 8 == 0 {
            out.push(0);
        }
        if h {
            *out.last_mut().expect("a byte") |= 1 << (i % 8);
        }
    }
    out
}

/// Whether bit `i` is set.
pub fn has(bits: &[u8], i: usize) -> bool {
    bits.get(i / 8).is_some_and(|b| b & (1 << (i % 8)) != 0)
}

/// Whether a node holding these sheets whole and these in part holds every one of `wanted`, each a square as the
/// places naming it: a sheet id and its place in that sheet's list (of a union, several sheets may name one square:
/// held in any is held; MESH_DATA_PLAN.md step 6). Holding nothing wanted is no copy.
pub fn holds_all(whole: &[String], parts: &[SheetHeld], wanted: &[Vec<(String, usize)>]) -> bool {
    !wanted.is_empty()
        && wanted.iter().all(|places| {
            places.iter().any(|(sheet, i)| whole.contains(sheet) || parts.iter().any(|p| p.sheet_id == *sheet && has(&p.parts, *i)))
        })
}

/// What a short count says: "one copy left (ops-2)", "no whole copy heard"; None when there are enough.
pub fn short(copies: &[String]) -> Option<String> {
    match copies.len() {
        n if n >= wanted() => None,
        0 => Some("no whole copy heard".into()),
        1 => Some(format!("one copy left ({})", copies[0])),
        n => Some(format!("{n} copies left ({})", copies.join(", "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bitmap_says_each_part_held() {
        let bits = bitmap([true, false, false, true, false, false, false, false, true]);
        assert_eq!(bits, vec![0b0000_1001, 0b0000_0001]);
        assert!(has(&bits, 0) && has(&bits, 3) && has(&bits, 8));
        assert!(!has(&bits, 1) && !has(&bits, 9) && !has(&bits, 100));
    }

    #[test]
    fn a_copy_holds_every_square_wanted_by_whole_sheets_or_bitmaps() {
        let wanted = vec![vec![("s1".to_string(), 0)], vec![("s1".to_string(), 5)], vec![("s2".to_string(), 2)]];
        let part = |id: &str, held: &[usize]| SheetHeld { sheet_id: id.into(), parts: bitmap((0..8).map(|i| held.contains(&i))) };
        // s1 whole, s2 in part with square 2: a copy.
        assert!(holds_all(&["s1".into()], &[part("s2", &[2])], &wanted));
        // Both in part, every square held: a copy.
        assert!(holds_all(&[], &[part("s1", &[0, 5]), part("s2", &[1, 2])], &wanted));
        // One square missing: none.
        assert!(!holds_all(&[], &[part("s1", &[0]), part("s2", &[2])], &wanted));
        // A sheet of another revision (another id) counts for nothing.
        assert!(!holds_all(&["s1-r2".into()], &[part("s2", &[2])], &wanted));
        // Nothing wanted: no copy.
        assert!(!holds_all(&["s1".into()], &[], &[]));
        // A square two sheets of a union name (two revisions): held in either is held.
        let both = vec![vec![("s1-r2".to_string(), 3), ("s1-r3".to_string(), 7)]];
        assert!(holds_all(&["s1-r2".into()], &[], &both));
        assert!(holds_all(&[], &[part("s1-r3", &[7])], &both));
        assert!(!holds_all(&[], &[part("s1-r3", &[3])], &both));
    }

    #[test]
    fn a_short_count_names_who_is_left() {
        assert_eq!(short(&[]).as_deref(), Some("no whole copy heard"));
        assert_eq!(short(&["ops-2".into()]).as_deref(), Some("one copy left (ops-2)"));
        assert_eq!(short(&["a".into(), "b".into()]), None);
    }
}
