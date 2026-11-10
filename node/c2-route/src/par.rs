//! Work split across the cores, in order: for building a corridor (the terrain raster, the air, the heuristic's
//! tables), where every item is worked out on its own and the result must not depend on how many cores there are.

/// The threads a corridor's work is spread over.
pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |x| x.get()).clamp(1, 16)
}

/// `f(i)` for every `i` in `0..n`, in order, on every core.
pub fn map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    chunks(n, |r| r.map(&f).collect())
}

/// `f` over `0..n` cut into one run of consecutive indices a thread, their outputs joined in order.
pub fn chunks<T: Send>(n: usize, f: impl Fn(std::ops::Range<usize>) -> Vec<T> + Sync) -> Vec<T> {
    let t = threads();
    // Small jobs on this thread: starting threads costs more than they save.
    if t == 1 || n < 64 {
        return f(0..n);
    }
    let chunk = n.div_ceil(t * 4).max(1);
    let f = &f;
    std::thread::scope(|sc| {
        let parts: Vec<_> = (0..n).step_by(chunk).map(|i0| sc.spawn(move || f(i0..(i0 + chunk).min(n)))).collect();
        parts.into_iter().flat_map(|h| h.join().expect("a corridor thread")).collect()
    })
}
