//! SQLite persistence (ARCHITECTURE.md §8).
//!
//! Records are stored as prost-encoded bytes, so the schema stays the only definition of what a
//! record is. The in-memory store, task manager and alert table stay I/O free; `node.rs` writes
//! each accepted change here, in one transaction per request.
//!
//! What is kept: entities that never expire (zones), operator corrections, tasks, alerts, the task
//! counter and the clock's last stamp. Assets and tracks are not: their publishers republish them
//! within seconds. The R*Tree covers every entity with a position or a shape, restored or not.

use std::path::Path;

use prost::Message;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::pb::{
    Alert, Entity, Hlc, PresetDoc, Provenance, RuleDoc, SignedRevocations, Task, TeamDoc, Template, ZoneDoc,
    geo_shape,
};
use crate::zones;

pub type Result<T> = rusqlite::Result<T>;

pub struct Db {
    conn: Connection,
}

/// Everything read back when a node starts.
#[derive(Default)]
pub struct Restored {
    /// (owner, entity)
    pub entities: Vec<(String, Entity)>,
    /// (entity id, field path, value, who corrected it)
    pub corrections: Vec<(String, String, Entity, Provenance)>,
    pub tasks: Vec<Task>,
    pub issued: u64,
    pub alerts: Vec<Alert>,
    pub clock: Option<Hlc>,
    /// Every zone, deleted ones included.
    pub zones: Vec<ZoneDoc>,
    /// Every team, disbanded ones included.
    pub teams: Vec<TeamDoc>,
    /// Every rule, deleted ones included.
    pub rules: Vec<RuleDoc>,
    /// Every saved route preset, deleted ones included.
    pub presets: Vec<PresetDoc>,
    /// For each record held for another node, by (kind, id): its owner's sealed message.
    pub seals: Vec<((i32, String), Vec<u8>)>,
    /// The CA's newest revocation list this node has taken up.
    pub revocations: Option<SignedRevocations>,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS entities(id TEXT PRIMARY KEY, owner TEXT NOT NULL, bytes BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS corrections(
    entity_id TEXT NOT NULL, field_path TEXT NOT NULL, value BLOB NOT NULL, provenance BLOB NOT NULL,
    PRIMARY KEY(entity_id, field_path));
CREATE TABLE IF NOT EXISTS tasks(id TEXT PRIMARY KEY, seq INTEGER NOT NULL, bytes BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS alerts(id TEXT PRIMARY KEY, seq INTEGER NOT NULL, bytes BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS zones(id TEXT PRIMARY KEY, bytes BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS teams(id TEXT PRIMARY KEY, bytes BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS rules(id TEXT PRIMARY KEY, bytes BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS presets(id TEXT PRIMARY KEY, bytes BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS seals(kind INTEGER NOT NULL, id TEXT NOT NULL, bytes BLOB NOT NULL,
    PRIMARY KEY(kind, id));
CREATE VIRTUAL TABLE IF NOT EXISTS entity_area USING rtree(rowid, min_lat, max_lat, min_lon, max_lon);
CREATE TABLE IF NOT EXISTS entity_area_id(id TEXT PRIMARY KEY, rowid INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS objects(id TEXT PRIMARY KEY, content_type TEXT NOT NULL, bytes BLOB NOT NULL,
    stored INTEGER NOT NULL);
-- Without them every object kept read the whole table (`stored` comes after each blob): 0.6 s a weather tile on a
-- gateway holding 400 MB, under the node's lock, until its links timed out.
CREATE INDEX IF NOT EXISTS objects_by_kind ON objects(content_type, stored);
CREATE INDEX IF NOT EXISTS objects_by_stored ON objects(stored);
CREATE TABLE IF NOT EXISTS onboard(id TEXT PRIMARY KEY, source TEXT NOT NULL, bytes INTEGER NOT NULL);
-- Pieces of objects on their way (MESH_DATA_PLAN.md step 2), until the whole is in.
CREATE TABLE IF NOT EXISTS pieces(object_id TEXT NOT NULL, n INTEGER NOT NULL, bytes BLOB NOT NULL,
    PRIMARY KEY(object_id, n));
-- Each terrain square's block maxima (`c2_route::dem::Maxima`), made from it here (`maxima::run`): what the coarse
-- looks read instead of the posts. Derived, never sent; one whose square is gone is let go.
CREATE TABLE IF NOT EXISTS square_maxima(id TEXT PRIMARY KEY, bytes BLOB NOT NULL);
";

impl Db {
    /// Opens (creating if need be) the database at `path`; `:memory:` for a throwaway one.
    /// Another process's database, to read objects from and never write (PLANNER_PROCESS_PLAN.md: the planner reads
    /// the node's terrain and weather where they are held). WAL gives it a consistent view while the node writes.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Db> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Db { conn })
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Db> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Db { conn })
    }

    /// A value a component keeps for itself across restarts, such as a bridge's cursor.
    pub fn meta(&self, key: &str) -> Result<Option<Vec<u8>>> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()
    }

    pub fn set_meta(&self, key: &str, value: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    /// Reads back what a restart restores. Also drops the area index of everything that isn't
    /// restored and rebuilds it for what is, so it never points at an entity the node lacks.
    pub fn load(&mut self) -> Result<Restored> {
        let mut r = Restored::default();
        {
            let mut q = self
                .conn
                .prepare("SELECT owner, bytes FROM entities ORDER BY id")?;
            let rows = q.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?;
            for row in rows {
                let (owner, bytes) = row?;
                r.entities.push((owner, decode(&bytes)?));
            }
        }
        {
            let mut q = self
                .conn
                .prepare("SELECT entity_id, field_path, value, provenance FROM corrections")?;
            let rows = q.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                    row.get::<_, Vec<u8>>(3)?,
                ))
            })?;
            for row in rows {
                let (id, path, value, by) = row?;
                r.corrections
                    .push((id, path, decode(&value)?, decode(&by)?));
            }
        }
        r.tasks = self.records("tasks")?;
        r.alerts = self.records("alerts")?;
        r.issued = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'issued'", [], |row| {
                row.get::<_, Vec<u8>>(0)
            })
            .optional()?
            .and_then(|b| <[u8; 8]>::try_from(b).ok())
            .map(u64::from_le_bytes)
            .unwrap_or(0);
        r.clock = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'clock'", [], |row| {
                row.get::<_, Vec<u8>>(0)
            })
            .optional()?
            .map(|b| decode::<Hlc>(&b))
            .transpose()?;

