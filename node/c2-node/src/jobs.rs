//! Jobs (NODE_AGENT_PLAN step 4): an order for an asset's own agent, carrying what is wanted and the limits it is
//! carried out within. The agent gives the orders, each a child of the job; the node holds every child to the
//! job's limits, whatever the agent asks, as the agent program does first.

use crate::capable;
use crate::pb::{Entity, Job, Task, TaskSpec, task_spec};
use crate::rules;
use crate::team_orders;

/// The job an order is, if it is one.
pub fn of_spec(spec: &TaskSpec) -> Option<&Job> {
    match spec.spec.as_ref()? {
        task_spec::Spec::Job(j) => Some(j),
        _ => None,
    }
}

/// The job a task is, if it is one.
pub fn of(t: &Task) -> Option<&Job> {
    of_spec(t.spec.as_ref()?)
}

pub fn is_job(t: &Task) -> bool {
    of(t).is_some()
}

/// What an asset's agent says when its model has stopped answering (NODE_AGENT_PLAN step 5): its node raises it
/// as a problem on the asset until the agent says anything else.
pub const MODEL_DOWN: &str = "My model is not answering";

/// How long a team's job waits for its lead, unheard or without its agent, before the next in its succession takes
/// over (NODE_AGENT_PLAN step 6, decided with the user).
pub const LEAD_LOST_MS: i64 = 30_000;

/// Whether a task is a team's job: one lead's stint at it, under the team's job id (NODE_AGENT_PLAN step 6).
pub fn is_team_job(t: &Task) -> bool {
    !t.team_id.is_empty() && of(t).is_some_and(|j| !j.succession.is_empty())
}

/// A Hold: the one change an agent may always make for its job's asset, whatever the count, so that cut off or
/// unable to think it can stop where it is (NODE_AGENT_PLAN step 5).
pub fn is_hold(spec: &TaskSpec) -> bool {
    matches!(spec.spec, Some(task_spec::Spec::Hold(_)))
}

/// Why an order can't be given under `job`, if it can't: for an asset the job doesn't name, past its count or
/// its time, or aimed outside its area. `given` is how many orders the job has given, its holds left out; `area`
/// its zone and `aimed` the track or zone the order names, as the node holds them. A Hold isn't counted.
pub fn check(
    job: &Job,
    given: u32,
    assignee: &str,
    spec: &TaskSpec,
    area: Option<&Entity>,
    aimed: Option<&Entity>,
    now_ms: i64,
) -> Result<(), String> {
    if of_spec(spec).is_some() {
        return Err("A job's orders can't be jobs".into());
    }
    if team_orders::type_of(spec) == crate::pb::TaskType::Engage {
        return Err("Engage is the operator's alone".into());
    }
    if !job.asset_ids.iter().any(|a| a == assignee) {
        return Err("Not an asset the job may order".into());
    }
    if job.max_orders > 0 && given >= job.max_orders && !is_hold(spec) {
        return Err(format!("The job's {} orders are given", job.max_orders));
    }
    if job.until_ms > 0 && now_ms >= job.until_ms {
        return Err("The job's time is up".into());
    }
    if let Some(shape) = area.and_then(|z| z.geo_shape.as_ref()) {
        let at = team_orders::point_of(spec)
            .map(|p| (p.lat_deg, p.lon_deg))
            .or_else(|| aimed.and_then(capable::position));
        if let Some((lat, lon)) = at
            && !rules::contains(shape, lat, lon)
        {
            return Err("Outside the job's area".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Circle, GeoShape, Hold, LatLon, MoveTo, geo_shape};

    fn spec(s: task_spec::Spec) -> TaskSpec {
        TaskSpec { spec: Some(s) }
    }

    fn job() -> Job {
        Job {
            intent: "watch AO".into(),
            asset_ids: vec!["h7".into()],
            max_orders: 2,
            until_ms: 1_000,
            ..Default::default()
        }
    }

    fn zone() -> Entity {
        Entity {
            geo_shape: Some(GeoShape {
                shape: Some(geo_shape::Shape::Circle(Circle {
                    center: Some(LatLon {
                        lat_deg: 31.0,
                        lon_deg: -7.9,
                    }),
                    radius_m: 1_000.0,
                })),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_jobs_orders_stay_within_its_limits() {
        let hold = spec(task_spec::Spec::Hold(Hold {}));
        let j = job();
        assert_eq!(check(&j, 0, "h7", &hold, None, None, 0), Ok(()));
        assert_eq!(
            check(&j, 0, "a1", &hold, None, None, 0).unwrap_err(),
            "Not an asset the job may order"
        );
        let rtb = spec(task_spec::Spec::ReturnToBase(Default::default()));
        assert_eq!(
            check(&j, 2, "h7", &rtb, None, None, 0).unwrap_err(),
            "The job's 2 orders are given"
        );
        assert_eq!(
            check(&j, 0, "h7", &hold, None, None, 1_000).unwrap_err(),
            "The job's time is up"
        );
        let to = |lat: f64| {
            spec(task_spec::Spec::MoveTo(MoveTo {
                point: Some(LatLon {
                    lat_deg: lat,
                    lon_deg: -7.9,
                }),
            }))
        };
        let area = zone();
        assert_eq!(
            check(&j, 0, "h7", &to(31.001), Some(&area), None, 0),
            Ok(())
        );
        assert_eq!(
            check(&j, 0, "h7", &to(31.1), Some(&area), None, 0).unwrap_err(),
            "Outside the job's area"
        );
        assert_eq!(check(&j, 2, "h7", &hold, None, None, 0), Ok(()));
        let nested = spec(task_spec::Spec::Job(job()));
        assert!(check(&j, 0, "h7", &nested, None, None, 0).is_err());
    }
}
