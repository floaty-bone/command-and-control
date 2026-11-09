//! Each asset's model refitted from its flights (ROUTE_PLANNING_PLAN step 2.3), on its home node.
//!
//! Every report an asset's workload publishes here is logged: when, its height, its airspeed, its climb, the day's
//! temperature off the standard where it reports one (`air.oat`), the share of fuel or charge it has left and the
//! stores it carries. A flight ends when it is refuelled or recharged (its share rises); time on the ground being
//! turned round isn't logged. The flight now is kept in `flights/<node>/<asset>/current.csv`, so a restart carries
//! it on, and each finished one beside it as `<n>-<ms>.csv`, the last [`KEPT`] of them.
//!
//! After each flight the asset's model is refitted (`c2_route::perf::fit`) off the async runtime, and the result is
//! the asset's `fit-<id>` entity, owned by `<node>/fits`: the figures in use, a large fit waiting for an operator's
//! Accept or Keep (the override `performance_fit.decision`), and how well the model agrees with the flight now.
//! Every node plans with it ([`model_for`]); the entity is the state, restored from the database like any other.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use c2_route::perf::burn::{Condition, Reported};
use c2_route::perf::{Library, Model, air, fit};

use crate::node::Node;
use crate::pb::{
    Aliases, ClientRole, Entity, FitProposal, FittedFigure, Ontology, PerformanceFit, PublishEntity, Template,
    client_message::Body as Request,
};

/// Finished flights kept for the refit, per asset.
pub const KEPT: usize = 20;
/// A flight shorter than this, or using less than [`MIN_USED`], isn't one: a refuel straight after a restart.
const MIN_FLIGHT_S: f64 = 180.0;
const MIN_USED: f64 = 0.01;
/// A rise in the share this big is a refuel or a recharge.
const REFUEL: f64 = 0.01;
/// How often the loop looks for flights ended and decisions made, and how often it says how the flight now agrees.
const EVERY_S: u64 = 5;
const AGREEMENT_EVERY_S: u64 = 30;

const HEADER: &str = "t_s,alt_m,temp_dev_k,airspeed_mps,vs_mps,share,stores";

pub fn entity_id(asset_id: &str) -> String {
    format!("fit-{asset_id}")
}

fn owner(node: &Node) -> String {
    format!("{}/fits", node.node_id)
}

struct Log {
    flight: Vec<Reported>,
    file: Option<BufWriter<File>>,
}

/// Every asset's flight now, and the flights that just ended.
#[derive(Default)]
pub struct Logs {
    /// Where flights are kept: `flights/<node>`. None keeps them in memory only, and only the one now.
    pub dir: Option<PathBuf>,
    by_asset: HashMap<String, Log>,
    /// Assets whose flight just ended, for the refit.
    ended: Vec<String>,
}

fn line(r: &Reported) -> String {
    format!(
        "{:.3},{:.1},{:.2},{:.2},{:.2},{:.6},{}",
        r.t_s, r.c.alt_m, r.c.temp_dev_k, r.c.airspeed_mps, r.c.vs_mps, r.share, r.stores
    )
}

fn parse(l: &str) -> Option<Reported> {
    let f: Vec<f64> = l.split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let [t_s, alt_m, temp_dev_k, airspeed_mps, vs_mps, share, stores] = f[..] else { return None };
    Some(Reported { t_s, c: Condition { alt_m, temp_dev_k, airspeed_mps, vs_mps }, share, stores: stores as u32 })
}

/// A flight's reports from its file; a line cut short at a crash is skipped.
pub fn read(path: &Path) -> Vec<Reported> {
    let Ok(f) = File::open(path) else { return Vec::new() };
    BufReader::new(f).lines().map_while(Result::ok).skip(1).filter_map(|l| parse(&l)).collect()
}

/// The finished flights in an asset's folder, oldest first, with each one's number.
fn finished(dir: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(u32, PathBuf)> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter_map(|p| {
            let stem = p.file_stem()?.to_str()?;
            let n = stem.split('-').next()?.parse().ok()?;
            (p.extension()? == "csv").then_some((n, p))
        })
        .collect();
    out.sort();
    out
}