        r.revocations = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'revocations'",
                [],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(|b| decode(&b))
            .transpose()?;

        {
            let mut q = self.conn.prepare("SELECT bytes FROM zones ORDER BY id")?;
            let rows = q.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
            for bytes in rows {
                r.zones.push(decode(&bytes?)?);
            }
        }
        {
            let mut q = self.conn.prepare("SELECT bytes FROM teams ORDER BY id")?;
            let rows = q.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
            for bytes in rows {
                r.teams.push(decode(&bytes?)?);
            }
        }
        {
            let mut q = self.conn.prepare("SELECT bytes FROM rules ORDER BY id")?;
            let rows = q.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
            for bytes in rows {
                r.rules.push(decode(&bytes?)?);
            }
        }
        {
            let mut q = self.conn.prepare("SELECT bytes FROM presets ORDER BY id")?;
            let rows = q.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
            for bytes in rows {
                r.presets.push(decode(&bytes?)?);
            }
        }
        {
            let mut q = self.conn.prepare("SELECT kind, id, bytes FROM seals")?;
            let rows = q.query_map([], |row| {
                Ok((
                    (row.get::<_, i32>(0)?, row.get::<_, String>(1)?),
                    row.get(2)?,
                ))
            })?;
            for row in rows {
                r.seals.push(row?);
            }
        }
        // Zones kept as plain entities, from before zones were collaborative, become docs.
        let (legacy, entities): (Vec<_>, Vec<_>) = std::mem::take(&mut r.entities)
            .into_iter()
            .partition(|(_, e)| {
                e.ontology.as_ref().map(|o| o.template) == Some(Template::Geo as i32)
            });
        r.entities = entities;
        for (owner, e) in &legacy {
            if !r.zones.iter().any(|z| z.id == e.entity_id) {
                r.zones.push(zones::from_entity(e, owner));
            }
        }

