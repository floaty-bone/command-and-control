//! Data carried on a file (CRITICAL_DATA_PLAN.md step 5): for a drone loaded on the ground with no network, or a mesh
//! cut off before its store was reachable.
//!
//! `c2-node data export --db <node db> --area <s,w,n,e> --out <file>.c2data` writes every versioned source the node
//! holds with its signed editions, the edition in force's sheets, and the parts over the area, as objects named by
//! their hashes. `c2-node data import <file> --db <node db> --pki <dir>` checks all of it as if it came over the
//! network (each edition's signature, certificate and right; each object against the id that names it, and named by
//! an edition), refuses the whole file if anything fails, and only then keeps and pins it.
//!
//! The file: `C2DATA 1\n`, then records `[kind: u8][length: u32 LE][bytes]`: 1 a source (`PeerEntity`: its owner and
//! entity), 2 an object (`PutObject`), 0 the end (so a cut-short file is refused). Sources first, then each sheet
//! before the parts it names.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;

use prost::Message as _;

use crate::db::Db;
use crate::pb::{Entity, PeerEntity, PutObject, SheetList};

const MAGIC: &[u8] = b"C2DATA 1\n";
const SOURCE: u8 = 1;
const OBJECT: u8 = 2;
const END: u8 = 0;
/// The largest record taken: a terrain square, with room.
const MAX_RECORD: usize = 64 << 20;

/// A box of the globe, degrees: south, west, north, east.
#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

impl Area {
    /// "s,w,n,e".
    pub fn parse(s: &str) -> Result<Area, String> {
        let v: Vec<f64> = s.split(',').map(|x| x.trim().parse::<f64>()).collect::<Result<_, _>>().map_err(|_| "area: s,w,n,e in degrees")?;
        let [south, west, north, east] = v[..] else { return Err("area: s,w,n,e in degrees".into()) };
        if !(south < north && west < east) {
            return Err("area: south below north, west of east".into());
        }
        Ok(Area { south, west, north, east })
    }

    fn touches(&self, lat0: f64, lon0: f64, size: f64) -> bool {
        lat0 < self.north && lat0 + size > self.south && lon0 < self.east && lon0 + size > self.west
    }
}

/// What an export wrote.
#[derive(Debug, Default, PartialEq)]
pub struct Written {
    pub sources: usize,
    pub objects: usize,
    pub bytes: u64,
}

fn record(out: &mut impl Write, kind: u8, bytes: &[u8]) -> std::io::Result<()> {
    out.write_all(&[kind])?;
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(bytes)
}

/// Writes the versioned sources `db` holds, with the edition in force's sheets and the parts over `area`.
pub fn export(db: &Db, area: Area, out_path: &Path) -> Result<Written, String> {
    let io = |e: std::io::Error| format!("{}: {e}", out_path.display());
    let mut out = std::io::BufWriter::new(std::fs::File::create(out_path).map_err(io)?);
    out.write_all(MAGIC).map_err(io)?;
    let mut w = Written::default();
    let sources: Vec<(String, Entity)> = db
        .source_entities()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|(_, e)| e.source.as_ref().is_some_and(|s| !s.editions.is_empty()))
        .collect();
    for (owner, e) in &sources {
        record(&mut out, SOURCE, &PeerEntity { owner: owner.clone(), entity: Some(e.clone()) }.encode_to_vec()).map_err(io)?;
        w.sources += 1;
    }
    let mut sent = HashSet::new();
    let mut object = |out: &mut std::io::BufWriter<std::fs::File>, id: &str, w: &mut Written| -> Result<Option<Vec<u8>>, String> {
        if !sent.insert(id.to_string()) {
            return Ok(None);
        }
        let Some((content_type, data)) = db.object(id).map_err(|e| e.to_string())? else {
            return Err(format!("object {id} isn't held here: the export would be short"));
        };
        record(out, OBJECT, &PutObject { data: data.clone(), content_type }.encode_to_vec()).map_err(io)?;
        w.objects += 1;
        w.bytes += data.len() as u64;
        Ok(Some(data))
    };
    for (_, e) in &sources {
        let s = e.source.as_ref().expect("filtered");
        let now = crate::node::Node::now_ms();
        let Some(edition) = crate::editions::in_force(&s.editions, now, |_| true) else { continue };
        for sheet in &edition.sheets {
            let Some(bytes) = object(&mut out, &sheet.object_id, &mut w)? else { continue };
            let list = SheetList::decode(&bytes[..]).map_err(|_| "a malformed sheet")?;
            for p in list.parts.iter().filter(|p| !p.object_id.is_empty() && area.touches(p.lat0, p.lon0, p.size_deg)) {
                object(&mut out, &p.object_id, &mut w)?;
            }
        }
    }
    record(&mut out, END, &[]).map_err(io)?;
    out.flush().map_err(io)?;
    Ok(w)
}

/// One record read: its kind and bytes; None at a clean end.
fn next(input: &mut impl Read) -> Result<Option<(u8, Vec<u8>)>, String> {
    let mut head = [0u8; 5];
    input.read_exact(&mut head).map_err(|_| "cut short: no end record".to_string())?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if head[0] == END {
        return Ok(None);
    }
    if len > MAX_RECORD {
        return Err("a record larger than any we write".into());
    }
    let mut bytes = vec![0u8; len];
    input.read_exact(&mut bytes).map_err(|_| "cut short inside a record".to_string())?;
    Ok(Some((head[0], bytes)))
}

