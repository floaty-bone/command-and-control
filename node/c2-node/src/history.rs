//! A gateway's long history (§8): what happened in the picture, kept as Parquet files that DuckDB
//! can query in place, such as `select * from 'history/gw-1/positions-*.parquet'`.
//!
//! Five tables, each its own files: `positions` (at most one a second per entity), `changes` (an
//! entity appearing, going, renamed or reclassified), `tasks` (every status change), `alerts` and
//! `audit` (every order, stop, correction and acknowledgement, and who made it).
//!
//! Every 10 s what has built up is written as one small, complete file, so a crash loses at most
//! those 10 s. Once an hour is over its small files are merged into one, `positions-20261028T14.parquet`.
//! A file is written under a temporary name and renamed when done, so a reader never sees half of one.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use arrow_array::cast::AsArray;
use arrow_array::types::{Float64Type, TimestampMillisecondType};
use arrow_array::{
    ArrayRef, BooleanArray, Float64Array, Int64Array, RecordBatch, StringArray,
    TimestampMillisecondArray,
};
use arrow_schema::{DataType, Field, Schema, SchemaRef, TimeUnit};
use parquet::arrow::ArrowWriter;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::basic::Compression;
use parquet::file::properties::WriterProperties;
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::file::statistics::Statistics;
use tokio::sync::broadcast::error::RecvError;

use crate::node::{Event, Node};
use crate::pb::{Alert, Entity, Position, Task, TrailPoint, task_spec};
use crate::store::ChangeKind;

/// How often what has built up is written out.
pub const FLUSH_EVERY: Duration = Duration::from_secs(10);
/// A table holding this many rows is written out without waiting.
const FLUSH_ROWS: usize = 10_000;
/// The least time between two kept positions of one entity.
const SAMPLE_MS: i64 = 1_000;
const HOUR_MS: i64 = 3_600_000;
/// The most positions one trail query returns: an hour at one a second.
pub const MAX_TRAIL: usize = 3_600;

/// One cell. The first column of every table is its time.
#[derive(Debug, Clone, PartialEq)]
enum V {
    S(String),
    F(f64),
    I(i64),
    B(bool),
}

struct Table {
    name: &'static str,
    schema: SchemaRef,
    /// Rows not yet written: the time, then the other columns in schema order.
    rows: Vec<(i64, Vec<V>)>,
}

impl Table {
    fn new(name: &'static str, columns: &[(&str, DataType)]) -> Table {
        let time = DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into()));
        let mut fields = vec![Field::new("time", time, false)];
        fields.extend(
            columns
                .iter()
                .map(|(n, t)| Field::new(*n, t.clone(), false)),
        );
        Table {
            name,
            schema: Arc::new(Schema::new(fields)),
            rows: Vec::new(),
        }
    }

    fn batch(&self) -> parquet::errors::Result<RecordBatch> {
        let times: Vec<i64> = self.rows.iter().map(|(t, _)| *t).collect();
        let mut columns: Vec<ArrayRef> = vec![Arc::new(
            TimestampMillisecondArray::from(times).with_timezone("UTC"),
        )];
        for (i, field) in self.schema.fields().iter().skip(1).enumerate() {
            let cells = self.rows.iter().map(|(_, r)| &r[i]);
            let column: ArrayRef = match field.data_type() {
                DataType::Utf8 => Arc::new(StringArray::from_iter_values(cells.map(|c| match c {
                    V::S(s) => s.as_str(),
                    _ => "",
                }))),
                DataType::Float64 => {
                    Arc::new(Float64Array::from_iter_values(cells.map(|c| match c {
                        V::F(f) => *f,
                        _ => 0.0,
                    })))
                }
                DataType::Int64 => Arc::new(Int64Array::from_iter_values(cells.map(|c| match c {
                    V::I(i) => *i,
                    _ => 0,
                }))),
                _ => Arc::new(BooleanArray::from_iter(
                    cells.map(|c| Some(matches!(c, V::B(true)))),
                )),
            };
            columns.push(column);
        }
        Ok(RecordBatch::try_new(self.schema.clone(), columns)?)
    }
}

