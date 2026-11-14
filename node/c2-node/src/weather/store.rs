//! The terrain store (TERRAIN_PLAN.md): Copernicus GLO-30's tiles kept on a node's disk as published, the first
//! small form of a store node. Only a node started with `--terrain-store <dir>` has one; it makes the terrain squares
//! every other node holds from it. A held region (`held` in the terrain source's file) is downloaded once in full
//! (step 3); anywhere else a tile is downloaded the first time it's needed and kept under the cap, least recently
//! used first out. Until store nodes are designed properly, what the store doesn't hold comes from AWS.
//!
//! On disk, one folder a tile with its five layers as AWS has them: `<dir>/glo30/N31_00_W008_00/DEM.tif`, `HEM.tif`,
//! `EDM.tif`, `FLM.tif`, `WBM.tif`, each written to a `.part` file and renamed, so a cut-off download leaves nothing
//! that looks whole.
//!
//! **Sea is decided by the publisher's lists, never by a missing file** (DATA_STRATEGY.md: unknown is never safe).
//! GLO-30 doesn't publish every land tile: 25 over Armenia and Azerbaijan are in GLO-90's list and not GLO-30's
//! (checked 2026-11-14), so a 404 can be land. The store keeps both buckets' `tileList.txt` (`<dir>/glo30/tileList.txt`,
//! `tileList-glo90.txt`), fetched once. A tile in GLO-30's list is land and is fetched (a 404 for it is an error, tried
//! again later); in neither list it is open sea (`sea.txt`); in GLO-90's only it is **withheld** (`withheld.txt`):
//! land with no heights published, read as no data, never as sea. Without the lists nothing new is classed at all.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use serde::Deserialize;

use super::glo30::{self, Part, Raster, PARTS};

/// GLO-30 on AWS Open Data, public: the default until the terrain source's file says otherwise.
pub const AWS: &str = "https://copernicus-dem-30m.s3.amazonaws.com/";
/// GLO-90's list of tiles: every 1° square Copernicus has land in, including those GLO-30 withholds.
pub const GLO90_LIST: &str = "https://copernicus-dem-90m.s3.amazonaws.com/tileList.txt";
/// A tile list is ~1 MB.
const MAX_LIST: usize = 8 << 20;
/// How long one file may take: the largest are ~50 MB.
const FETCH_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_FILE: usize = 128 << 20;
/// Tiles kept decoded: one is 5 layers of 3600 × 3600 posts, ~260 MB.
const KEEP_DECODED: usize = 4;

/// A region held in full: a box of whole degrees, south and west inclusive.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub name: String,
    pub south: f64,
    pub north: f64,
    pub west: f64,
    pub east: f64,
}

impl Region {
    /// The 1° tiles it holds, as their south-west corners.
    pub fn tiles(&self) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        for lat in self.south.floor() as i32..self.north.ceil() as i32 {
            for lon in self.west.floor() as i32..self.east.ceil() as i32 {
                out.push((lat, lon));
            }
        }
        out
    }

    pub fn contains(&self, (lat, lon): (i32, i32)) -> bool {
        let (s, w) = (self.south.floor() as i32, self.west.floor() as i32);
        (s..self.north.ceil() as i32).contains(&lat) && (w..self.east.ceil() as i32).contains(&lon)
    }
}

/// One tile's layers, as read from its files.
#[derive(Debug)]
pub struct Tile {
    pub layers: HashMap<Part, Raster>,
}

impl Tile {
    pub fn layer(&self, p: Part) -> &Raster {
        &self.layers[&p]
    }
}

pub struct Store {
    dir: PathBuf,
    /// The tiles' folder on AWS, ending in `/`: the terrain source's `url`.
    base_url: Mutex<String>,
    cap_bytes: u64,
    held: Mutex<Vec<Region>>,
    decoded: Mutex<VecDeque<((i32, i32), Option<Arc<Tile>>)>>,
    sea: Mutex<HashSet<(i32, i32)>>,
    /// Land tiles GLO-30 doesn't publish: no heights, never sea.
    withheld: Mutex<HashSet<(i32, i32)>>,
    /// GLO-30's and GLO-90's tile lists, once held.
    lists: Mutex<Option<Arc<Lists>>>,
    /// Where GLO-90's list is fetched from.
    land_list_url: Mutex<String>,
    /// One download at a time.
    fetching: tokio::sync::Mutex<()>,
}

static STORES: LazyLock<Mutex<HashMap<String, Arc<Store>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Gives a node its store.
pub fn set(node_id: &str, store: Arc<Store>) {
    STORES.lock().expect("stores").insert(node_id.to_string(), store);
}

/// The node's store, if it was started with one.
pub fn of(node_id: &str) -> Option<Arc<Store>> {
    STORES.lock().expect("stores").get(node_id).cloned()
}