/// What an import took.
#[derive(Debug, Default, PartialEq)]
pub struct Taken {
    pub sources: usize,
    pub objects: usize,
}

/// Checks the whole file, then keeps it: each source's editions (`editions::check`), each object against its hash
/// and named by an edition (a sheet by the edition in force, a part by a sheet). Anything wrong refuses the file
/// whole, keeping nothing.
pub fn import(path: &Path, db: &mut Db, ca: &ed25519_dalek::VerifyingKey, group: &str) -> Result<Taken, String> {
    let revoked: HashSet<String> = db
        .revocations()
        .ok()
        .flatten()
        .and_then(|s| crate::pki::verify_revocations(ca, &s, group).ok())
        .map(|l| l.revoked.into_iter().collect())
        .unwrap_or_default();
    // First pass: check everything, keeping nothing.
    let (sources, objects) = read_checked(path, ca, group, &revoked)?;
    // Second pass: keep it all, in one transaction.
    let taken = Taken { sources: sources.len(), objects: objects.len() };
    db.batch(|w| {
        for (owner, e) in &sources {
            w.put_entity(owner, e)?;
        }
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut input = std::io::BufReader::new(file);
    input.read_exact(&mut [0u8; MAGIC.len()]).map_err(|e| e.to_string())?;
    while let Some((kind, bytes)) = next(&mut input)? {
        if kind != OBJECT {
            continue;
        }
        let o = PutObject::decode(&bytes[..]).map_err(|_| "a malformed object")?;
        let id = crate::objects::id_of(&o.data);
        let Some(source) = objects.get(&id).cloned() else { continue };
        db.put_object(&id, &o.content_type, &o.data, crate::objects::keep_for(&o.content_type)).map_err(|e| e.to_string())?;
        db.pin(&id, &source, o.data.len() as u64).map_err(|e| e.to_string())?;
    }
    Ok(taken)
}

/// Reads and checks the file: its sources, and each object's id with the source naming it.
#[allow(clippy::type_complexity)]
fn read_checked(
    path: &Path,
    ca: &ed25519_dalek::VerifyingKey,
    group: &str,
    revoked: &HashSet<String>,
) -> Result<(Vec<(String, Entity)>, HashMap<String, String>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut input = std::io::BufReader::new(file);
    let mut magic = vec![0u8; MAGIC.len()];
    input.read_exact(&mut magic).map_err(|_| "not a c2data file")?;
    if magic != MAGIC {
        return Err("not a c2data file".into());
    }
    let mut sources: Vec<(String, Entity)> = Vec::new();
    // Object ids named so far, with their source: sheets by the editions, parts by the sheets once read.
    let mut sheets: HashMap<String, String> = HashMap::new();
    let mut parts: HashMap<String, String> = HashMap::new();
    let mut objects: HashMap<String, String> = HashMap::new();
    while let Some((kind, bytes)) = next(&mut input)? {
        match kind {
            SOURCE => {
                if !objects.is_empty() {
                    return Err("a source after its objects".into());
                }
                let p = PeerEntity::decode(&bytes[..]).map_err(|_| "a malformed source")?;
                let e = p.entity.ok_or("a source with no entity")?;
                let s = e.source.as_ref().ok_or("a source with no source")?;
                if s.editions.is_empty() {
                    return Err(format!("{}: no edition", e.entity_id));
                }
                for signed in &s.editions {
                    let ed = crate::editions::check(signed, ca, group, |n| revoked.contains(n)).map_err(|why| format!("{}: {why}", e.entity_id))?;
                    if ed.source_id != e.entity_id {
                        return Err(format!("{}: an edition of {}", e.entity_id, ed.source_id));
                    }
                    sheets.extend(ed.sheets.iter().map(|sh| (sh.object_id.clone(), e.entity_id.clone())));
                }
                sources.push((p.owner, e));
            }
            OBJECT => {
                let o = PutObject::decode(&bytes[..]).map_err(|_| "a malformed object")?;
                crate::objects::check(&o.data, &o.content_type)?;
                let id = crate::objects::id_of(&o.data);
                let source = if let Some(s) = sheets.get(&id).cloned() {
                    let list = SheetList::decode(&o.data[..]).map_err(|_| "a malformed sheet")?;
                    parts.extend(list.parts.iter().filter(|p| !p.object_id.is_empty()).map(|p| (p.object_id.clone(), s.clone())));
                    s
                } else if let Some(s) = parts.get(&id).cloned() {
                    s
                } else {
                    return Err(format!("an object no edition names ({}…): changed, or not ours", &id[..12]));
                };
                objects.insert(id, source);
            }
            other => return Err(format!("a record of kind {other}")),
        }
    }
    if sources.is_empty() {
        return Err("no source in it".into());
    }
    Ok((sources, objects))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_is_four_degrees_in_order() {
        let a = Area::parse("31, -8.5, 31.5, -7.5").unwrap();
        assert!(a.touches(31.25, -8.0, 0.25));
        assert!(!a.touches(31.5, -8.0, 0.25), "north of it");
        assert!(Area::parse("31,-8,30,-7").is_err());
        assert!(Area::parse("31,-8,32").is_err());
    }
}