/// What the recorder last saw of an entity, to tell a real change from a republish.
#[derive(Default)]
struct Seen {
    name: String,
    disposition: String,
}

pub struct Recorder {
    dir: PathBuf,
    positions: Table,
    changes: Table,
    tasks: Table,
    alerts: Table,
    audit: Table,
    last_position: HashMap<String, i64>,
    entities: HashMap<String, Seen>,
    /// Each task's status and whether a stop was asked, as last recorded.
    tasks_seen: HashMap<String, (i32, bool)>,
    /// What the audit holds, by `record_id`, including what earlier runs wrote: a node learning
    /// again of an order it already logged, after a restart, doesn't log it twice.
    audited: HashSet<String>,
}

impl Recorder {
    /// A recorder writing into `dir`, made if missing. Hours left unmerged by a node that stopped
    /// are merged now, and files a crash left half written are removed.
    pub fn open(dir: impl Into<PathBuf>) -> parquet::errors::Result<Recorder> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "part") {
                tracing::warn!(file = %path.display(), "removing a file left half written");
                std::fs::remove_file(path)?;
            }
        }
        let s = || DataType::Utf8;
        let f = || DataType::Float64;
        let rec = Recorder {
            positions: Table::new(
                "positions",
                &[
                    ("entity_id", s()),
                    ("lat", f()),
                    ("lon", f()),
                    ("alt_m", f()),
                    ("heading_deg", f()),
                    ("speed_mps", f()),
                ],
            ),
            changes: Table::new(
                "changes",
                &[
                    ("entity_id", s()),
                    ("change", s()),
                    ("name", s()),
                    ("template", s()),
                    ("disposition", s()),
                    ("owner", s()),
                ],
            ),
            tasks: Table::new(
                "tasks",
                &[
                    ("task_id", s()),
                    ("name", s()),
                    ("assignee_id", s()),
                    ("order", s()),
                    ("status", s()),
                    ("status_version", DataType::Int64),
                    ("issued_by", s()),
                ],
            ),
            alerts: Table::new(
                "alerts",
                &[
                    ("alert_id", s()),
                    ("level", s()),
                    ("subject_id", s()),
                    ("rule", s()),
                    ("detail", s()),
                    ("acknowledged", DataType::Boolean),
                    ("cleared", DataType::Boolean),
                ],
            ),
            audit: Table::new(
                "audit",
                &[
                    ("issued_by", s()),
                    ("action", s()),
                    ("subject_id", s()),
                    ("detail", s()),
                    ("record_id", s()),
                ],
            ),
            audited: audited(&dir)?,
            dir,
            last_position: HashMap::new(),
            entities: HashMap::new(),
            tasks_seen: HashMap::new(),
        };
        rec.merge_hours_before(i64::MAX)?;
        Ok(rec)
    }

    fn tables(&mut self) -> [&mut Table; 5] {
        [
            &mut self.positions,
            &mut self.changes,
            &mut self.tasks,
            &mut self.alerts,
            &mut self.audit,
        ]
    }

    /// Rows waiting to be written, over all tables.
    pub fn pending(&mut self) -> usize {
        self.tables().iter().map(|t| t.rows.len()).sum()
    }

    /// Takes one event into the buffers. `now_ms` is when the node learned of it; positions are
    /// timed by their source instead, so a trail is right even when a report arrives late.
    pub fn record(&mut self, event: &Event, now_ms: i64) {
        match event {
            Event::Entity(change) => self.entity(&change.kind, &change.entity, now_ms),
            Event::Task(change) => self.task(&change.task, change.created, now_ms),
            Event::Alert { alert, .. } => self.alert(alert, now_ms),
            Event::Peer { .. }
            | Event::Link(_)
            | Event::AgentRequest(_)
            | Event::AgentEvent(_)
            | Event::AgentPresence(_)
            | Event::AgentDecision(_)
            | Event::AgentJobs(_)
            | Event::AgentSteer(_) => {}
        }
    }

    fn entity(&mut self, kind: &ChangeKind, e: &Entity, now_ms: i64) {
        let id = e.entity_id.clone();
        let provenance = e.provenance.clone().unwrap_or_default();
        let at = provenance
            .source_update_time
            .as_ref()
            .map(|t| t.physical_ms as i64)
            .filter(|t| *t > 0)
            .unwrap_or(now_ms);
        let name = e
            .aliases
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let disposition = e
            .mil_view
            .as_ref()
            .map(|m| short(m.disposition().as_str_name(), "DISPOSITION_"))
            .unwrap_or_default();
        let template = e
            .ontology
            .as_ref()
            .map(|o| short(o.template().as_str_name(), "TEMPLATE_"))
            .unwrap_or_default();

        if *kind == ChangeKind::Deleted {
            self.entities.remove(&id);
            self.last_position.remove(&id);
            self.changes.rows.push((
                now_ms,
                vec![
                    V::S(id),
                    V::S("deleted".into()),
                    V::S(name),
                    V::S(template),
                    V::S(disposition),
                    V::S(provenance.source_node_id),
                ],
            ));
            return;
        }

        if let Some(loc) = &e.location
            && let Some(p) = &loc.position
        {
            let last = self.last_position.get(&id).copied();
            if last.is_none_or(|t| at >= t + SAMPLE_MS) {
                self.last_position.insert(id.clone(), at);
                self.positions.rows.push((
                    at,
                    vec![
                        V::S(id.clone()),
                        V::F(p.lat_deg),
                        V::F(p.lon_deg),
                        V::F(p.alt_hae_m),
                        V::F(loc.heading_deg),
                        V::F(loc.speed_mps),
                    ],
                ));
            }
        }

        let seen = self.entities.entry(id.clone()).or_default();
        let new = *kind == ChangeKind::Created;
        if new || seen.name != name || seen.disposition != disposition {
            let change = if new { "created" } else { "updated" };
            self.changes.rows.push((
                now_ms,
                vec![
                    V::S(id.clone()),
                    V::S(change.into()),
                    V::S(name.clone()),
                    V::S(template),
                    V::S(disposition.clone()),
                    V::S(provenance.source_node_id),
                ],
            ));
        }
        seen.name = name;
        seen.disposition = disposition.clone();

        let corrections: Vec<_> = e.overrides.iter().flat_map(|o| &o.overrides).collect();
        for o in corrections {
            let provenance = o.provenance.clone().unwrap_or_default();
            let stamp = provenance.source_update_time.unwrap_or_default();
            let value = match o.field_path.as_str() {
                "mil_view.disposition" => disposition.clone(),
                "signal.track_id" => e
                    .signal
                    .as_ref()
                    .map(|s| s.track_id.clone())
                    .unwrap_or_default(),
                "target_priority.threat_range_m" => format!(
                    "{:.0} m",
                    e.target_priority.as_ref().map_or(0.0, |t| t.threat_range_m)
                ),
                "target_priority.threat_ceiling_m" => {
                    let tp = e.target_priority.clone().unwrap_or_default();
                    let from = if tp.threat_ceiling_ref() == crate::pb::AltRef::Agl { "AGL" } else { "MSL" };
                    format!("{:.0} m {from}", tp.threat_ceiling_m)
                }
                "target_priority.threat_antenna_m" => format!(
                    "{:.0} m",
                    e.target_priority.as_ref().map_or(0.0, |t| t.threat_antenna_m)
                ),
                "target_priority.line_of_sight" => e
                    .target_priority
                    .as_ref()
                    .is_some_and(|t| t.line_of_sight)
                    .to_string(),
                _ => e
                    .aliases
                    .as_ref()
                    .map(|a| a.name.clone())
                    .unwrap_or_default(),
            };
            self.audit(
                stamp.physical_ms as i64,
                provenance.integration_name,
                "correct",
                id.clone(),
                format!("{} = {value}", o.field_path),
                format!(
                    "{id}#{}@{}.{}",
                    o.field_path, stamp.physical_ms, stamp.logical
                ),
            );
        }
    }

    fn task(&mut self, t: &Task, created: bool, now_ms: i64) {
        let by = t
            .provenance
            .as_ref()
            .map(|p| p.integration_name.clone())
            .unwrap_or_default();
        let order = order_name(t);
        // Not the status version: the agent bumps it with every progress report too.
        let now = (t.status, t.cancel_requested);
        let before = self.tasks_seen.insert(t.task_id.clone(), now);
        // Progress reports change neither the status nor the stop flag.
        if before == Some(now) {
            return;
        }
        self.tasks.rows.push((
            now_ms,
            vec![
                V::S(t.task_id.clone()),
                V::S(t.name.clone()),
                V::S(t.assignee_id.clone()),
                V::S(order.into()),
                V::S(short(t.status().as_str_name(), "TASK_STATUS_")),
                V::I(t.status_version as i64),
                V::S(by.clone()),
            ],
        ));
        if created || before.is_none() {
            let issued = t
                .create_time
                .as_ref()
                .map(|c| c.seconds * 1000 + i64::from(c.nanos) / 1_000_000)
                .filter(|ms| *ms > 0)
                .unwrap_or(now_ms);
            self.audit(
                issued,
                by.clone(),
                "order",
                t.assignee_id.clone(),
                format!("{order} {}", t.name),
                format!("order:{}", t.task_id),
            );
        }
        if t.cancel_requested {
            self.audit(
                now_ms,
                by,
                "stop",
                t.assignee_id.clone(),
                t.name.clone(),
                format!("stop:{}", t.task_id),
            );
        }
    }

    fn alert(&mut self, a: &Alert, now_ms: i64) {
        self.alerts.rows.push((
            now_ms,
            vec![
                V::S(a.alert_id.clone()),
                V::S(short(a.level().as_str_name(), "ALERT_LEVEL_")),
                V::S(a.subject_id.clone()),
                V::S(a.rule.clone()),
                V::S(a.detail.clone()),
                V::B(a.acknowledged),
                V::B(a.cleared_time.is_some()),
            ],
        ));
        if a.acknowledged {
            // The node keeps no record of who acknowledged, only that someone did.
            self.audit(
                now_ms,
                String::new(),
                "acknowledge",
                a.subject_id.clone(),
                a.detail.clone(),
                format!("ack:{}", a.alert_id),
            );
        }
    }

    /// Adds an audit row, unless the audit already holds `record_id`.
    fn audit(
        &mut self,
        at: i64,
        by: String,
        action: &str,
        subject_id: String,
        detail: String,
        record_id: String,
    ) {
        if self.audited.insert(record_id.clone()) {
            let row = vec![
                V::S(by),
                V::S(action.into()),
                V::S(subject_id),
                V::S(detail),
                V::S(record_id),
            ];
            self.audit.rows.push((at, row));
        }
    }

    /// Where `entity_id` was from `since_ms` to `until_ms`: oldest first, and only the newest
    /// `MAX_TRAIL`. From the files, skipping every row group whose time or id range can't hold a
    /// match, and from the rows not yet written.
    pub fn trail(
        &self,
        entity_id: &str,
        since_ms: i64,
        until_ms: i64,
    ) -> parquet::errors::Result<Vec<TrailPoint>> {
        let wanted = |t: i64| t >= since_ms && t <= until_ms;
        let point = |time_ms, lat_deg, lon_deg, alt_hae_m| TrailPoint {
            time_ms,
            position: Some(Position {
                lat_deg,
                lon_deg,
                alt_hae_m,
            }),
        };
        let id = entity_id.as_bytes();
        let mut points = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if split_name(&path).is_none_or(|(table, _)| table != "positions") {
                continue;
            }
            let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(&path)?)?;
            let groups: Vec<usize> = reader
                .metadata()
                .row_groups()
                .iter()
                .enumerate()
                .filter(|(_, rg)| {
                    let times = match rg.column(0).statistics() {
                        Some(Statistics::Int64(s)) => s.min_opt().zip(s.max_opt()),
                        _ => None,
                    };
                    let ids = match rg.column(1).statistics() {
                        Some(Statistics::ByteArray(s)) => s.min_opt().zip(s.max_opt()),
                        _ => None,
                    };
                    times.is_none_or(|(lo, hi)| *hi >= since_ms && *lo <= until_ms)
                        && ids.is_none_or(|(lo, hi)| lo.data() <= id && id <= hi.data())
                })
                .map(|(i, _)| i)
                .collect();
            if groups.is_empty() {
                continue;
            }
            for batch in reader.with_row_groups(groups).build()? {
                let b = batch?;
                let time = b.column(0).as_primitive::<TimestampMillisecondType>();
                let ids = b.column(1).as_string::<i32>();
                let [lat, lon, alt] = [2, 3, 4].map(|c| b.column(c).as_primitive::<Float64Type>());
                for i in 0..b.num_rows() {
                    if ids.value(i) == entity_id && wanted(time.value(i)) {
                        points.push(point(
                            time.value(i),
                            lat.value(i),
                            lon.value(i),
                            alt.value(i),
                        ));
                    }
                }
            }
        }
        for (t, row) in &self.positions.rows {
            if let [V::S(id), V::F(lat), V::F(lon), V::F(alt), ..] = &row[..]
                && id == entity_id
                && wanted(*t)
            {
                points.push(point(*t, *lat, *lon, *alt));
            }
        }
        points.sort_by_key(|p| p.time_ms);
        points.dedup_by_key(|p| p.time_ms);
        let extra = points.len().saturating_sub(MAX_TRAIL);
        points.drain(..extra);
        Ok(points)
    }

    /// Writes every table's waiting rows as a file of its own, then merges any hour that ended
    /// before `now_ms`.
    pub fn flush(&mut self, now_ms: i64) -> parquet::errors::Result<()> {
        let dir = self.dir.clone();
        for table in self.tables() {
            if table.rows.is_empty() {
                continue;
            }
            let first = table.rows[0].0;
            let path = unused(&dir, table.name, &stamp(first, true));
            write(&path, table.schema.clone(), [table.batch()?])?;
            table.rows.clear();
        }
        self.merge_hours_before(now_ms - now_ms.rem_euclid(HOUR_MS))
    }

    /// Merges the small files of each hour that started before `cutoff_ms` into one.
    fn merge_hours_before(&self, cutoff_ms: i64) -> parquet::errors::Result<()> {
        let cutoff = stamp(cutoff_ms, false);
        let mut hours: HashMap<(String, String), Vec<PathBuf>> = HashMap::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let path = entry?.path();
            let Some((table, at)) = split_name(&path) else {
                continue;
            };
            // Only the small files, named to the second; an hour's own file is named to the hour.
            if at.len() > 11 && at[..11] < *cutoff {
                hours
                    .entry((table, at[..11].to_string()))
                    .or_default()
                    .push(path);
            }
        }
        for ((table, hour), mut parts) in hours {
            let target = self.dir.join(format!("{table}-{hour}.parquet"));
            // A merge that stopped after writing the hour's file but before removing its parts.
            if target.exists() {
                parts.retain(|p| p != &target);
                parts.iter().try_for_each(std::fs::remove_file)?;
                continue;
            }
            parts.sort();
            let mut batches = Vec::new();
            let mut schema = None;
            for p in &parts {
                let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(p)?)?;
                schema.get_or_insert_with(|| reader.schema().clone());
                for batch in reader.build()? {
                    batches.push(batch?);
                }
            }
            if let Some(schema) = schema {
                write(&target, schema, batches)?;
            }
            parts.iter().try_for_each(std::fs::remove_file)?;
        }
        Ok(())
    }
}