impl Store {
    pub fn open(dir: &Path, base_url: &str, cap_gb: f64) -> Result<Store, String> {
        let root = dir.join("glo30");
        std::fs::create_dir_all(&root).map_err(|e| format!("terrain store {}: {e}", root.display()))?;
        // What a killed download left.
        for entry in walk(&root) {
            if entry.extension().is_some_and(|x| x == "part") {
                let _ = std::fs::remove_file(&entry);
            }
        }
        let read_set = |file: &str| -> HashSet<(i32, i32)> {
            std::fs::read_to_string(root.join(file)).unwrap_or_default().lines().filter_map(parse_name).collect()
        };
        let (sea, withheld) = (read_set("sea.txt"), read_set("withheld.txt"));
        let store = Store {
            base_url: Mutex::new(slash(base_url)),
            cap_bytes: (cap_gb * 1e9) as u64,
            held: Mutex::new(Vec::new()),
            decoded: Mutex::new(VecDeque::new()),
            sea: Mutex::new(sea),
            withheld: Mutex::new(withheld),
            lists: Mutex::new(None),
            land_list_url: Mutex::new(GLO90_LIST.to_string()),
            fetching: tokio::sync::Mutex::new(()),
            dir: root,
        };
        // Lists already on disk are read now, so a store with no internet still checks what it was told is sea.
        if let Some(lists) = Lists::read(&store.dir) {
            store.adopt(lists);
        }
        Ok(store)
    }

    /// Where GLO-90's tile list is fetched from (tests point it at a stub).
    pub fn set_land_list(&self, url: &str) {
        *self.land_list_url.lock().expect("land list") = url.to_string();
    }

    /// The tile lists, from disk or fetched once: without them no tile is classed as sea or withheld.
    async fn lists(&self) -> Result<Arc<Lists>, String> {
        if let Some(l) = self.lists.lock().expect("lists").clone() {
            return Ok(l);
        }
        let glo30_url = format!("{}tileList.txt", self.base_url.lock().expect("base"));
        let glo90_url = self.land_list_url.lock().expect("land list").clone();
        for (url, file) in [(glo30_url, Lists::GLO30), (glo90_url, Lists::GLO90)] {
            if self.dir.join(file).exists() {
                continue;
            }
            let req = crate::sources::http::Request { url: &url, form: None, timeout: FETCH_TIMEOUT, max_bytes: MAX_LIST, range: None };
            let body = crate::sources::http::fetch(&req)
                .await
                .map_err(|e| format!("GLO-30's tile lists aren't held, so sea can't be told from land: {url}: {e}"))?;
            if Lists::parse(&String::from_utf8_lossy(&body)).is_empty() {
                return Err(format!("{url}: no tiles in it"));
            }
            let part = self.dir.join(file).with_extension("part");
            std::fs::write(&part, &body).map_err(|e| format!("terrain store: {e}"))?;
            std::fs::rename(&part, self.dir.join(file)).map_err(|e| format!("terrain store: {e}"))?;
        }
        let lists = Lists::read(&self.dir).ok_or("terrain store: the tile lists didn't read back")?;
        Ok(self.adopt(lists))
    }

    /// Takes the lists, and drops any tile kept as sea or withheld that they don't call so (sea.txt was once written
    /// from 404s alone).
    fn adopt(&self, lists: Lists) -> Arc<Lists> {
        let lists = Arc::new(lists);
        for (set, file, kind) in [(&self.sea, "sea.txt", Kind::Sea), (&self.withheld, "withheld.txt", Kind::Withheld)] {
            let mut set = set.lock().expect("kept");
            let wrong: Vec<(i32, i32)> = set.iter().copied().filter(|&t| lists.kind(t) != kind).collect();
            if wrong.is_empty() {
                continue;
            }
            for t in &wrong {
                tracing::warn!(tile = glo30::name(t.0, t.1), file, "a GLO-30 tile was wrongly kept as {kind:?}: classed again");
                set.remove(t);
            }
            let _ = write_set(&self.dir.join(file), &set);
        }
        *self.lists.lock().expect("lists") = Some(lists.clone());
        lists
    }

    /// Where the tiles are fetched from: the terrain source file's `url`.
    pub fn set_base(&self, url: &str) {
        *self.base_url.lock().expect("base") = slash(url);
    }

    pub fn set_held(&self, regions: Vec<Region>) {
        *self.held.lock().expect("held") = regions;
    }

    pub fn held(&self) -> Vec<Region> {
        self.held.lock().expect("held").clone()
    }

    pub fn cap_bytes(&self) -> u64 {
        self.cap_bytes
    }

