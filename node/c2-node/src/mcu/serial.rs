//! The serial port a flight controller board is wired to. Comes with the board (HARDWARE_PLAN.md step 7).

use super::link::Halves;

pub fn open(port: &str, _baud: u32) -> std::io::Result<Halves> {
    Err(std::io::Error::other(format!("serial links aren't built yet, so {port} can't be opened")))
}