/// The `record_id` of every audit row already written in `dir`.
fn audited(dir: &Path) -> parquet::errors::Result<HashSet<String>> {
    let mut ids = HashSet::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if split_name(&path).is_none_or(|(table, _)| table != "audit") {
            continue;
        }
        for batch in ParquetRecordBatchReaderBuilder::try_new(File::open(&path)?)?.build()? {
            let batch = batch?;
            let column = batch
                .column_by_name("record_id")
                .and_then(|c| c.as_string_opt::<i32>());
            ids.extend(column.into_iter().flatten().flatten().map(str::to_string));
        }
    }
    Ok(ids)
}

/// Writes `batches` to `path` through a temporary file.
fn write(
    path: &Path,
    schema: SchemaRef,
    batches: impl IntoIterator<Item = RecordBatch>,
) -> parquet::errors::Result<()> {
    let part = path.with_extension("parquet.part");
    let props = WriterProperties::builder()
        .set_compression(Compression::SNAPPY)
        .build();
    let mut writer = ArrowWriter::try_new(File::create(&part)?, schema, Some(props))?;
    for batch in batches {
        writer.write(&batch)?;
    }
    writer.close()?;
    std::fs::rename(&part, path)?;
    Ok(())
}

/// A file name for `table` at `at` that isn't taken: two flushes in one second get `-1`, `-2`.
fn unused(dir: &Path, table: &str, at: &str) -> PathBuf {
    let mut path = dir.join(format!("{table}-{at}.parquet"));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{table}-{at}-{n}.parquet"));
        n += 1;
    }
    path
}