    /// The store's folder (`<dir>/glo30`): what is made from its tiles is kept beside them.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Some of a held tile's layers, read from disk (not kept decoded: for work done once per tile).
    pub async fn read_layers(&self, t: (i32, i32), parts: &[Part]) -> Result<HashMap<Part, Raster>, String> {
        let folder = self.folder(t);
        let parts = parts.to_vec();
        tokio::task::spawn_blocking(move || {
            let mut layers = HashMap::new();
            for p in parts {
                let bytes = std::fs::read(folder.join(format!("{}.tif", p.suffix()))).map_err(|e| format!("terrain store: {e}"))?;
                layers.insert(p, glo30::decode(&bytes)?);
            }
            Ok(layers)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// The held regions' next tile to download (step 3): not on disk nor known sea, the nearest to any of `near`
    /// (lat, lon: the assets) first, or the regions' own order with none. What's on disk is held, so a restart resumes.
    pub fn next_missing(&self, near: &[(f64, f64)]) -> Option<(i32, i32)> {
        let away = |&(lat, lon): &(i32, i32)| {
            let (clat, clon) = (f64::from(lat) + 0.5, f64::from(lon) + 0.5);
            near.iter()
                .map(|&(a, b)| {
                    let dx = (clon - b) * a.to_radians().cos();
                    (clat - a).powi(2) + dx * dx
                })
                .fold(f64::MAX, f64::min)
        };
        self.held()
            .iter()
            .flat_map(Region::tiles)
            .filter(|&t| !self.has(t))
            .min_by(|a, b| away(a).total_cmp(&away(b)))
    }

    fn folder(&self, (lat, lon): (i32, i32)) -> PathBuf {
        self.dir.join(glo30::name(lat, lon))
    }

    /// Whether there is nothing more to fetch for the tile: every layer on disk, known sea, or withheld.
    pub fn has(&self, t: (i32, i32)) -> bool {
        self.is_sea(t) || self.is_withheld(t) || PARTS.iter().all(|p| self.folder(t).join(format!("{}.tif", p.suffix())).exists())
    }

    pub fn is_sea(&self, t: (i32, i32)) -> bool {
        self.sea.lock().expect("sea").contains(&t)
    }

    /// Land GLO-30 publishes no heights for: no data, never sea.
    pub fn is_withheld(&self, t: (i32, i32)) -> bool {
        self.withheld.lock().expect("withheld").contains(&t)
    }

    /// The tile whose south-west corner is (lat, lon): None if it is all sea. Downloaded first if it isn't held.
    /// A withheld tile is an error: it has no heights, and must not be read as anything.
    pub async fn get(&self, t: (i32, i32)) -> Result<Option<Arc<Tile>>, String> {
        if let Some(hit) = self.cached(t) {
            return Ok(hit);
        }
        self.download(t).await?;
        if self.is_withheld(t) {
            return Err(format!("GLO-30 {}: withheld, no heights published", glo30::name(t.0, t.1)));
        }
        if self.is_sea(t) {
            self.remember(t, None);
            return Ok(None);
        }
        let folder = self.folder(t);
        let tile = tokio::task::spawn_blocking(move || read_tile(&folder)).await.map_err(|e| e.to_string())??;
        let tile = Arc::new(tile);
        self.remember(t, Some(tile.clone()));
        Ok(Some(tile))
    }

    fn cached(&self, t: (i32, i32)) -> Option<Option<Arc<Tile>>> {
        let mut d = self.decoded.lock().expect("decoded");
        let k = d.iter().position(|(k, _)| *k == t)?;
        let hit = d.remove(k)?;
        let out = hit.1.clone();
        d.push_back(hit);
        Some(out)
    }

    fn remember(&self, t: (i32, i32), tile: Option<Arc<Tile>>) {
        let mut d = self.decoded.lock().expect("decoded");
        d.retain(|(k, _)| *k != t);
        d.push_back((t, tile));
        while d.len() > KEEP_DECODED {
            d.pop_front();
        }
    }

    /// Fetches the tile's files that aren't on disk, once the lists say it is land; marks it sea or withheld if they
    /// say so. A missing file is never taken as sea.
    pub async fn download(&self, t: (i32, i32)) -> Result<(), String> {
        if self.has(t) {
            touch(&self.folder(t));
            return Ok(());
        }
        let _one = self.fetching.lock().await;
        if self.has(t) {
            return Ok(());
        }
        let name = glo30::name(t.0, t.1);
        match self.lists().await?.kind(t) {
            Kind::Land => {}
            kind => {
                let (set, file) = if kind == Kind::Sea { (&self.sea, "sea.txt") } else { (&self.withheld, "withheld.txt") };
                if kind == Kind::Withheld {
                    tracing::warn!(tile = name, "GLO-30 withholds this land tile: no heights there");
                }
                let mut set = set.lock().expect("kept");
                set.insert(t);
                return write_set(&self.dir.join(file), &set);
            }
        }
        let folder = self.folder(t);
        for part in PARTS {
            let file = folder.join(format!("{}.tif", part.suffix()));
            if file.exists() {
                continue;
            }
            let url = format!("{}{}", self.base_url.lock().expect("base"), part.path(&name));
            let req = crate::sources::http::Request { url: &url, form: None, timeout: FETCH_TIMEOUT, max_bytes: MAX_FILE, range: None };
            match crate::sources::http::fetch(&req).await {
                Ok(body) => {
                    // Read before it is kept: a file the reader refuses is never stored.
                    let check = body.clone();
                    tokio::task::spawn_blocking(move || glo30::decode(&check).map(|_| ())).await.map_err(|e| e.to_string())??;
                    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                    let part_file = file.with_extension("part");
                    std::fs::write(&part_file, &body).map_err(|e| format!("terrain store: {e}"))?;
                    std::fs::rename(&part_file, &file).map_err(|e| format!("terrain store: {e}"))?;
                }
                // Even a 404: the list says it is land, so it is an error, tried again later, never sea.
                Err(e) => return Err(format!("GLO-30 {name} {}: {e}", part.suffix())),
            }
        }
        tracing::info!(tile = name, "GLO-30 tile stored");
        self.trim();
        Ok(())
    }

    /// The publisher's files the tiles were made from, each with its MD5 (CRITICAL_DATA_PLAN.md step 2): GLO-30's
    /// S3 ETag is the MD5 of a file sent whole, so the two can be compared. Worked out once per file and kept beside
    /// it (`md5.txt`); a tile known to be sea says so. Reads every byte the first time: call it off the runtime.
    pub fn inputs(&self, tiles: &[(i32, i32)]) -> Vec<String> {
        let mut out = Vec::new();
        for &t in tiles {
            let name = glo30::name(t.0, t.1);
            if self.is_sea(t) {
                out.push(format!("{name} sea: in neither GLO-30's nor GLO-90's tile list"));
                continue;
            }
            if self.is_withheld(t) {
                out.push(format!("{name} withheld: in GLO-90's tile list, not GLO-30's; no heights"));
                continue;
            }
            let folder = self.folder(t);
            let kept = std::fs::read_to_string(folder.join("md5.txt")).unwrap_or_default();
            let mut sums: Vec<(String, String)> = kept
                .lines()
                .filter_map(|l| l.split_once(' ').map(|(f, h)| (f.to_string(), h.to_string())))
                .collect();
            let mut changed = false;
            for p in PARTS {
                let file = format!("{}.tif", p.suffix());
                if sums.iter().any(|(f, _)| *f == file) {
                    continue;
                }
                let Ok(sum) = md5_of(&folder.join(&file)) else { continue };
                sums.push((file, sum));
                changed = true;
            }
            if changed {
                let text: String = sums.iter().map(|(f, h)| format!("{f} {h}\n")).collect();
                let _ = std::fs::write(folder.join("md5.txt"), text);
            }
            out.extend(sums.iter().map(|(f, h)| format!("{name}/{f} md5:{h}")));
        }
        out
    }

    /// Every raw file whose MD5 is kept (`inputs`), with its size: what the scrub checks (CRITICAL_DATA_PLAN.md step 3).
    pub fn kept_sums(&self) -> Vec<((i32, i32), String, u64)> {
        let mut out = Vec::new();
        for (t, _) in self.on_disk() {
            let folder = self.folder(t);
            let kept = std::fs::read_to_string(folder.join("md5.txt")).unwrap_or_default();
            for (file, _) in kept.lines().filter_map(|l| l.split_once(' ')) {
                let size = std::fs::metadata(folder.join(file)).map_or(0, |m| m.len());
                out.push((t, file.to_string(), size));
            }
        }
        out
    }

    /// Whether a raw file's MD5 differs from the one kept when it was first read. Reads every byte.
    pub fn file_differs(&self, t: (i32, i32), file: &str) -> bool {
        let folder = self.folder(t);
        let kept = std::fs::read_to_string(folder.join("md5.txt")).unwrap_or_default();
        let Some(want) = kept.lines().filter_map(|l| l.split_once(' ')).find(|(f, _)| *f == file).map(|(_, h)| h.to_string()) else {
            return false;
        };
        md5_of(&folder.join(file)).map_or(true, |got| got != want)
    }

    /// Removes a raw file that failed its check, and its kept MD5, so the tile is downloaded again.
    pub fn forget_file(&self, t: (i32, i32), file: &str) {
        let folder = self.folder(t);
        let _ = std::fs::remove_file(folder.join(file));
        let kept = std::fs::read_to_string(folder.join("md5.txt")).unwrap_or_default();
        let rest: String = kept.lines().filter(|l| !l.starts_with(&format!("{file} "))).map(|l| format!("{l}\n")).collect();
        let _ = std::fs::write(folder.join("md5.txt"), rest);
        self.decoded.lock().expect("decoded").retain(|(k, _)| *k != t);
    }

    /// What the store holds: per held region its tiles held / wanted and bytes, then the rest.
    pub fn account(&self) -> (Vec<(String, u32, u32, u64)>, u32, u64) {
        let held = self.held();
        let mut regions: Vec<(String, u32, u32, u64)> = held.iter().map(|r| (r.name.clone(), 0, r.tiles().len() as u32, 0)).collect();
        let (mut other_tiles, mut other_bytes) = (0u32, 0u64);
        for (t, bytes) in self.on_disk() {
            match held.iter().position(|r| r.contains(t)) {
                Some(k) => {
                    regions[k].1 += 1;
                    regions[k].3 += bytes;
                }
                None => {
                    other_tiles += 1;
                    other_bytes += bytes;
                }
            }
        }
        // Known sea counts as held: there is nothing to fetch.
        for &t in self.sea.lock().expect("sea").iter() {
            if let Some(k) = held.iter().position(|r| r.contains(t)) {
                regions[k].1 += 1;
            }
        }
        (regions, other_tiles, other_bytes)
    }

    /// The tiles on disk, whole, with their bytes.
    fn on_disk(&self) -> Vec<((i32, i32), u64)> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let t = parse_name(&e.file_name().to_string_lossy())?;
                let bytes: u64 = PARTS
                    .iter()
                    .map(|p| std::fs::metadata(e.path().join(format!("{}.tif", p.suffix()))).map(|m| m.len()))
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?
                    .into_iter()
                    .sum();
                Some((t, bytes))
            })
            .collect()
    }