        self.batch(|w| {
            for (_, e) in &legacy {
                w.0.execute("DELETE FROM entities WHERE id = ?1", params![e.entity_id])?;
            }
            for z in &r.zones {
                w.put_zone(z)?;
            }
            w.0.execute_batch("DELETE FROM entity_area; DELETE FROM entity_area_id;")?;
            for (_, e) in &r.entities {
                w.index_area(e)?;
            }
            for z in r.zones.iter().filter(|z| zones::is_live(z)) {
                w.index_area(&zones::entity(z))?;
            }
            Ok(())
        })?;
        Ok(r)
    }

    fn records<T: Message + Default>(&self, table: &str) -> Result<Vec<T>> {
        let mut q = self
            .conn
            .prepare(&format!("SELECT bytes FROM {table} ORDER BY seq"))?;
        let rows = q.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|b| decode(&b?)).collect()
    }

    /// Keeps an object by its id, and lets the oldest go beyond `keep`. Storing one already held changes nothing.
    pub fn put_object(&self, id: &str, content_type: &str, data: &[u8], keep: usize) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO objects(id, content_type, bytes, stored)
             VALUES(?1, ?2, ?3, (SELECT IFNULL(MAX(stored), 0) + 1 FROM objects))",
            params![id, content_type, data],
        )?;
        // Each kind of object has its own budget, so a stream of one (radar every five minutes) never pushes out
        // another (a model run's weather tiles, an asset's photos).
        self.conn.execute(
            "DELETE FROM objects WHERE content_type = ?2 AND id NOT IN (SELECT id FROM onboard) AND stored < (
                 SELECT stored FROM objects WHERE content_type = ?2 ORDER BY stored DESC LIMIT 1 OFFSET ?1 - 1)",
            params![keep as i64, content_type],
        )?;
        Ok(())
    }

    /// Holds an object on board (WEATHER_PLAN.md step 3): it is never pushed out by its type's budget.
    pub fn pin(&self, id: &str, source: &str, bytes: u64) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO onboard(id, source, bytes) VALUES(?1, ?2, ?3)",
            params![id, source, bytes as i64],
        )?;
        Ok(())
    }

    /// Lets an object held on board go: it then ages out under its type's budget as any other.
    pub fn unpin(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM onboard WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Every object held on board, with its source and size: those whose bytes are really held.
    pub fn pinned(&self) -> Result<Vec<(String, String, u64)>> {
        let mut q = self.conn.prepare(
            "SELECT p.id, p.source, p.bytes FROM onboard p JOIN objects o ON o.id = p.id ORDER BY p.id",
        )?;
        let rows = q.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? as u64)))?;
        rows.collect()
    }

    /// Keeps piece `n` of an object on its way.
    pub fn put_piece(&self, id: &str, n: usize, bytes: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO pieces(object_id, n, bytes) VALUES(?1, ?2, ?3)",
            params![id, n as i64, bytes],
        )?;
        Ok(())
    }

    /// The pieces held of an object on its way, by number.
    pub fn pieces(&self, id: &str) -> Result<Vec<(usize, Vec<u8>)>> {
        let mut q = self.conn.prepare("SELECT n, bytes FROM pieces WHERE object_id = ?1 ORDER BY n")?;
        let rows = q.query_map([id], |row| Ok((row.get::<_, i64>(0)? as usize, row.get(1)?)))?;
        rows.collect()
    }

    /// Lets the pieces of an object go: it is whole, or they were wrong.
    pub fn drop_pieces(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM pieces WHERE object_id = ?1", [id])?;
        Ok(())
    }

    /// The bytes of pieces held, by object.
    pub fn pieces_held(&self) -> Result<Vec<(String, u64)>> {
        let mut q = self.conn.prepare("SELECT object_id, SUM(LENGTH(bytes)) FROM pieces GROUP BY object_id")?;
        let rows = q.query_map([], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as u64)))?;
        rows.collect()
    }

    /// Whether an object is held, without reading it.
    pub fn has_object(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT 1 FROM objects WHERE id = ?1", [id], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// An object's content type and bytes, if held.
    pub fn object(&self, id: &str) -> Result<Option<(String, Vec<u8>)>> {
        self.conn
            .query_row(
                "SELECT content_type, bytes FROM objects WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
    }

    /// A terrain square's block maxima, if made (`square_maxima`). None too where the table isn't there: an older
    /// node's database, read by a planner.
    pub fn maxima(&self, id: &str) -> Option<Vec<u8>> {
        self.conn.query_row("SELECT bytes FROM square_maxima WHERE id = ?1", [id], |row| row.get(0)).optional().ok().flatten()
    }

    pub fn put_maxima(&self, id: &str, bytes: &[u8]) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO square_maxima(id, bytes) VALUES(?1, ?2)", params![id, bytes])?;
        Ok(())
    }

    /// Up to `n` held objects of `content_type` with no block maxima made yet.
    pub fn without_maxima(&self, content_type: &str, n: usize) -> Result<Vec<String>> {
        let mut q = self.conn.prepare(
            "SELECT id FROM objects WHERE content_type = ?1 AND id NOT IN (SELECT id FROM square_maxima) LIMIT ?2",
        )?;
        let rows = q.query_map(params![content_type, n as i64], |row| row.get(0))?;
        rows.collect()
    }

    /// Lets go of the block maxima whose square is no longer held; how many.
    pub fn drop_orphan_maxima(&self) -> Result<usize> {
        self.conn.execute("DELETE FROM square_maxima WHERE id NOT IN (SELECT id FROM objects)", [])
    }

    /// Every source entity held, with its owner, read without restoring anything: for `c2-node data export`, which
    /// may read a running node's database.
    pub fn source_entities(&self) -> Result<Vec<(String, Entity)>> {
        let mut q = self.conn.prepare("SELECT owner, bytes FROM entities WHERE id LIKE 'src-%' ORDER BY id")?;
        let rows = q.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?)))?;
        rows.map(|r| {
            let (owner, bytes) = r?;
            Ok((owner, decode(&bytes)?))
        })
        .collect()
    }

    /// The revocation list held, unchecked.
    pub fn revocations(&self) -> Result<Option<SignedRevocations>> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = 'revocations'", [], |row| row.get::<_, Vec<u8>>(0))
            .optional()?
            .map(|b| decode(&b))
            .transpose()
    }

    /// Drops an object whose bytes failed their check (CRITICAL_DATA_PLAN.md step 3), keeping it pinned: it is fetched
    /// again, and held once a good copy comes.
    pub fn drop_object(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM objects WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The source an object is held on board for, if it is.
    pub fn pinned_for(&self, id: &str) -> Result<Option<String>> {
        self.conn.query_row("SELECT source FROM onboard WHERE id = ?1", [id], |row| row.get(0)).optional()
    }

    /// Writes other bytes under an object's id, as a disk going bad or a hand editing the database would: for the
    /// checks that such a copy is found (`tests/verify.rs`). Nothing else writes an object but `put_object`.
    #[doc(hidden)]
    pub fn spoil_object(&self, id: &str, bytes: &[u8]) -> Result<()> {
        self.conn.execute("UPDATE objects SET bytes = ?2 WHERE id = ?1", params![id, bytes])?;
        Ok(())
    }

    /// Runs `f` in one transaction.
    pub fn batch(&mut self, f: impl FnOnce(&Writer) -> Result<()>) -> Result<()> {
        let tx = self.conn.transaction()?;
        f(&Writer(&tx))?;
        tx.commit()
    }

    /// Ids of stored entities whose bounding box meets the given box.
    pub fn within(
        &self,
        min_lat: f64,
        min_lon: f64,
        max_lat: f64,
        max_lon: f64,
    ) -> Result<Vec<String>> {
        let mut q = self.conn.prepare(
            "SELECT r.id FROM entity_area a JOIN entity_area_id r ON r.rowid = a.rowid
             WHERE a.max_lat >= ?1 AND a.min_lat <= ?2 AND a.max_lon >= ?3 AND a.min_lon <= ?4
             ORDER BY r.id",
        )?;
        let rows = q.query_map(params![min_lat, max_lat, min_lon, max_lon], |row| {
            row.get::<_, String>(0)
        })?;
        rows.collect()
    }
}