/// `positions-20261028T140510.parquet` → ("positions", "20261028T140510").
fn split_name(path: &Path) -> Option<(String, String)> {
    let stem = path.file_name()?.to_str()?.strip_suffix(".parquet")?;
    let (table, at) = stem.split_once('-')?;
    Some((table.to_string(), at.to_string()))
}

/// UTC, as `20261028T14` for an hour or `20261028T140510` to the second.
fn stamp(ms: i64, seconds: bool) -> String {
    let t = time::OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000))
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let hour = format!(
        "{:04}{:02}{:02}T{:02}",
        t.year(),
        t.month() as u8,
        t.day(),
        t.hour()
    );
    if seconds {
        format!("{hour}{:02}{:02}", t.minute(), t.second())
    } else {
        hour
    }
}

/// `DISPOSITION_HOSTILE` → `hostile`.
fn short(name: &str, prefix: &str) -> String {
    name.strip_prefix(prefix).unwrap_or(name).to_lowercase()
}

fn order_name(t: &Task) -> &'static str {
    match t.spec.as_ref().and_then(|s| s.spec.as_ref()) {
        Some(task_spec::Spec::MoveTo(_)) => "move_to",
        Some(task_spec::Spec::Hold(_)) => "hold",
        Some(task_spec::Spec::Orbit(_)) => "orbit",
        Some(task_spec::Spec::Investigate(_)) => "investigate",
        Some(task_spec::Spec::Engage(_)) => "engage",
        Some(task_spec::Spec::Search(_)) => "search",
        Some(task_spec::Spec::ReturnToBase(_)) => "return_to_base",
        Some(task_spec::Spec::Job(_)) => "job",
        None => "",
    }
}