    /// Past the cap, the least recently used tiles outside every held region go.
    fn trim(&self) {
        let held = self.held();
        let mut loose: Vec<((i32, i32), u64, std::time::SystemTime)> = self
            .on_disk()
            .into_iter()
            .filter(|(t, _)| !held.iter().any(|r| r.contains(*t)))
            .map(|(t, b)| {
                let used = std::fs::metadata(self.folder(t).join("DEM.tif")).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                (t, b, used)
            })
            .collect();
        let mut total: u64 = loose.iter().map(|l| l.1).sum();
        loose.sort_by_key(|l| l.2);
        for (t, b, _) in loose {
            if total <= self.cap_bytes {
                break;
            }
            if std::fs::remove_dir_all(self.folder(t)).is_ok() {
                total -= b;
                self.decoded.lock().expect("decoded").retain(|(k, _)| *k != t);
                tracing::info!(tile = glo30::name(t.0, t.1), "GLO-30 tile let go: over the store's cap");
            }
        }
    }
}

/// A file's MD5, in lowercase hex, read in pieces.
fn md5_of(path: &Path) -> std::io::Result<String> {
    use md5::Digest;
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hash = md5::Md5::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// What the publisher's lists say a 1° tile is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// In GLO-30's list: fetched.
    Land,
    /// In neither list: open sea.
    Sea,
    /// In GLO-90's list only: land with no GLO-30 heights.
    Withheld,
}

