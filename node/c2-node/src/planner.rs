//! The route planner in its own process (PLANNER_PROCESS_PLAN.md). Every route search (`plans::plan_for`,
//! `plans::sweep`) runs in a `c2-node planner` process the node starts from its own executable, supervises and starts
//! again: a search that runs out of memory, overflows its stack or aborts takes down the planner, never the node.
//!
//! The planner runs the same functions as the node, on a node of its own in memory, given what a plan reads of the
//! node's state with each job (`PlanJob`), and reading terrain, weather and edition sheets from the node's database
//! through a read-only connection. Jobs and answers are length-prefixed protobuf over the child's stdin and stdout;
//! its log goes to its stderr, the node's.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use prost::Message;
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};

use crate::node::Node;
use crate::pb::{OwnedEntity, PlanDone, PlanJob, plan_done, plan_job};

/// How the node plans, set at its start.
pub struct Config {
    /// The node's own executable, started as `planner`.
    pub exe: PathBuf,
    /// The node's database, which the planner reads objects from.
    pub db: PathBuf,
    pub vehicles: Option<PathBuf>,
    pub node_id: String,
    /// The planner's memory limit, MB; 0 none.
    pub memory_mb: u64,
}

static CONFIG: OnceLock<Config> = OnceLock::new();
/// Set in the planner process itself: it plans in place, never asking another.
static IS_PLANNER: AtomicBool = AtomicBool::new(false);
static SAID_INLINE: AtomicBool = AtomicBool::new(false);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The planner's memory limit when none is set: half the machine's memory, so a search can use what the hardware
/// has while the node and the rest of the machine keep the other half. 4 GB where it can't be read.
pub fn half_the_machine_mb() -> u64 {
    machine_mb().map_or(4096, |mb| mb / 2)
}

/// The machine's physical memory, MB.
#[cfg(windows)]
pub fn machine_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a plain Win32 call filling a struct we own, its length set as it asks.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut m) != 0).then(|| m.ullTotalPhys / (1024 * 1024))
    }
}

#[cfg(unix)]
pub fn machine_mb() -> Option<u64> {
    // SAFETY: sysconf reads a system value.
    let (pages, size) = unsafe { (libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE)) };
    (pages > 0 && size > 0).then(|| pages as u64 * size as u64 / (1024 * 1024))
}

#[cfg(not(any(windows, unix)))]
pub fn machine_mb() -> Option<u64> {
    None
}

/// The node plans in a planner process from now on (`--planner process`, the default).
pub fn configure(c: Config) {
    let _ = CONFIG.set(c);
}

/// Whether a search goes to the planner process: one is configured, and this isn't it.
pub fn delegates() -> bool {
    CONFIG.get().is_some() && !IS_PLANNER.load(Ordering::Relaxed)
}

/// What a job's deadline is: its search budget and a minute for gathering what it reads and its stored routes.
pub fn deadline(budget_ms: f64, searches: usize) -> Duration {
    Duration::from_millis((budget_ms.max(1_000.0) * searches.max(1) as f64) as u64) + Duration::from_secs(60)
}

/// An order's route (`plans::plan_for`) from the planner process; None where it couldn't be asked (the node then
/// plans in place).
pub async fn plan_for(node: &Node, c: &crate::pb::CreateTask, own: bool, quick: bool, budget_ms: f64) -> Option<Option<Result<crate::pb::Route, String>>> {
    let job = PlanJob { job: Some(plan_job::Job::Order(c.clone())), own, quick, ..Default::default() };
    match ask(node, job, deadline(budget_ms, 1)).await? {
        Ok(PlanDone { result: Some(plan_done::Result::Route(r)), .. }) => Some(Some(Ok(r))),
        Ok(PlanDone { result: Some(plan_done::Result::Error(why)), .. }) => Some(Some(Err(why))),
        Ok(_) => Some(None),
        Err(why) => Some(Some(Err(why))),
    }
}

/// A sweep (`plans::sweep`) from the planner process; None where it couldn't be asked.
pub async fn sweep(node: &Node, q: &crate::pb::PlanSweep, budget_ms: f64, searches: usize) -> Option<Result<crate::pb::Sweep, String>> {
    let job = PlanJob { job: Some(plan_job::Job::Sweep(q.clone())), ..Default::default() };
    match ask(node, job, deadline(budget_ms, searches)).await? {
        Ok(PlanDone { result: Some(plan_done::Result::Sweep(s)), .. }) => Some(Ok(s)),
        Ok(PlanDone { result: Some(plan_done::Result::Error(why)), .. }) => Some(Err(why)),
        Ok(_) => Some(Err("Nothing to sweep".into())),
        Err(why) => Some(Err(why)),
    }
}

/// The running planner process, with its pipes.
struct Running {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    /// Its memory limit and priority, held for as long as it runs (Windows).
    #[cfg(windows)]
    _job: Option<JobHandle>,
}