/// One table's files as `c2-node history` reports them.
#[derive(Debug, PartialEq)]
pub struct Summary {
    pub table: String,
    pub files: usize,
    pub rows: i64,
    /// The first and last time in it, in ms since the epoch.
    pub span: Option<(i64, i64)>,
}

/// What `dir` holds, per table, from the files' own statistics: nothing is read but the footers.
pub fn summarize(dir: &Path) -> parquet::errors::Result<Vec<Summary>> {
    let mut by_table: HashMap<String, Summary> = HashMap::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let Some((table, _)) = split_name(&path) else {
            continue;
        };
        let meta = SerializedFileReader::new(File::open(&path)?)?
            .metadata()
            .clone();
        let s = by_table.entry(table.clone()).or_insert(Summary {
            table,
            files: 0,
            rows: 0,
            span: None,
        });
        s.files += 1;
        s.rows += meta.file_metadata().num_rows();
        for rg in meta.row_groups() {
            if let Some(Statistics::Int64(st)) = rg.column(0).statistics()
                && let (Some(lo), Some(hi)) = (st.min_opt(), st.max_opt())
            {
                s.span = Some(match s.span {
                    Some((a, b)) => (a.min(*lo), b.max(*hi)),
                    None => (*lo, *hi),
                });
            }
        }
    }
    let mut out: Vec<Summary> = by_table.into_values().collect();
    out.sort_by(|a, b| a.table.cmp(&b.table));
    Ok(out)
}