/// GLO-30's and GLO-90's tile lists, as their buckets publish them (`tileList.txt`).
struct Lists {
    glo30: HashSet<(i32, i32)>,
    glo90: HashSet<(i32, i32)>,
}

impl Lists {
    const GLO30: &str = "tileList.txt";
    const GLO90: &str = "tileList-glo90.txt";

    fn read(dir: &Path) -> Option<Lists> {
        let glo30 = Self::parse(&std::fs::read_to_string(dir.join(Self::GLO30)).ok()?);
        let glo90 = Self::parse(&std::fs::read_to_string(dir.join(Self::GLO90)).ok()?);
        (!glo30.is_empty() && !glo90.is_empty()).then_some(Lists { glo30, glo90 })
    }

    /// `Copernicus_DSM_COG_10_N31_00_W008_00_DEM` (or `COG_30` in GLO-90's) a line: the tile's name is the 14
    /// characters before `_DEM`.
    fn parse(text: &str) -> HashSet<(i32, i32)> {
        text.lines()
            .filter_map(|l| {
                let l = l.trim().strip_suffix("_DEM")?;
                parse_name(l.get(l.len().checked_sub(14)?..)?)
            })
            .collect()
    }

    fn kind(&self, t: (i32, i32)) -> Kind {
        match (self.glo30.contains(&t), self.glo90.contains(&t)) {
            (true, _) => Kind::Land,
            (false, false) => Kind::Sea,
            (false, true) => Kind::Withheld,
        }
    }
}

