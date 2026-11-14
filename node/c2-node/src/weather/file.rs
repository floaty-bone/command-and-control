//! A grid source's file (`node/sources/wx-*.toml`, WEATHER_PLAN.md): which model, which runs and forecast hours,
//! which levels, under which licence. Read once when the gateway starts; a wrong file is refused with the reason.

use std::time::Duration;

use serde::Deserialize;

use crate::sources::file::parse_every;

/// The formats a grid source is read in.
pub const FORMATS: &[&str] = &["gfs-filter", "ecmwf-open", "dafs", "mrms", "opera", "hsaf", "wafs-wifs", "hrrr-filter", "rtma-filter"];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherFile {
    pub id: String,
    pub name: String,
    pub group: String,
    /// Always "grid": how `sources::run` knows to hand the file here.
    pub shape: String,
    pub format: String,
    /// The model's name as every node shows it: "GFS", "ECMWF".
    pub model: String,
    /// The fine grid's server: NOMADS's 0.25° filter, or ECMWF's open data root.
    pub url: String,
    /// The coarse world grid's (1°): NOMADS's 1° filter. Empty: worked out from the fine grid's own world fields
    /// where the format fetches them whole (ECMWF), or none.
    #[serde(default)]
    pub overview_url: String,
    /// The runs taken, hours UTC.
    pub runs: Vec<u8>,
    /// How long after its time a run's files are complete.
    pub available_after: String,
    /// Forecast hours kept: "0-48/1, 51-120/3".
    pub steps: String,
    /// The coarse world grid's, if any.
    #[serde(default)]
    pub overview_steps: String,
    /// Pressure levels, hPa, from the ground up; for a source on heights (DAFS), flight levels, hundreds of feet.
    pub levels: Vec<u16>,
    /// The fine grid's spacing, degrees: 0.25 for the global models, finer for a regional one.
    #[serde(default = "default_step")]
    pub step: f64,
    /// Forecast hours in one fine tile: fewer where a tile carries many levels at a fine spacing.
    #[serde(default = "default_block")]
    pub block: usize,
    /// Where a regional source has data, degrees: south, west, north, east. Squares outside it are never fetched.
    #[serde(default)]
    pub bounds: Option<[f64; 4]>,
    /// How often an observation (radar) is fetched: "2m". A model's runs come by `runs` instead.
    #[serde(default)]
    pub every: String,
    pub licence: String,
    pub attribution: String,
    /// The most fine tiles held at once, so a picture spread over the world can't fetch the world.
    #[serde(default = "default_max_tiles")]
    pub max_tiles: usize,
    #[serde(default)]
    pub key_env: String,
    /// The one field an observation's tiles carry: `dbz` for radar (the default), `etop` for MRMS's echo tops.
    #[serde(default)]
    pub field: Option<String>,
    /// Who holds it on board (WEATHER_PLAN.md step 3): "asset", "operator". Empty: operators, as they look.
    /// Its tier and the tier's limit (CRITICAL_DATA_PLAN.md step 1): `tier` is required.
    #[serde(default)]
    pub tier: Option<crate::sources::tier::Tier>,
    #[serde(default)]
    pub stale_after: Option<String>,
    #[serde(default)]
    pub max_age: Option<String>,
    #[serde(default)]
    pub onboard: Vec<String>,
}

fn default_max_tiles() -> usize {
    96
}

fn default_step() -> f64 {
    0.25
}

fn default_block() -> usize {
    6
}

impl WeatherFile {
    /// Its tier's rules (CRITICAL_DATA_PLAN.md step 1), or why the file is refused.
    pub fn rules(&self) -> Result<crate::sources::tier::Rules, String> {
        let keys = crate::sources::tier::TierKeys { tier: self.tier, stale_after: self.stale_after.clone(), max_age: self.max_age.clone() };
        keys.rules(crate::sources::tier::Defaults {
            every: self.every().ok(),
            // A model's run is due `available_after` past its time, and the next one a gap later. An observation
            // (radar) has one "run" and its own `every`, and takes the short default.
            run: (!super::radar::is_radar(&self.format)).then(|| {
                let gap = self.runs.windows(2).map(|w| w[1].saturating_sub(w[0])).min().unwrap_or(24).max(1);
                (self.available_after().unwrap_or_default(), std::time::Duration::from_secs(u64::from(gap) * 3600))
            }),
        })
    }

    pub fn parse(text: &str) -> Result<WeatherFile, String> {
        let f: WeatherFile = toml::from_str(text).map_err(|e| e.to_string().trim().to_string())?;
        f.check()?;
        Ok(f)
    }

    /// A model of the surface only (HRRR's 2D fields, RTMA's analysis): no pressure levels.
    pub fn surface_only(&self) -> bool {
        matches!(self.format.as_str(), "hrrr-filter" | "rtma-filter")
    }