fn running() -> &'static tokio::sync::Mutex<Option<Running>> {
    static R: OnceLock<tokio::sync::Mutex<Option<Running>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// Sends a job with what a plan reads of the node's state, and waits for its answer until `deadline`. Ok(answer), or
/// Err(why the planner gave none: it stopped or overran, and was killed). None where no planner could be started.
async fn ask(node: &Node, mut job: PlanJob, deadline: Duration) -> Option<Result<PlanDone, String>> {
    let config = CONFIG.get()?;
    fill(node, &mut job).await;
    job.id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let mut held = running().lock().await;
    if held.is_none() {
        match start(config) {
            Ok(r) => *held = Some(r),
            Err(why) => {
                if !SAID_INLINE.swap(true, Ordering::Relaxed) {
                    tracing::error!(why, "the planner process won't start: planning in the node's own process");
                }
                return None;
            }
        }
    }
    let r = held.as_mut().expect("a planner running");
    let began = std::time::Instant::now();
    let answered = tokio::time::timeout(deadline, async {
        write_frame(&mut r.stdin, &job.encode_to_vec()).await?;
        read_frame(&mut r.stdout).await
    })
    .await;
    let why = match answered {
        Ok(Ok(bytes)) => match PlanDone::decode(&bytes[..]) {
            Ok(done) if done.id == job.id => return Some(Ok(done)),
            Ok(_) => "The planner answered another job; restarted".to_string(),
            Err(_) => "The planner's answer was garbled; restarted".to_string(),
        },
        // Its pipe closed: it died (out of memory, a stack overflow, an abort).
        Ok(Err(_)) => "The planner stopped (it ran out of memory or crashed); restarted".to_string(),
        Err(_) => format!("The planner took over {}; stopped and restarted", minutes(deadline)),
    };
    let mut gone = held.take().expect("a planner running");
    let _ = gone.child.start_kill();
    let code = gone.child.wait().await.ok().and_then(|s| s.code());
    tracing::warn!(why, code, secs = began.elapsed().as_secs(), "a route search failed in the planner process");
    Some(Err(why))
}

fn minutes(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 60 { format!("{} min {} s", s / 60, s % 60) } else { format!("{s} s") }
}

/// What a plan reads of the node's state, copied into the job.
async fn fill(node: &Node, job: &mut PlanJob) {
    {
        let st = node.state.lock().await;
        job.entities = st
            .store
            .all_published()
            .filter_map(|(owner, e)| Some(OwnedEntity { owner: owner.to_string(), entity: Some(st.store.get(&e.entity_id)?) }))
            .collect();
        job.zones = st.zones.all().cloned().collect();
        job.presets = st.presets.all().cloned().collect();
        job.tasks = st.tasks.all();
    }
    job.in_force = node.in_force.lock().expect("in force").clone().into_iter().collect();
}

/// Starts `c2-node planner`, its memory limited and its priority below the node's.
fn start(c: &Config) -> Result<Running, String> {
    let mut cmd = tokio::process::Command::new(&c.exe);
    cmd.arg("planner").arg("--db").arg(&c.db).arg("--node-id").arg(&c.node_id);
    if let Some(v) = &c.vehicles {
        cmd.arg("--vehicles").arg(v);
    }
    cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::inherit()).kill_on_drop(true);
    #[cfg(unix)]
    {
        let bytes = c.memory_mb * 1024 * 1024;
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            cmd.pre_exec(move || {
                if bytes > 0 {
                    let lim = libc::rlimit { rlim_cur: bytes as libc::rlim_t, rlim_max: bytes as libc::rlim_t };
                    libc::setrlimit(libc::RLIMIT_AS, &lim);
                }
                libc::nice(10);
                Ok(())
            });
        }
    }
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", c.exe.display()))?;
    #[cfg(windows)]
    let job = child.raw_handle().and_then(|h| limit(h, c.memory_mb));
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = BufReader::new(child.stdout.take().ok_or("no stdout")?);
    tracing::info!(pid = child.id(), memory_mb = c.memory_mb, "planner process started");
    Ok(Running {
        child,
        stdin,
        stdout,
        #[cfg(windows)]
        _job: job,
    })
}