/// Writes a set of tiles, one name a line, sorted.
fn write_set(path: &Path, set: &HashSet<(i32, i32)>) -> Result<(), String> {
    let mut list: Vec<String> = set.iter().map(|&(a, b)| glo30::name(a, b)).collect();
    list.sort();
    std::fs::write(path, list.join("\n") + "\n").map_err(|e| format!("terrain store: {e}"))
}

fn slash(url: &str) -> String {
    if url.ends_with('/') { url.to_string() } else { format!("{url}/") }
}

/// Marks a tile used now, for the cap's least-recently-used order.
fn touch(folder: &Path) {
    if let Ok(f) = std::fs::File::options().append(true).open(folder.join("DEM.tif")) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
}

fn read_tile(folder: &Path) -> Result<Tile, String> {
    let mut layers = HashMap::new();
    for p in PARTS {
        let bytes = std::fs::read(folder.join(format!("{}.tif", p.suffix()))).map_err(|e| format!("terrain store: {e}"))?;
        layers.insert(p, glo30::decode(&bytes)?);
    }
    let dem = &layers[&Part::Dem];
    if layers.values().any(|r| (r.width, r.height, r.north, r.west) != (dem.width, dem.height, dem.north, dem.west)) {
        return Err(format!("terrain store {}: layers don't line up", folder.display()));
    }
    Ok(Tile { layers })
}