/// Records `node`'s events into `dir` until the node goes away, and lets the node answer
/// trail queries from what it holds.
pub fn spawn(node: Arc<Node>, dir: PathBuf) -> parquet::errors::Result<()> {
    let rec = Arc::new(Mutex::new(Recorder::open(&dir)?));
    let _ = node.history.set(rec.clone());
    let mut events = node.events.subscribe();
    drop(node);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(FLUSH_EVERY);
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Ok(event) => {
                        let mut rec = rec.lock().unwrap_or_else(|e| e.into_inner());
                        rec.record(&event, Node::now_ms());
                        if rec.pending() < FLUSH_ROWS {
                            continue;
                        }
                    }
                    Err(RecvError::Lagged(n)) => {
                        tracing::warn!(missed = n, "history fell behind the picture");
                        continue;
                    }
                    Err(RecvError::Closed) => break,
                },
                _ = tick.tick() => {}
            }
            let mut rec = rec.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = rec.flush(Node::now_ms()) {
                tracing::warn!(error = %e, "couldn't write history");
            }
        }
        let _ = rec
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .flush(Node::now_ms());
    });
    tracing::info!(dir = %dir.display(), "recording history");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Aliases, Hlc, Location, MilView, Position, Provenance};
    use crate::store::Change;

    const T0: i64 = 1_793_196_000_000; // 2026-10-28 14:00:00 UTC

    fn at(id: &str, ms: i64, lat: f64) -> Event {
        Event::Entity(Change {
            kind: ChangeKind::Updated,
            entity: Entity {
                entity_id: id.into(),
                provenance: Some(Provenance {
                    source_node_id: "asset-1".into(),
                    source_update_time: Some(Hlc {
                        physical_ms: ms as u64,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                aliases: Some(Aliases {
                    name: id.to_uppercase(),
                    ..Default::default()
                }),
                mil_view: Some(MilView::default()),
                location: Some(Location {
                    position: Some(Position {
                        lat_deg: lat,
                        lon_deg: -7.9,
                        alt_hae_m: 0.0,
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        })
    }

    fn rows(dir: &Path, table: &str) -> i64 {
        summarize(dir)
            .unwrap()
            .into_iter()
            .find(|s| s.table == table)
            .map_or(0, |s| s.rows)
    }

    #[test]
    fn positions_are_kept_once_a_second_and_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::open(dir.path()).unwrap();
        // Five reports in 2.5 s: kept at 0, 1.0 and 2.0 s.
        for i in 0..5 {
            rec.record(&at("alpha-1", T0 + i * 500, 31.0), T0);
        }
        rec.flush(T0 + 3_000).unwrap();
        assert_eq!(rows(dir.path(), "positions"), 3);
        // Republishing the same name and disposition is not a change.
        assert_eq!(rows(dir.path(), "changes"), 1);

        // A new recorder on the same folder (a restart) adds to what is there.
        let mut rec = Recorder::open(dir.path()).unwrap();
        rec.record(&at("alpha-1", T0 + 10_000, 31.1), T0 + 10_000);
        rec.flush(T0 + 11_000).unwrap();
        assert_eq!(rows(dir.path(), "positions"), 4);
        let summary = summarize(dir.path()).unwrap();
        let positions = summary.iter().find(|s| s.table == "positions").unwrap();
        assert_eq!(positions.span, Some((T0, T0 + 10_000)));
    }

    #[test]
    fn a_trail_comes_from_the_files_and_from_what_is_not_yet_written() {
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::open(dir.path()).unwrap();
        for i in 0..5 {
            rec.record(&at("alpha-1", T0 + i * 1_000, 31.0 + i as f64), T0);
            rec.record(&at("bravo-2", T0 + i * 1_000, 40.0), T0);
        }
        rec.flush(T0 + 5_000).unwrap();
        rec.record(&at("alpha-1", T0 + 5_000, 36.0), T0 + 5_000);

        let trail = rec.trail("alpha-1", T0 + 1_000, T0 + 60_000).unwrap();
        let lats: Vec<f64> = trail.iter().map(|p| p.position.unwrap().lat_deg).collect();
        assert_eq!(lats, [32.0, 33.0, 34.0, 35.0, 36.0]);
        assert!(rec.trail("nobody", 0, i64::MAX).unwrap().is_empty());
    }

    #[test]
    fn a_finished_hour_is_merged_into_one_file_and_a_half_written_one_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::open(dir.path()).unwrap();
        for i in 0..3 {
            rec.record(&at("alpha-1", T0 + i * 20_000, 31.0), T0);
            rec.flush(T0 + i * 20_000).unwrap();
        }
        let files = |d: &Path| std::fs::read_dir(d).unwrap().count();
        // Three flushes of two tables (positions, and the first one's change).
        assert_eq!(files(dir.path()), 4);
        // What a crash mid-write leaves.
        std::fs::write(
            dir.path().join("positions-20261028T145959.parquet.part"),
            b"PAR1",
        )
        .unwrap();

        // The next hour's flush merges 14:00 into one file per table.
        rec.flush(T0 + HOUR_MS).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert!(names.contains(&"positions-20261028T14.parquet".to_string()));
        assert!(names.contains(&"changes-20261028T14.parquet".to_string()));
        assert_eq!(rows(dir.path(), "positions"), 3);

        // Reopening removes the half-written file and merges nothing twice.
        Recorder::open(dir.path()).unwrap();
        assert_eq!(files(dir.path()), 2);
        assert_eq!(rows(dir.path(), "positions"), 3);
    }

    #[test]
    fn orders_stops_and_corrections_are_audited() {
        use crate::pb::{Override, Overrides, TaskSpec, TaskStatus};
        use crate::tasks::TaskChange;
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::open(dir.path()).unwrap();
        let mut task = Task {
            task_id: "t1".into(),
            name: "TASK-001".into(),
            assignee_id: "alpha-1".into(),
            spec: Some(TaskSpec {
                spec: Some(task_spec::Spec::Hold(Default::default())),
            }),
            provenance: Some(Provenance {
                integration_name: "ops-1/browser".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let change = |task: &Task, created| {
            Event::Task(TaskChange {
                created,
                task: task.clone(),
            })
        };
        rec.record(&change(&task, true), T0);
        task.status = TaskStatus::Executing as i32;
        task.status_version = 2;
        rec.record(&change(&task, false), T0 + 1);
        task.cancel_requested = true;
        rec.record(&change(&task, false), T0 + 2);
        rec.record(&change(&task, false), T0 + 3);

        let Event::Entity(mut c) = at("trk-1", T0, 31.0) else {
            unreachable!()
        };
        c.entity.overrides = Some(Overrides {
            overrides: vec![Override {
                field_path: "mil_view.disposition".into(),
                provenance: Some(Provenance {
                    integration_name: "gw-1/cot".into(),
                    source_update_time: Some(Hlc {
                        physical_ms: 5,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
            }],
        });
        rec.record(&Event::Entity(c.clone()), T0 + 4);
        rec.record(&Event::Entity(c), T0 + 5);

        let actions: Vec<String> = rec
            .audit
            .rows
            .iter()
            .map(|(_, r)| match (&r[0], &r[1]) {
                (V::S(by), V::S(a)) => format!("{by} {a}"),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            actions,
            [
                "ops-1/browser order",
                "ops-1/browser stop",
                "gw-1/cot correct"
            ]
        );
        // The repeat with nothing changed, as a progress report would be, isn't a row.
        assert_eq!(rec.tasks.rows.len(), 3);

        // After a restart, learning of the same order again logs nothing new.
        rec.flush(T0 + 10).unwrap();
        let mut rec = Recorder::open(dir.path()).unwrap();
        rec.record(&change(&task, true), T0 + 20);
        assert!(rec.audit.rows.is_empty());
    }
}