/// What it reported, as the refit reads it; `None` for one with no model, or one on the ground being turned round.
fn reported(lib: &Library, e: &Entity, last: Option<&Reported>) -> Option<Reported> {
    let m = crate::perf::model_of(lib, e)?;
    let t_ms = e.provenance.as_ref()?.source_update_time.as_ref()?.physical_ms;
    let t_s = t_ms as f64 / 1000.0;
    let rearming = e
        .supplies
        .as_ref()
        .and_then(|s| s.rearm_until.as_ref())
        .is_some_and(|r| (r.seconds as f64 + r.nanos as f64 / 1e9) > t_s);
    if rearming {
        return None;
    }
    let loc = e.location.as_ref()?;
    // The atmosphere is read above sea level: the position is HAE.
    let alt_m = crate::heights::msl(loc.position.as_ref()?);
    let share = e.power_state.as_ref()?.percent_remaining / 100.0;
    let tel = e.telemetry.as_ref();
    let vs_mps = match tel.and_then(|t| t.attitude.as_ref()) {
        Some(a) => a.vertical_speed_mps,
        None => last.filter(|l| t_s > l.t_s).map_or(0.0, |l| (alt_m - l.c.alt_m) / (t_s - l.t_s)),
    };
    let temp_dev_k = tel
        .and_then(|t| t.readings.iter().find(|r| r.id == "air.oat"))
        .map_or(0.0, |r| r.value + 273.15 - air::isa_temp_k(alt_m));
    let stores = if m.store.is_some() { crate::perf::stores(e) } else { 0 };
    // The airspeed it reports flying at; until a vehicle reports its true airspeed, its speed.
    let airspeed_mps = loc.speed_mps.max(0.0);
    Some(Reported { t_s, c: Condition { alt_m, temp_dev_k, airspeed_mps, vs_mps }, share, stores })
}

impl Logs {
    fn asset_dir(&self, asset: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(asset))
    }

    fn log(&mut self, asset: &str) -> &mut Log {
        if !self.by_asset.contains_key(asset) {
            // A flight a restart cut short carries on.
            let dir = self.asset_dir(asset);
            let current = dir.as_ref().map(|d| d.join("current.csv"));
            let flight = current.as_deref().map(read).unwrap_or_default();
            let file = dir.and_then(|d| {
                fs::create_dir_all(&d).ok()?;
                let path = d.join("current.csv");
                let fresh = !path.exists();
                let f = OpenOptions::new().create(true).append(true).open(&path).ok()?;
                let mut w = BufWriter::new(f);
                if fresh {
                    writeln!(w, "{HEADER}").ok()?;
                }
                Some(w)
            });
            self.by_asset.insert(asset.to_string(), Log { flight, file });
        }
        self.by_asset.get_mut(asset).expect("inserted above")
    }

    /// One report from an asset this node is home to.
    pub fn observe(&mut self, lib: &Library, e: &Entity) {
        let id = e.entity_id.clone();
        let last = self.by_asset.get(&id).and_then(|l| l.flight.last().copied());
        let Some(r) = reported(lib, e, last.as_ref()) else { return };
        let log = self.log(&id);
        if let Some(last) = log.flight.last().copied() {
            if r.t_s <= last.t_s {
                return;
            }
            if r.share > last.share + REFUEL {
                self.end(&id);
            }
        }
        let log = self.log(&id);
        log.flight.push(r);
        if let Some(w) = log.file.as_mut() {
            let _ = writeln!(w, "{}", line(&r));
            let _ = w.flush();
        }
    }

    /// The flight now ends: kept if it was one, and marked for the refit.
    fn end(&mut self, asset: &str) {
        let Some(mut log) = self.by_asset.remove(asset) else { return };
        drop(log.file.take());
        let f = &log.flight;
        let long = f.len() >= 2 && f[f.len() - 1].t_s - f[0].t_s >= MIN_FLIGHT_S;
        let used = f.iter().map(|r| r.share).fold(f64::MIN, f64::max) - f.last().map_or(0.0, |r| r.share);
        let Some(dir) = self.asset_dir(asset) else {
            return;
        };
        let current = dir.join("current.csv");
        if long && used >= MIN_USED {
            let n = finished(&dir).last().map_or(1, |(n, _)| n + 1);
            let started_ms = (f[0].t_s * 1000.0) as i64;
            let _ = fs::rename(&current, dir.join(format!("{n:06}-{started_ms}.csv")));
            let all = finished(&dir);
            for (_, p) in all.iter().take(all.len().saturating_sub(KEPT)) {
                let _ = fs::remove_file(p);
            }
            self.ended.push(asset.to_string());
            tracing::info!(asset, flight = n, minutes = ((f[f.len() - 1].t_s - f[0].t_s) / 60.0).round(), "flight logged");
        } else {
            let _ = fs::remove_file(&current);
        }
    }

    /// The flight now of an asset, so far.
    pub fn now(&self, asset: &str) -> &[Reported] {
        self.by_asset.get(asset).map_or(&[], |l| &l.flight)
    }
}