/// `N31_00_W008_00` back to (31, -8).
pub fn parse_name(s: &str) -> Option<(i32, i32)> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() != 14 || !s.is_ascii() || &s[3..7] != "_00_" || &s[11..] != "_00" {
        return None;
    }
    let lat: i32 = s[1..3].parse().ok()?;
    let lon: i32 = s[8..11].parse().ok()?;
    let lat = match b[0] {
        b'N' => lat,
        b'S' => -lat,
        _ => return None,
    };
    let lon = match b[7] {
        b'E' => lon,
        b'W' => -lon,
        _ => return None,
    };
    Some((lat, lon))
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CRITICAL_DATA_PLAN.md step 2 and 3: a raw file's MD5 is kept when an edition first names it, a file that
    /// changes after is found, and removed so the tile is downloaded again.
    #[test]
    fn a_raw_file_is_named_with_its_md5_and_found_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), AWS, 1.0).unwrap();
        let folder = store.folder((31, -8));
        std::fs::create_dir_all(&folder).unwrap();
        for p in PARTS {
            std::fs::write(folder.join(format!("{}.tif", p.suffix())), b"abc").unwrap();
        }
        let inputs = store.inputs(&[(31, -8)]);
        // MD5 of "abc", RFC 1321.
        assert!(inputs.contains(&"N31_00_W008_00/DEM.tif md5:900150983cd24fb0d6963f7d28e17f72".to_string()), "{inputs:?}");
        assert_eq!(store.kept_sums().len(), PARTS.len());
        assert!(!store.file_differs((31, -8), "DEM.tif"));
        std::fs::write(folder.join("DEM.tif"), b"abd").unwrap();
        assert!(store.file_differs((31, -8), "DEM.tif"));
        store.forget_file((31, -8), "DEM.tif");
        assert!(!folder.join("DEM.tif").exists() && !store.has((31, -8)), "to be downloaded again");
        assert_eq!(store.kept_sums().len(), 0, "a tile not whole on disk isn't checked");
    }

    #[test]
    fn names_go_both_ways() {
        for t in [(31, -8), (-1, 0), (0, 179), (-90, -180), (89, 12)] {
            assert_eq!(parse_name(&glo30::name(t.0, t.1)), Some(t));
        }
        assert_eq!(parse_name("N31_00_W008_01"), None);
    }

    /// A stub of the bucket: tile N31 W008's five layers (4 × 3 posts), 404 for anything else. Counts requests.
    async fn bucket() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        bucket_of(&[(31, -8)]).await
    }

    /// A stub of the bucket holding these land tiles, each five layers of 4 × 3 posts; 404 for anything else.
    async fn bucket_of(land: &[(i32, i32)]) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        bucket_with(land, land, &[]).await
    }

    /// The same, its GLO-30 list naming `listed` (a listed tile with no files 404s), and GLO-90's list (served at
    /// `<url>glo90/tileList.txt`) naming `listed` and `withheld`. Point a store at it with `stub_store`.
    async fn bucket_with(land: &[(i32, i32)], listed: &[(i32, i32)], withheld: &[(i32, i32)]) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use crate::weather::glo30::test_files::{bytes_at, floats_at};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let heights: Vec<f32> = (0..12).map(|k| 1000.0 + k as f32 * 0.123_456_7).collect();
        let mut files: HashMap<String, Vec<u8>> = HashMap::new();
        for &(lat, lon) in land {
            let (north, west) = (f64::from(lat) + 1.0, f64::from(lon));
            for p in PARTS {
                let body = match p {
                    Part::Dem => floats_at(&heights, 4, 3, north, west, 2),
                    Part::Hem => floats_at(&[1.5; 12], 4, 3, north, west, 2),
                    _ => bytes_at(&[1; 12], 4, 3, north, west),
                };
                files.insert(format!("/{}", p.path(&glo30::name(lat, lon))), body);
            }
        }
        let line = |res: &str, &(lat, lon): &(i32, i32)| format!("Copernicus_DSM_COG_{res}_{}_DEM\r\n", glo30::name(lat, lon));
        let glo30_list: String = listed.iter().map(|t| line("10", t)).collect();
        let glo90_list: String = listed.iter().chain(withheld).map(|t| line("30", t)).collect();
        files.insert("/tileList.txt".into(), glo30_list.into_bytes());
        files.insert("/glo90/tileList.txt".into(), glo90_list.into_bytes());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else { return };
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut buf = vec![0; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                let reply = match files.get(&path) {
                    Some(b) => [format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", b.len()).into_bytes(), b.clone()].concat(),
                    None => b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec(),
                };
                let _ = s.write_all(&reply).await;
            }
        });
        (url, asked)
    }

    /// A store on `dir` fetching from the stub at `url`, GLO-90's list included.
    fn stub_store(dir: &Path, url: &str) -> Store {
        let store = Store::open(dir, url, 50.0).unwrap();
        store.set_land_list(&format!("{url}glo90/tileList.txt"));
        store
    }

    #[tokio::test]
    async fn a_tile_is_fetched_whole_kept_and_the_sea_remembered() {
        let dir = std::env::temp_dir().join(format!("c2-terrain-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (url, asked) = bucket().await;
        let store = stub_store(&dir, &url);
        let tile = store.get((31, -8)).await.unwrap().expect("land");
        let dem = tile.layer(Part::Dem);
        assert_eq!((dem.width, dem.height, dem.north, dem.west), (4, 3, 32.0, -8.0));
        assert_eq!(dem.at(2, 3).to_bits(), (1000.0f32 + 11.0 * 0.123_456_7).to_bits(), "as served, bit for bit");
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 7, "two tile lists, five layers");
        assert!(store.get((30, -20)).await.unwrap().is_none(), "in neither list: sea");
        assert!(std::fs::read_to_string(dir.join("glo30/sea.txt")).unwrap().contains("N30_00_W020_00"));
        // A fresh store on the same folder asks for nothing: both are held, and so are the lists. A .part left by a
        // kill is cleared.
        std::fs::write(dir.join("glo30/N31_00_W008_00/HEM.part"), b"cut").unwrap();
        let again = stub_store(&dir, &url);
        assert!(!dir.join("glo30/N31_00_W008_00/HEM.part").exists());
        let before = asked.load(std::sync::atomic::Ordering::SeqCst);
        assert!(again.get((31, -8)).await.unwrap().is_some() && again.get((30, -20)).await.unwrap().is_none());
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), before, "nothing fetched again");
        // A held region counts what it has.
        again.set_held(vec![Region { name: "Box".into(), south: 30.0, north: 32.0, west: -20.0, east: -7.0 }]);
        let (regions, other, _) = again.account();
        assert_eq!((regions[0].1, regions[0].2, other), (2, 26, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_held_region_is_fetched_in_full_nearest_first_and_a_restart_resumes() {
        let dir = std::env::temp_dir().join(format!("c2-terrain-fill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Four tiles: three land, one sea (no file on the bucket).
        let (url, asked) = bucket_of(&[(31, -8), (31, -7), (30, -8)]).await;
        let region = Region { name: "Box".into(), south: 30.0, north: 32.0, west: -8.0, east: -6.0 };
        let store = stub_store(&dir, &url);
        store.set_held(vec![region.clone()]);
        // Nearest the asset first: an asset over N30 W007 (the sea tile) asks for it, then its neighbours.
        let near = [(30.5, -6.5)];
        assert_eq!(store.next_missing(&near), Some((30, -7)));
        store.download((30, -7)).await.unwrap();
        assert!(store.is_sea((30, -7)));
        let first = store.next_missing(&near).unwrap();
        assert!(first == (31, -7) || first == (30, -8), "a neighbour of the asset's tile: {first:?}");
        store.download(first).await.unwrap();
        // Killed mid-download: a .part left behind, the store opened again, the rest fetched and nothing twice.
        let left = store.next_missing(&near).unwrap();
        std::fs::create_dir_all(dir.join(format!("glo30/{}", glo30::name(left.0, left.1)))).unwrap();
        std::fs::write(dir.join(format!("glo30/{}/DEM.part", glo30::name(left.0, left.1))), b"cut").unwrap();
        let before = asked.load(std::sync::atomic::Ordering::SeqCst);
        let again = stub_store(&dir, &url);
        again.set_held(vec![region]);
        assert!(!dir.join(format!("glo30/{}/DEM.part", glo30::name(left.0, left.1))).exists(), "the cut file is gone");
        let mut fetched = Vec::new();
        while let Some(t) = again.next_missing(&near) {
            again.download(t).await.unwrap();
            assert!(again.has(t));
            fetched.push(t);
        }
        assert_eq!(fetched.len(), 2, "only what was missing: {fetched:?}");
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst) - before, 10, "two tiles, five layers each");
        let (regions, other, _) = again.account();
        assert_eq!((regions[0].1, regions[0].2, other), (4, 4, 0), "all four held, the sea among them");
        assert!(regions[0].3 > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_missing_file_is_never_sea() {
        let dir = std::env::temp_dir().join(format!("c2-terrain-unknown-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // N40 E044 (Yerevan) is in GLO-90's list only, as on AWS; N31 W007 is in GLO-30's list but its files 404.
        let (url, _) = bucket_with(&[(31, -8)], &[(31, -8), (31, -7)], &[(40, 44)]).await;
        let store = stub_store(&dir, &url);
        // Withheld: no data, an error to read, and never written as sea.
        store.download((40, 44)).await.unwrap();
        assert!(store.is_withheld((40, 44)) && !store.is_sea((40, 44)) && store.has((40, 44)));
        let err = store.get((40, 44)).await.unwrap_err();
        assert!(err.contains("withheld"), "{err}");
        assert!(std::fs::read_to_string(dir.join("glo30/withheld.txt")).unwrap().contains("N40_00_E044_00"));
        assert!(store.inputs(&[(40, 44)])[0].contains("withheld"));
        // Listed land whose file 404s: an error, tried again later; nothing kept as sea.
        let err = store.download((31, -7)).await.unwrap_err();
        assert!(err.contains("404"), "{err}");
        assert!(!store.is_sea((31, -7)) && !store.has((31, -7)));
        assert!(!std::fs::read_to_string(dir.join("glo30/sea.txt")).unwrap_or_default().contains("N31_00_W007_00"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn without_the_lists_nothing_is_classed_and_a_wrong_sea_is_dropped() {
        let dir = std::env::temp_dir().join(format!("c2-terrain-nolists-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // No lists to be had (a closed port): an unknown tile is an error, not sea.
        let store = Store::open(&dir, "http://127.0.0.1:9/", 50.0).unwrap();
        store.set_land_list("http://127.0.0.1:9/glo90/tileList.txt");
        let err = store.download((40, 44)).await.unwrap_err();
        assert!(err.contains("tile lists"), "{err}");
        assert!(!store.is_sea((40, 44)) && !store.has((40, 44)));
        // A sea.txt written from 404s alone, as before: land in it is dropped once the lists are held, real sea kept.
        std::fs::write(dir.join("glo30/sea.txt"), "N40_00_E044_00\nN31_00_W007_00\nN30_00_W020_00\n").unwrap();
        let (url, _) = bucket_with(&[(31, -8)], &[(31, -8), (31, -7)], &[(40, 44)]).await;
        let store = stub_store(&dir, &url);
        assert!(store.is_sea((40, 44)), "before the lists, what was kept stands");
        store.download((31, -8)).await.unwrap();
        assert!(!store.is_sea((40, 44)) && !store.is_sea((31, -7)), "land wrongly kept as sea is dropped");
        assert!(store.is_sea((30, -20)), "real sea stays");
        let kept = std::fs::read_to_string(dir.join("glo30/sea.txt")).unwrap();
        assert_eq!(kept.trim(), "N30_00_W020_00");
        // A store opened on lists already on disk checks at once, with no internet.
        std::fs::write(dir.join("glo30/sea.txt"), "N40_00_E044_00\n").unwrap();
        let offline = Store::open(&dir, "http://127.0.0.1:9/", 50.0).unwrap();
        assert!(!offline.is_sea((40, 44)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_lists_read_as_published() {
        let l = Lists::parse("Copernicus_DSM_COG_10_N00_00_E006_00_DEM\r\nCopernicus_DSM_COG_30_S12_00_W077_00_DEM\nnot a tile\n");
        assert_eq!(l, HashSet::from([(0, 6), (-12, -77)]));
    }

    #[test]
    fn a_region_holds_its_whole_degrees() {
        let r = Region { name: "x".into(), south: 19.0, north: 37.0, west: -17.5, east: 12.0 };
        assert_eq!(r.tiles().len(), 18 * 30);
        assert!(r.contains((19, -18)) && r.contains((36, 11)));
        assert!(!r.contains((37, 0)) && !r.contains((20, 12)));
    }
}