    fn check(&self) -> Result<(), String> {
        if self.shape != "grid" {
            return Err("a weather file is shape = \"grid\"".into());
        }
        crate::sources::check_onboard(&self.onboard)?;
        self.rules()?;
        if !FORMATS.contains(&self.format.as_str()) {
            return Err(format!("format {:?} isn't one we read ({})", self.format, FORMATS.join(", ")));
        }
        if !self.url.starts_with("https://") && !self.url.starts_with("http://") {
            return Err(format!("url {:?} must start with https:// or http://", self.url));
        }
        if self.runs.is_empty() || self.runs.iter().any(|&h| h >= 24) {
            return Err("runs: hours from 0 to 23".into());
        }
        self.available_after()?;
        let steps = self.steps()?;
        if steps.is_empty() {
            return Err("steps: at least one forecast hour".into());
        }
        self.overview_steps()?;
        if super::radar::is_radar(&self.format) {
            if self.bounds.is_none() || self.every().is_err() || !self.levels.is_empty() {
                return Err("a radar source has bounds, every and no levels".into());
            }
        } else if self.surface_only() {
            if !self.levels.is_empty() {
                return Err("a surface model (HRRR, RTMA) has no levels".into());
            }
        } else if self.on_heights() {
            if self.levels.is_empty() || self.levels.windows(2).any(|w| w[1] <= w[0]) {
                return Err("levels: flight levels from the ground up, each higher than the one before".into());
            }
        } else if self.levels.is_empty() || self.levels.windows(2).any(|w| w[1] >= w[0]) {
            return Err("levels: hPa from the ground up, each lower than the one before".into());
        }
        // A whole number of grid steps to a 5° square, so every node cuts the same tiles.
        let per_square = 5.0 / self.step;
        if !(self.step > 0.0 && self.step <= 1.0) || (per_square - per_square.round()).abs() > 1e-6 {
            return Err(format!("step {}: a fraction of a degree that divides 5°", self.step));
        }
        if self.block == 0 || self.block > 12 {
            return Err("block: 1 to 12 forecast hours".into());
        }
        if self.max_tiles == 0 {
            return Err("max_tiles: at least 1".into());
        }
        Ok(())
    }

    /// How often an observation source fetches.
    pub fn every(&self) -> Result<Duration, String> {
        parse_every(&self.every).ok_or_else(|| format!("every {:?}: a number then s, m, h or d", self.every))
    }

    /// Whether its levels are heights (flight levels) rather than pressure.
    pub fn on_heights(&self) -> bool {
        self.format == "dafs"
    }

    /// Whether a 5° square from its south-west corner has any of the source's data.
    pub fn covers_square(&self, lat0: f64, lon0: f64, size: f64) -> bool {
        self.bounds.is_none_or(|[s, w, n, e]| lat0 < n && lat0 + size > s && lon0 < e && lon0 + size > w)
    }

    pub fn available_after(&self) -> Result<Duration, String> {
        parse_every(&self.available_after)
            .ok_or_else(|| format!("available_after {:?}: a number then s, m, h or d", self.available_after))
    }

    pub fn steps(&self) -> Result<Vec<u16>, String> {
        parse_steps(&self.steps).map_err(|why| format!("steps: {why}"))
    }

    pub fn overview_steps(&self) -> Result<Vec<u16>, String> {
        if self.overview_steps.trim().is_empty() {
            return Ok(Vec::new());
        }
        parse_steps(&self.overview_steps).map_err(|why| format!("overview_steps: {why}"))
    }
}

/// "0-48/1, 51-120/3, 132" → every hour named, ascending, once each.
pub fn parse_steps(s: &str) -> Result<Vec<u16>, String> {
    let mut out = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (range, by) = part.split_once('/').unwrap_or((part, "1"));
        let by: u16 = by.trim().parse().map_err(|_| format!("{part:?}: the step after / is a number of hours"))?;
        let (a, b) = range.split_once('-').unwrap_or((range, range));
        let a: u16 = a.trim().parse().map_err(|_| format!("{part:?}: hours are numbers"))?;
        let b: u16 = b.trim().parse().map_err(|_| format!("{part:?}: hours are numbers"))?;
        if by == 0 || b < a || b > 384 {
            return Err(format!("{part:?}: from an hour to a later one, at most 384, by at least 1"));
        }
        out.extend((a..=b).step_by(by as usize));
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
id = "wx-gfs"
name = "GFS 0.25°"
group = "Weather"
shape = "grid"
tier = "perishable"
format = "gfs-filter"
model = "GFS"
url = "https://nomads.ncep.noaa.gov/cgi-bin/filter_gfs_0p25.pl"
overview_url = "https://nomads.ncep.noaa.gov/cgi-bin/filter_gfs_1p00.pl"
runs = [0, 6, 12, 18]
available_after = "4h"
steps = "0-48/1, 51-120/3"
overview_steps = "0-120/3"
levels = [1000, 925, 850, 700, 500, 300, 250]
licence = "Public domain"
attribution = "NOAA NCEP"
"#;

    #[test]
    fn a_good_file_is_read() {
        let f = WeatherFile::parse(GOOD).unwrap();
        let steps = f.steps().unwrap();
        assert_eq!(steps.len(), 49 + 24);
        assert_eq!((steps[0], steps[48], steps[49], *steps.last().unwrap()), (0, 48, 51, 120));
        assert_eq!(f.available_after().unwrap(), Duration::from_secs(4 * 3600));
        assert_eq!(f.overview_steps().unwrap().len(), 41);
    }

    #[test]
    fn a_wrong_file_says_why() {
        let bad = |from: &str, to: &str| WeatherFile::parse(&GOOD.replace(from, to)).unwrap_err();
        assert!(bad("gfs-filter", "netcdf").contains("isn't one we read"));
        assert!(bad("[0, 6, 12, 18]", "[0, 24]").contains("runs"));
        assert!(bad("0-48/1, 51-120/3\"", "48-0\"").contains("steps"));
        assert!(bad("[1000, 925", "[925, 1000").contains("levels"));
        assert!(bad("shape = \"grid\"", "shape = \"live\"").contains("grid"));
        assert!(bad("licence = ", "license = ").contains("unknown field"));
    }

    #[test]
    fn steps_read_as_written() {
        assert_eq!(parse_steps("0-6/3, 12, 6").unwrap(), vec![0, 3, 6, 12]);
        assert!(parse_steps("0-6/0").is_err());
        assert!(parse_steps("0-400").is_err());
    }
}