fn decode<T: Message + Default>(bytes: &[u8]) -> Result<T> {
    T::decode(bytes).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Blob, Box::new(e))
    })
}

/// The writes of one transaction.
pub struct Writer<'a>(&'a Transaction<'a>);

impl Writer<'_> {
    pub fn put_entity(&self, owner: &str, e: &Entity) -> Result<()> {
        self.0.execute(
            "INSERT INTO entities(id, owner, bytes) VALUES(?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET owner = ?2, bytes = ?3",
            params![e.entity_id, owner, e.encode_to_vec()],
        )?;
        Ok(())
    }

    pub fn put_seal(&self, kind: i32, id: &str, bytes: &[u8]) -> Result<()> {
        self.0.execute(
            "INSERT INTO seals(kind, id, bytes) VALUES(?1, ?2, ?3)
             ON CONFLICT(kind, id) DO UPDATE SET bytes = ?3",
            params![kind, id, bytes],
        )?;
        Ok(())
    }

    pub fn put_rule(&self, r: &RuleDoc) -> Result<()> {
        self.0.execute(
            "INSERT INTO rules(id, bytes) VALUES(?1, ?2) ON CONFLICT(id) DO UPDATE SET bytes = ?2",
            params![r.id, r.encode_to_vec()],
        )?;
        Ok(())
    }

    pub fn put_preset(&self, p: &PresetDoc) -> Result<()> {
        self.0.execute(
            "INSERT INTO presets(id, bytes) VALUES(?1, ?2) ON CONFLICT(id) DO UPDATE SET bytes = ?2",
            params![p.id, p.encode_to_vec()],
        )?;
        Ok(())
    }

    pub fn put_team(&self, t: &TeamDoc) -> Result<()> {
        self.0.execute(
            "INSERT INTO teams(id, bytes) VALUES(?1, ?2) ON CONFLICT(id) DO UPDATE SET bytes = ?2",
            params![t.id, t.encode_to_vec()],
        )?;
        Ok(())
    }

    pub fn put_zone(&self, z: &ZoneDoc) -> Result<()> {
        self.0.execute(
            "INSERT INTO zones(id, bytes) VALUES(?1, ?2) ON CONFLICT(id) DO UPDATE SET bytes = ?2",
            params![z.id, z.encode_to_vec()],
        )?;
        Ok(())
    }

    /// Forgets the entity and its area. Its corrections stay: they outlive it.
    pub fn delete_entity(&self, id: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM entities WHERE id = ?1", params![id])?;
        self.unindex_area(id)
    }

    pub fn put_correction(
        &self,
        entity_id: &str,
        field_path: &str,
        value: &Entity,
        by: &Provenance,
    ) -> Result<()> {
        self.0.execute(
            "INSERT INTO corrections(entity_id, field_path, value, provenance) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(entity_id, field_path) DO UPDATE SET value = ?3, provenance = ?4",
            params![entity_id, field_path, value.encode_to_vec(), by.encode_to_vec()],
        )?;
        Ok(())
    }

    pub fn put_task(&self, t: &Task) -> Result<()> {
        self.put_ordered("tasks", &t.task_id, t.encode_to_vec())
    }

    pub fn delete_task(&self, id: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM tasks WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn delete_alert(&self, id: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM alerts WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn put_alert(&self, a: &Alert) -> Result<()> {
        self.put_ordered("alerts", &a.alert_id, a.encode_to_vec())
    }

    /// Insert keeping creation order: an existing row keeps its `seq`.
    fn put_ordered(&self, table: &str, id: &str, bytes: Vec<u8>) -> Result<()> {
        self.0.execute(
            &format!(
                "INSERT INTO {table}(id, seq, bytes)
                 VALUES(?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM {table}), ?2)
                 ON CONFLICT(id) DO UPDATE SET bytes = ?2"
            ),
            params![id, bytes],
        )?;
        Ok(())
    }

    pub fn set_issued(&self, issued: u64) -> Result<()> {
        self.0.execute(
            "INSERT INTO meta(key, value) VALUES('issued', ?1)
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![issued.to_le_bytes().to_vec()],
        )?;
        Ok(())
    }

    pub fn set_revocations(&self, signed: &SignedRevocations) -> Result<()> {
        self.0.execute(
            "INSERT INTO meta(key, value) VALUES('revocations', ?1)
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![signed.encode_to_vec()],
        )?;
        Ok(())
    }

    pub fn set_clock(&self, stamp: &Hlc) -> Result<()> {
        self.0.execute(
            "INSERT INTO meta(key, value) VALUES('clock', ?1)
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![stamp.encode_to_vec()],
        )?;
        Ok(())
    }

    /// Records the entity's bounding box, or removes its row if it has no position or shape.
    pub fn index_area(&self, e: &Entity) -> Result<()> {
        let Some((min_lat, max_lat, min_lon, max_lon)) = bounds(e) else {
            return self.unindex_area(&e.entity_id);
        };
        let held: Option<i64> = self
            .0
            .query_row(
                "SELECT rowid FROM entity_area_id WHERE id = ?1",
                params![e.entity_id],
                |row| row.get(0),
            )
            .optional()?;
        match held {
            Some(rowid) => {
                self.0.execute(
                    "UPDATE entity_area SET min_lat=?2, max_lat=?3, min_lon=?4, max_lon=?5 WHERE rowid=?1",
                    params![rowid, min_lat, max_lat, min_lon, max_lon],
                )?;
            }
            None => {
                self.0.execute(
                    "INSERT INTO entity_area(min_lat, max_lat, min_lon, max_lon) VALUES(?1, ?2, ?3, ?4)",
                    params![min_lat, max_lat, min_lon, max_lon],
                )?;
                self.0.execute(
                    "INSERT INTO entity_area_id(id, rowid) VALUES(?1, ?2)",
                    params![e.entity_id, self.0.last_insert_rowid()],
                )?;
            }
        }
        Ok(())
    }

    fn unindex_area(&self, id: &str) -> Result<()> {
        let held: Option<i64> = self
            .0
            .query_row(
                "SELECT rowid FROM entity_area_id WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(rowid) = held {
            self.0
                .execute("DELETE FROM entity_area WHERE rowid = ?1", params![rowid])?;
            self.0
                .execute("DELETE FROM entity_area_id WHERE id = ?1", params![id])?;
        }
        Ok(())
    }
}

