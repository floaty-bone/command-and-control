//! What a node is, as it reads itself (MESH_DATA_PLAN.md step 4): the disk holding its database, its power, its
//! internet. Announced on its node entity beside what it holds, so every node and operator sees what each can do.
//! Unknown is left unset, never guessed.

use std::path::Path;

use crate::pb::{NodeCapabilities, NodePower};

/// Reads this machine now: the volume holding `dir`, the power, the internet as its own fetches found it.
pub fn read(dir: &Path) -> NodeCapabilities {
    let (total, free) = disk(dir).unwrap_or((0, 0));
    NodeCapabilities {
        disk_total_bytes: total,
        disk_free_bytes: free,
        power: power() as i32,
        internet: crate::sources::http::internet() as i32,
        // Filled by the on-board pass, which knows the leases (MESH_DATA_PLAN.md step 6).
        ..Default::default()
    }
}

/// The volume's size and the bytes free on it to this process.
#[cfg(windows)]
pub fn disk(dir: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let dir = std::path::absolute(dir).ok()?;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let (mut free, mut total, mut all_free) = (0u64, 0u64, 0u64);
    // SAFETY: a nul-terminated path and three u64s to write to, all live for the call.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut all_free) };
    (ok != 0 && total > 0).then_some((total, free))
}

#[cfg(unix)]
pub fn disk(dir: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let dir = std::path::absolute(dir).ok()?;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: a nul-terminated path and a zeroed struct for statvfs to fill.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let block = st.f_frsize as u64;
    let total = st.f_blocks as u64 * block;
    (total > 0).then_some((total, st.f_bavail as u64 * block))
}

#[cfg(not(any(windows, unix)))]
pub fn disk(_dir: &Path) -> Option<(u64, u64)> {
    None
}

/// On mains or on a battery; unspecified when the system doesn't say.
#[cfg(windows)]
pub fn power() -> NodePower {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: a zeroed struct for the call to fill.
    let mut st: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut st) } == 0 {
        return NodePower::Unspecified;
    }
    match st.ACLineStatus {
        1 => NodePower::Mains,
        0 => NodePower::Battery,
        _ => NodePower::Unspecified,
    }
}

/// From `/sys/class/power_supply`: mains when a mains supply is online; battery when there is a battery and no mains
/// online.
#[cfg(not(windows))]
pub fn power() -> NodePower {
    let Ok(dir) = std::fs::read_dir("/sys/class/power_supply") else {
        return NodePower::Unspecified;
    };
    let read = |p: &Path, f: &str| std::fs::read_to_string(p.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
    let (mut mains, mut mains_online, mut battery) = (false, false, false);
    for e in dir.flatten() {
        let p = e.path();
        match read(&p, "type").as_str() {
            "Mains" | "USB" => {
                mains = true;
                mains_online |= read(&p, "online") == "1";
            }
            "Battery" => battery = true,
            _ => {}
        }
    }
    of_supplies(mains, mains_online, battery)
}

/// What a machine's supplies come to.
#[cfg_attr(windows, allow(dead_code))]
fn of_supplies(_mains: bool, mains_online: bool, battery: bool) -> NodePower {
    if mains_online {
        NodePower::Mains
    } else if battery {
        NodePower::Battery
    } else {
        // No supply said online and no battery: whatever it runs on, it isn't said.
        NodePower::Unspecified
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_reads_a_disk_with_room_and_less_free_than_its_size() {
        let (total, free) = disk(Path::new(".")).expect("the working folder's disk");
        assert!(total > 1 << 30, "a disk of {total} bytes");
        assert!(free <= total);
        let c = read(Path::new("."));
        assert_eq!(c.disk_total_bytes, total);
    }

    #[test]
    fn mains_online_wins_a_battery_alone_is_battery_and_nothing_said_is_unknown() {
        assert_eq!(of_supplies(true, true, true), NodePower::Mains);
        assert_eq!(of_supplies(true, false, true), NodePower::Battery);
        assert_eq!(of_supplies(false, false, true), NodePower::Battery);
        assert_eq!(of_supplies(false, false, false), NodePower::Unspecified);
        assert_eq!(of_supplies(true, false, false), NodePower::Unspecified);
    }
}
