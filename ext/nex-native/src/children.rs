//! Whether a pane's shell has programs of its own running: in front, or in
//! the background (`cmd &`). Asked of the system's process list, as a shell
//! tells where its prompt is only with its integration set up.

/// Whether the process `pid` has a child process.
#[cfg(target_os = "macos")]
pub fn has_children(pid: u32) -> bool {
    let mut found = [0 as libc::pid_t; 8];
    // SAFETY: the buffer and its size in bytes belong together.
    let n = unsafe { libc::proc_listchildpids(pid as libc::pid_t, found.as_mut_ptr().cast(), std::mem::size_of_val(&found) as i32) };
    n > 0
}

/// Whether the process `pid` has a child process.
#[cfg(all(unix, not(target_vendor = "apple")))]
pub fn has_children(pid: u32) -> bool {
    let Ok(processes) = std::fs::read_dir("/proc") else { return false };
    processes.flatten().any(|p| {
        std::fs::read_to_string(p.path().join("stat")).is_ok_and(|stat| parent_in_stat(&stat) == Some(pid))
    })
}

/// The parent in a `/proc/<pid>/stat` line: `pid (name) state ppid …`,
/// where the name may hold spaces and parentheses.
#[cfg(any(test, all(unix, not(target_vendor = "apple"))))]
fn parent_in_stat(stat: &str) -> Option<u32> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// iOS only shows a server on another machine: its processes are not
/// this system's to list.
#[cfg(target_os = "ios")]
pub fn has_children(_pid: u32) -> bool {
    false
}

/// Whether the process `pid` has a child process.
#[cfg(windows)]
pub fn has_children(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    // SAFETY: the snapshot is checked, walked with an entry of the stated
    // size, and closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more && !found {
            found = entry.th32ParentProcessID == pid;
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_child_is_seen_until_it_ends() {
        let mut idle = sleeper();
        assert!(has_children(std::process::id()));
        assert!(!has_children(idle.id()));
        idle.kill().unwrap();
        idle.wait().unwrap();
    }

    fn sleeper() -> std::process::Child {
        #[cfg(windows)]
        let (program, args) = ("ping", ["-n", "30", "127.0.0.1"].as_slice());
        #[cfg(not(windows))]
        let (program, args) = ("sleep", ["30"].as_slice());
        std::process::Command::new(program).args(args).stdout(std::process::Stdio::null()).spawn().unwrap()
    }

    #[test]
    fn the_parent_is_read_past_an_odd_name() {
        assert_eq!(parent_in_stat("42 (a) b (c) S 7 42 42 0"), Some(7));
        assert_eq!(parent_in_stat("42"), None);
    }
}