/// (min_lat, max_lat, min_lon, max_lon) of an entity's position or shape.
fn bounds(e: &Entity) -> Option<(f64, f64, f64, f64)> {
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut pad = (0.0, 0.0);
    if let Some(p) = e.location.as_ref().and_then(|l| l.position.as_ref()) {
        points.push((p.lat_deg, p.lon_deg));
    }
    match e.geo_shape.as_ref().and_then(|s| s.shape.as_ref()) {
        Some(geo_shape::Shape::Polygon(poly)) => {
            points.extend(poly.points.iter().map(|p| (p.lat_deg, p.lon_deg)));
        }
        Some(geo_shape::Shape::Circle(c)) => {
            if let Some(center) = &c.center {
                points.push((center.lat_deg, center.lon_deg));
                // Metres to degrees, erring wide so the box holds the circle: a degree of latitude is 110,574 m at
                // the shortest (the equator), and of longitude never under 111,319 m × cos(lat) on WGS-84.
                let dlat = c.radius_m / 110_574.0;
                let dlon = c.radius_m / (111_319.0 * center.lat_deg.to_radians().cos().abs().max(0.01));
                pad = (dlat, dlon);
            }
        }
        None => {}
    }
    let first = *points.first()?;
    let (mut min_lat, mut max_lat, mut min_lon, mut max_lon) = (first.0, first.0, first.1, first.1);
    for (lat, lon) in &points {
        min_lat = min_lat.min(*lat);
        max_lat = max_lat.max(*lat);
        min_lon = min_lon.min(*lon);
        max_lon = max_lon.max(*lon);
    }
    Some((
        min_lat - pad.0,
        max_lat + pad.0,
        min_lon - pad.1,
        max_lon + pad.1,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Circle, GeoShape, LatLon, Location, Polygon, Position};

    #[test]
    fn an_object_held_on_board_is_never_pushed_out() {
        let db = Db::open(":memory:").unwrap();
        db.put_object("a", "image/png", b"1", 2).unwrap();
        db.pin("a", "src-x", 1).unwrap();
        db.put_object("b", "image/png", b"2", 2).unwrap();
        db.put_object("c", "image/png", b"3", 2).unwrap();
        db.put_object("d", "image/png", b"4", 2).unwrap();
        assert!(db.has_object("a").unwrap(), "pinned");
        assert!(!db.has_object("b").unwrap(), "the oldest unpinned went");
        assert_eq!(db.pinned().unwrap(), vec![("a".to_string(), "src-x".to_string(), 1)]);
        db.unpin("a").unwrap();
        db.put_object("e", "image/png", b"5", 2).unwrap();
        assert!(!db.has_object("a").unwrap(), "let go, it ages out");
    }

    #[test]
    fn objects_are_kept_by_id_and_the_oldest_go_first() {
        let db = Db::open(":memory:").unwrap();
        for i in 0..5u8 {
            db.put_object(&format!("{i}"), "image/png", &[i], 3)
                .unwrap();
        }
        // The same object again is no change, and doesn't count as newer.
        db.put_object("2", "image/png", &[2], 3).unwrap();
        assert_eq!(db.object("0").unwrap(), None);
        assert_eq!(db.object("1").unwrap(), None);
        assert_eq!(db.object("2").unwrap(), Some(("image/png".into(), vec![2])));
        assert_eq!(db.object("4").unwrap(), Some(("image/png".into(), vec![4])));
    }

    #[test]
    fn keeping_an_object_reads_indexes_not_the_table() {
        let db = Db::open(":memory:").unwrap();
        let plan = |sql: &str| -> String {
            let mut q = db.conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            q.query_map([], |r| r.get::<_, String>(3)).unwrap().map(|r| r.unwrap()).collect::<Vec<_>>().join("; ")
        };
        let newest = plan("SELECT IFNULL(MAX(stored), 0) + 1 FROM objects");
        assert!(newest.contains("objects_by_stored"), "{newest}");
        let oldest = plan("SELECT stored FROM objects WHERE content_type = 'x' ORDER BY stored DESC LIMIT 1 OFFSET 5");
        assert!(oldest.contains("objects_by_kind"), "{oldest}");
    }

    #[test]
    fn zones_kept_as_entities_become_docs_once() {
        let mut db = Db::open(":memory:").unwrap();
        let zone = Entity {
            entity_id: "z-1".into(),
            no_expiry: true,
            ontology: Some(crate::pb::Ontology {
                template: Template::Geo as i32,
                ..Default::default()
            }),
            aliases: Some(crate::pb::Aliases {
                name: "NO-GO".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        db.batch(|w| w.put_entity("n1/browser", &zone)).unwrap();

        let first = db.load().unwrap();
        assert!(first.entities.is_empty());
        assert_eq!(first.zones.len(), 1);
        assert_eq!(first.zones[0].created_by, "n1/browser");
        assert_eq!(first.zones[0].name.as_ref().unwrap().value, "NO-GO");

        // The old row is gone, so a later delete of the doc can't be undone by it.
        let second = db.load().unwrap();
        assert!(second.entities.is_empty());
        assert_eq!(second.zones, first.zones);
    }

    fn at(lat: f64, lon: f64) -> Entity {
        Entity {
            entity_id: "p".into(),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: lat,
                    lon_deg: lon,
                    alt_hae_m: 0.0,
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn shaped(id: &str, shape: geo_shape::Shape) -> Entity {
        Entity {
            entity_id: id.into(),
            geo_shape: Some(GeoShape { shape: Some(shape) }),
            ..Default::default()
        }
    }

    #[test]
    fn opening_twice_is_harmless_and_a_fresh_database_is_empty() {
        let dir = std::env::temp_dir().join(format!("c2-db-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        let _ = std::fs::remove_file(&path);
        {
            let mut db = Db::open(&path).unwrap();
            let kept = db.load().unwrap();
            assert!(kept.entities.is_empty() && kept.tasks.is_empty() && kept.clock.is_none());
            assert_eq!(kept.issued, 0);
        }
        Db::open(&path).unwrap().load().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounds_of_a_point_a_polygon_and_a_circle() {
        assert_eq!(bounds(&at(10.0, 20.0)), Some((10.0, 10.0, 20.0, 20.0)));
        assert_eq!(bounds(&Entity::default()), None);

        let pt = |lat, lon| LatLon {
            lat_deg: lat,
            lon_deg: lon,
        };
        let poly = shaped(
            "z",
            geo_shape::Shape::Polygon(Polygon {
                points: vec![pt(1.0, 5.0), pt(3.0, 4.0), pt(2.0, 6.0)],
            }),
        );
        assert_eq!(bounds(&poly), Some((1.0, 3.0, 4.0, 6.0)));

        let circle = shaped(
            "c",
            geo_shape::Shape::Circle(Circle {
                center: Some(pt(0.0, 0.0)),
                radius_m: 111_320.0,
            }),
        );
        let (min_lat, max_lat, min_lon, max_lon) = bounds(&circle).unwrap();
        // The box holds the circle as it lies on WGS-84 (its northmost and eastmost points by the geodesic), and is
        // no more than 1% wider than it.
        use c2_route::geo::{destination, LatLon as Ll};
        let n = destination(Ll::new(0.0, 0.0), 0.0, 111_320.0);
        let e = destination(Ll::new(0.0, 0.0), 90.0, 111_320.0);
        assert!(max_lat >= n.lat && -min_lat >= n.lat && max_lat < n.lat * 1.01, "{max_lat} {}", n.lat);
        assert!(max_lon >= e.lon && -min_lon >= e.lon && max_lon < e.lon * 1.01, "{max_lon} {}", e.lon);
    }

    #[test]
    fn within_finds_an_entity_for_a_box_around_it_and_not_elsewhere() {
        let mut db = Db::open(":memory:").unwrap();
        db.load().unwrap();
        db.batch(|w| w.index_area(&at(10.0, 20.0))).unwrap();
        assert_eq!(db.within(9.0, 19.0, 11.0, 21.0).unwrap(), ["p"]);
        assert!(db.within(30.0, 30.0, 31.0, 31.0).unwrap().is_empty());
        // Moving it updates the box rather than adding another.
        db.batch(|w| w.index_area(&at(40.0, 40.0))).unwrap();
        assert!(db.within(9.0, 19.0, 11.0, 21.0).unwrap().is_empty());
        assert_eq!(db.within(39.0, 39.0, 41.0, 41.0).unwrap(), ["p"]);
        db.batch(|w| w.delete_entity("p")).unwrap();
        assert!(db.within(-90.0, -180.0, 90.0, 180.0).unwrap().is_empty());
    }
}