/// The asset's fit, as this node holds it.
pub fn of(store: &crate::store::Store, asset_id: &str) -> Option<PerformanceFit> {
    store.get(&entity_id(asset_id))?.performance_fit
}

/// The model an asset flies with: its vehicle's, with what its flights fitted.
pub fn model_for(lib: &Library, fit: Option<&PerformanceFit>, e: &Entity) -> Option<Model> {
    let base = crate::perf::model_of(lib, e)?;
    let Some(fit) = fit else { return Some(base.clone()) };
    match model_for_fit(base, fit) {
        Some(m) => Some(m),
        None => {
            tracing::warn!(asset = %e.entity_id, "the fit doesn't apply to its vehicle; its own model stands");
            Some(base.clone())
        }
    }
}

fn figures(values: &BTreeMap<String, f64>, against: &Model) -> Vec<FittedFigure> {
    values
        .iter()
        .map(|(k, v)| FittedFigure { key: k.clone(), value: *v, was: fit::value(against, k).unwrap_or(*v) })
        .collect()
}

/// A figure's change in a line: "factor 1.06", "CD0 +15%".
fn change_text(f: &[FittedFigure]) -> String {
    f.iter()
        .filter(|x| (x.value - x.was).abs() > 1e-9 * x.was.abs().max(1.0))
        .map(|x| {
            let name = x.key.rsplit('.').next().unwrap_or(&x.key);
            match x.key.as_str() {
                fit::FACTOR => format!("factor {:.3}", x.value),
                _ => format!("{name} {:+.0}%", (x.value / x.was - 1.0) * 100.0),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What one refit makes of the asset's fit.
pub fn apply_refit(mut f: PerformanceFit, base: &Model, current: &Model, r: &fit::Refit, now_ms: i64) -> PerformanceFit {
    f.fitted_time = Some(crate::tasks::timestamp(now_ms));
    let s = |n: u32| if n == 1 { "" } else { "s" };
    if let Some(why) = &r.kept {
        f.note = format!("{why}; the model in use stands");
        return f;
    }
    if !r.large.is_empty() {
        let proposed = figures(&r.values, current);
        f.note = format!("Waiting for an operator: {}", change_text(&proposed));
        f.pending = Some(FitProposal {
            id: now_ms.to_string(),
            figures: proposed,
            flights: r.flights,
            rms_before: r.rms_before,
            rms_after: r.rms_after,
        });
        return f;
    }
    let taken = figures(&r.values, base);
    f.note = format!(
        "{} from {} flight{}: {:.1}% off on held-out legs, was {:.1}%",
        capital(&change_text(&figures(&r.values, current)).replace(", ", "; ")).if_empty("No change"),
        r.flights,
        s(r.flights),
        r.rms_after * 100.0,
        r.rms_before * 100.0
    );
    f.figures = taken;
    f.flights = r.flights;
    f.pending = None;
    f
}

trait IfEmpty {
    fn if_empty(self, or: &str) -> String;
}

impl IfEmpty for String {
    fn if_empty(self, or: &str) -> String {
        if self.is_empty() { or.to_string() } else { self }
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// An operator's answer to a waiting fit, if one has been given to this one.
fn decided(f: &PerformanceFit) -> Option<bool> {
    let p = f.pending.as_ref()?;
    match f.decision.split_once(':') {
        Some(("accept", id)) if id == p.id => Some(true),
        Some(("keep", id)) if id == p.id => Some(false),
        _ => None,
    }
}

pub fn decide(mut f: PerformanceFit, accept: bool) -> PerformanceFit {
    let Some(p) = f.pending.take() else { return f };
    if accept {
        // In use, measured against the vehicle's own figures as every fit in use is.
        let was: BTreeMap<String, f64> = f.figures.iter().map(|x| (x.key.clone(), x.was)).collect();
        f.note = format!("Accepted: {}", change_text(&p.figures));
        f.figures = p
            .figures
            .into_iter()
            .map(|x| FittedFigure { was: was.get(&x.key).copied().unwrap_or(x.was), ..x })
            .collect();
        f.flights = p.flights;
    } else {
        f.note = format!("Kept the model in use; not {}", change_text(&p.figures));
    }
    f
}

async fn publish(node: &Node, f: PerformanceFit, name: &str) {
    let entity = Entity {
        entity_id: entity_id(&f.asset_id),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology { template: Template::Fit as i32, ..Default::default() }),
        aliases: Some(Aliases { name: format!("{name} fit"), ..Default::default() }),
        performance_fit: Some(f),
        ..Default::default()
    };
    if let Err(why) = node
        .apply_here(ClientRole::Workload, &owner(node), Request::PublishEntity(PublishEntity { entity: Some(entity) }))
        .await
    {
        tracing::warn!(why, "the fit wasn't taken");
    }
}

/// Runs for as long as the node does.
pub async fn run(node: Arc<Node>) {
    let mut since_agreement = AGREEMENT_EVERY_S;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(EVERY_S)).await;
        since_agreement += EVERY_S;
        let agree = since_agreement >= AGREEMENT_EVERY_S;
        if agree {
            since_agreement = 0;
        }
        pass(&node, agree).await;
    }
}

/// One asset's work this pass.
struct Work {
    asset: Entity,
    base: Model,
    current: Model,
    fit: PerformanceFit,
    /// Its flights to refit on, when one just ended.
    refit: Option<(Vec<PathBuf>, u32)>,
    decision: Option<bool>,
    flight: Vec<Reported>,
}

async fn pass(node: &Arc<Node>, agree: bool) {
    let work: Vec<Work> = {
        let mut st = node.state.lock().await;
        let ended: Vec<String> = std::mem::take(&mut st.fits.ended);
        let dir = st.fits.dir.clone();
        let assets: Vec<Entity> = st
            .store
            .all_published()
            .filter(|(owner, e)| {
                crate::node::node_of(owner) == node.node_id
                    && e.ontology.as_ref().is_some_and(|o| o.template == Template::Asset as i32)
            })
            .map(|(_, e)| e.clone())
            .collect();
        assets
            .into_iter()
            .filter_map(|asset| {
                let id = asset.entity_id.clone();
                let base = crate::perf::model_of(&st.vehicles, &asset)?.clone();
                let held = of(&st.store, &id);
                let decision = held.as_ref().and_then(decided);
                let refit = ended.contains(&id).then(|| {
                    let all = dir.as_ref().map(|d| finished(&d.join(&id))).unwrap_or_default();
                    let count = all.last().map_or(0, |(n, _)| *n);
                    (all.into_iter().map(|(_, p)| p).collect::<Vec<_>>(), count)
                });
                let flight = st.fits.now(&id).to_vec();
                if refit.is_none() && decision.is_none() && !(agree && flight.len() > 1) {
                    return None;
                }
                let current = model_for(&st.vehicles, held.as_ref(), &asset)?;
                let fit = held.unwrap_or_else(|| PerformanceFit {
                    asset_id: id.clone(),
                    vehicle: base.vehicle().to_string(),
                    note: "Not yet fitted".into(),
                    ..Default::default()
                });
                Some(Work { asset, base, current, fit, refit, decision, flight })
            })
            .collect()
    };
    for w in work {
        let name = w.asset.aliases.as_ref().map_or(w.asset.entity_id.clone(), |a| a.name.clone());
        let done = tokio::task::spawn_blocking(move || {
            let mut f = w.fit;
            if let Some(accept) = w.decision {
                f = decide(f, accept);
            }
            if let Some((paths, count)) = &w.refit {
                let flights: Vec<Vec<Reported>> = paths.iter().map(|p| read(p)).filter(|f| f.len() > 1).collect();
                let r = fit::refit(&w.current, &flights, *count);
                tracing::info!(asset = %f.asset_id, flights = count, kept = ?r.kept, large = r.large.len(), values = ?r.values, "refit");
                f = apply_refit(f, &w.base, &w.current, &r, Node::now_ms());
            }
            // How the flight now agrees with the model in use, after any change above.
            let m = model_for_fit(&w.base, &f).unwrap_or(w.current);
            let (used, predicted, secs) = fit::agreement(&m, &w.flight);
            f.flight_used = used;
            f.flight_predicted = predicted;
            f.flight_seconds = secs;
            f
        })
        .await;
        if let Ok(f) = done {
            publish(node, f, &name).await;
        }
    }
}

/// The vehicle's model with a fit's figures.
fn model_for_fit(base: &Model, f: &PerformanceFit) -> Option<Model> {
    if f.figures.is_empty() {
        return Some(base.clone());
    }
    let values: BTreeMap<String, f64> = f.figures.iter().map(|x| (x.key.clone(), x.value)).collect();
    fit::with_values(base, &values, f.flights).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Hlc, Location, Ontology, PowerState, Position, Provenance};

    fn report(id: &str, t_ms: u64, alt: f64, speed: f64, percent: f64) -> Entity {
        Entity {
            entity_id: id.into(),
            ontology: Some(Ontology { template: Template::Asset as i32, specific_type: "quadcopter".into(), ..Default::default() }),
            provenance: Some(Provenance { source_update_time: Some(Hlc { physical_ms: t_ms, ..Default::default() }), ..Default::default() }),
            location: Some(Location { position: Some(Position { alt_hae_m: alt, ..Default::default() }), speed_mps: speed, ..Default::default() }),
            power_state: Some(PowerState { percent_remaining: percent, ..Default::default() }),
            ..Default::default()
        }
    }

    #[test]
    fn a_refuel_ends_a_flight_and_it_is_kept() {
        let dir = std::env::temp_dir().join(format!("c2-fits-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let lib = Library::builtin();
        let mut logs = Logs { dir: Some(dir.clone()), ..Default::default() };
        // Ten minutes at 12 m/s, using a share a minute, then refilled.
        for s in 0..=600u64 {
            logs.observe(&lib, &report("q8", 1_000_000 + s * 1000, 500.0, 12.0, 90.0 - s as f64 / 60.0));
        }
        assert_eq!(logs.now("q8").len(), 601);
        drop(logs);
        // Logged again after a restart: the flight now carries on from its file.
        let mut again = Logs { dir: Some(dir.clone()), ..Default::default() };
        again.observe(&lib, &report("q8", 1_000_000 + 601_000, 500.0, 12.0, 80.0));
        assert_eq!(again.now("q8").len(), 602);
        again.observe(&lib, &report("q8", 1_000_000 + 602_000, 500.0, 0.0, 100.0));
        assert_eq!(again.ended, vec!["q8".to_string()]);
        let kept = finished(&dir.join("q8"));
        assert_eq!(kept.len(), 1);
        assert_eq!(read(&kept[0].1).len(), 602);
        // The new flight starts with the refuelled report.
        assert_eq!(again.now("q8").len(), 1);
        // A ground robot has no model and isn't logged.
        let mut robot = report("g4", 1_000_000, 0.0, 3.0, 80.0);
        robot.ontology.as_mut().unwrap().specific_type = "ground-robot".into();
        again.observe(&lib, &robot);
        assert!(again.now("g4").is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_large_fit_waits_and_the_operator_decides() {
        let base = Model::builtin("helicopter").unwrap();
        let r = fit::Refit {
            values: [(fit::FACTOR.to_string(), 1.45)].into(),
            flights: 1,
            segments: 40,
            rms_before: 0.3,
            rms_after: 0.01,
            large: vec![(fit::FACTOR.to_string(), 1.0, 1.45)],
            kept: None,
        };
        let f = apply_refit(PerformanceFit { asset_id: "h7".into(), ..Default::default() }, &base, &base, &r, 42);
        let p = f.pending.clone().unwrap();
        assert!(f.figures.is_empty() && p.id == "42" && f.note.starts_with("Waiting"), "{f:?}");
        // An answer to another proposal does nothing.
        assert_eq!(decided(&PerformanceFit { decision: "accept:41".into(), ..f.clone() }), None);
        let yes = PerformanceFit { decision: "accept:42".into(), ..f.clone() };
        assert_eq!(decided(&yes), Some(true));
        let taken = decide(yes, true);
        assert!(taken.pending.is_none() && taken.figures[0].value == 1.45 && taken.flights == 1, "{taken:?}");
        let kept = decide(PerformanceFit { decision: "keep:42".into(), ..f }, false);
        assert!(kept.pending.is_none() && kept.figures.is_empty() && kept.note.starts_with("Kept"), "{kept:?}");
        // A small one is taken at once, and the model flies with it.
        let small = fit::Refit { values: [(fit::FACTOR.to_string(), 1.06)].into(), large: vec![], ..r };
        let f = apply_refit(PerformanceFit::default(), &base, &base, &small, 43);
        assert!(f.pending.is_none() && f.figures[0].value == 1.06 && f.note.starts_with("Factor 1.060"), "{f:?}");
        let m = model_for_fit(&base, &f).unwrap();
        assert_eq!(m.figures.source_line(), "Fitted · 1 flight");
    }
}
