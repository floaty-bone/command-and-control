//! The flight controller's controller reports, one CSV row each (ten a second), for watching how a vehicle's
//! controller behaves over a flight: `firmware/tools/plot.py` draws them. Appends, so a restart carries on the file.

use std::fs::{self, OpenOptions};
use std::io::{self, LineWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::wire::{self, ControllerReport, Identity, report};

pub const HEADER: &str = "unix_ms,vehicle,board,uptime_ms,solve_us_max,iterations,residual,converged,saturated,fell_back,ch0,ch1,ch2,ch3";

pub struct ControllerLog {
    path: PathBuf,
    out: LineWriter<fs::File>,
}

impl ControllerLog {
    pub fn open(path: &Path) -> io::Result<ControllerLog> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        let new = fs::metadata(path).map_or(true, |m| m.len() == 0);
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let mut out = LineWriter::new(file);
        if new {
            writeln!(out, "{HEADER}")?;
        }
        Ok(ControllerLog {
            path: path.to_path_buf(),
            out,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// One report, from the firmware that `identity` says it is (blank until it has said).
    pub fn write(&mut self, identity: Option<&Identity>, r: &ControllerReport) -> io::Result<()> {
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let (vehicle, board) = identity.map_or((String::new(), String::new()), |i| {
            (wire::name_str(&i.vehicle), wire::name_str(&i.board))
        });
        let flag = |bit| u8::from(r.flags & bit != 0);
        let [c0, c1, c2, c3] = r.channels;
        writeln!(
            self.out,
            "{unix_ms},{vehicle},{board},{},{},{},{},{},{},{},{c0},{c1},{c2},{c3}",
            r.uptime_ms,
            r.solve_us_max,
            r.iterations,
            r.residual,
            flag(report::CONVERGED),
            flag(report::SATURATED),
            flag(report::FELL_BACK),
        )
    }
}