/// A Job Object holding the planner, closed (and the planner with it) when dropped.
#[cfg(windows)]
struct JobHandle(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: a kernel handle, used only to close it.
#[cfg(windows)]
unsafe impl Send for JobHandle {}

#[cfg(windows)]
impl Drop for JobHandle {
    fn drop(&mut self) {
        // SAFETY: a handle this module created and owns.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// Puts the planner in a Job Object limiting its memory (killed with the node), and lowers its priority.
#[cfg(windows)]
fn limit(process: std::os::windows::io::RawHandle, memory_mb: u64) -> Option<JobHandle> {
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, SetPriorityClass};
    // SAFETY: plain Win32 calls on a handle we own and a process handle tokio holds for the child's life.
    unsafe {
        SetPriorityClass(process as _, BELOW_NORMAL_PRIORITY_CLASS);
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if memory_mb > 0 {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            info.ProcessMemoryLimit = (memory_mb * 1024 * 1024) as usize;
        }
        let set = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if set == 0 || AssignProcessToJobObject(job, process as _) == 0 {
            tracing::warn!("the planner's memory limit couldn't be set");
        }
        Some(JobHandle(job))
    }
}

async fn write_frame(w: &mut (impl AsyncWriteExt + Unpin), bytes: &[u8]) -> std::io::Result<()> {
    w.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
    w.write_all(bytes).await?;
    w.flush().await
}

async fn read_frame(r: &mut (impl AsyncReadExt + Unpin)) -> std::io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await?;
    let mut buf = vec![0u8; u32::from_be_bytes(len) as usize];
    r.read_exact(&mut buf).await?;
    Ok(buf)
}

/// The planner process (`c2-node planner`): reads jobs from stdin, plans each on its own node, answers on stdout.
pub async fn serve(db: PathBuf, vehicles: Option<PathBuf>, node_id: String) -> std::io::Result<()> {
    IS_PLANNER.store(true, Ordering::Relaxed);
    let node = Node::new(node_id);
    let read = crate::db::Db::open_read_only(&db).map_err(std::io::Error::other)?;
    let _ = node.objects_from.set(std::sync::Mutex::new(read));
    if let Some(dir) = &vehicles {
        let lib = c2_route::perf::Library::load(dir);
        let tables_dir = db.parent().map(|p| p.join("tables"));
        let mut tables = std::collections::BTreeMap::new();
        for (id, m) in &lib.models {
            let (m, dir) = (m.clone(), tables_dir.clone());
            if let Ok(t) = tokio::task::spawn_blocking(move || c2_route::perf::tables::Tables::load_or_build(&m, dir.as_deref())).await {
                tables.insert(id.clone(), std::sync::Arc::new(t));
            }
        }
        let mut st = node.state.lock().await;
        st.vehicles = lib;
        st.tables = tables;
    }
    tracing::info!("planner process ready");
    let mut stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    loop {
        let bytes = match read_frame(&mut stdin).await {
            Ok(b) => b,
            // The node closed the pipe: it stopped, or stopped its planner.
            Err(_) => return Ok(()),
        };
        let job = PlanJob::decode(&bytes[..]).map_err(std::io::Error::other)?;
        let done = run(&node, job).await;
        write_frame(&mut stdout, &done.encode_to_vec()).await?;
    }
}

/// One job, on the planner's node: its state set from the job, then planned as the node would.
async fn run(node: &Node, job: PlanJob) -> PlanDone {
    {
        let mut st = node.state.lock().await;
        st.store = crate::store::Store::new();
        for oe in job.entities {
            if let Some(e) = oe.entity {
                st.store.set_derived(&oe.owner, e);
            }
        }
        st.zones = crate::zones::Zones::restore(job.zones);
        st.presets = crate::presets::Presets::restore(job.presets);
        st.tasks = crate::tasks::Tasks::restore(job.tasks, 0);
    }
    *node.in_force.lock().expect("in force") = job.in_force.into_iter().collect();
    let result = match job.job {
        Some(plan_job::Job::Order(c)) => match crate::plans::plan_for(node, &c, job.own, job.quick).await {
            Some(Ok(r)) => plan_done::Result::Route(r),
            Some(Err(why)) => plan_done::Result::Error(why),
            None => plan_done::Result::None(true),
        },
        Some(plan_job::Job::Sweep(q)) => match crate::plans::sweep(node, q).await {
            Ok(s) => plan_done::Result::Sweep(s),
            Err(why) => plan_done::Result::Error(why),
        },
        None => plan_done::Result::Error("an empty job".into()),
    };
    PlanDone { id: job.id, result: Some(result) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memory_limit_is_half_the_machine() {
        let mb = half_the_machine_mb();
        // Every machine this runs on has between 1 GB and 4 TB.
        assert!((512..=2 * 1024 * 1024).contains(&mb), "{mb} MB");
    }

    #[test]
    fn a_deadline_is_the_budget_and_a_minute() {
        assert_eq!(deadline(120_000.0, 1), Duration::from_secs(180));
        assert_eq!(deadline(10_000.0, 9), Duration::from_secs(150));
        // No budget said: a second, not none.
        assert_eq!(deadline(0.0, 1), Duration::from_secs(61));
    }

    #[tokio::test]
    async fn a_job_crosses_the_pipe_whole() {
        let job = PlanJob {
            id: 7,
            job: Some(plan_job::Job::Order(crate::pb::CreateTask { assignee_id: "a1".into(), ..Default::default() })),
            own: true,
            entities: vec![OwnedEntity { owner: "ops-1/sim".into(), entity: Some(crate::pb::Entity { entity_id: "a1".into(), ..Default::default() }) }],
            ..Default::default()
        };
        let (mut a, mut b) = tokio::io::duplex(1 << 16);
        write_frame(&mut a, &job.encode_to_vec()).await.unwrap();
        let back = PlanJob::decode(&read_frame(&mut b).await.unwrap()[..]).unwrap();
        assert_eq!(back, job);
    }
}
