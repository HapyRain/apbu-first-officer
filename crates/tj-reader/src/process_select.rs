//! Multi-PID ranking and target process selection.
//!
//! When multiple `TrashJet-Win64-Shipping.exe` instances are alive, prefers:
//! 1. Processes with a visible top-level main window (`IsWindowVisible`, no owner, non-zero rect).
//! 2. Foreground window holder.
//! 3. Newest process creation time (`GetProcessTimes`).
//! 4. Highest PID as final deterministic tiebreak.

/// Candidate process metadata used for ranking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessCandidate {
    pub pid: u32,
    pub creation_time: u64,
    pub has_visible_main_window: bool,
    pub is_foreground: bool,
    pub client_area: u64,
}

/// Pure ranking function selecting the best game process candidate.
pub fn select_best_process(candidates: &[ProcessCandidate]) -> Option<&ProcessCandidate> {
    candidates.iter().max_by_key(|c| {
        (
            c.has_visible_main_window,
            c.is_foreground,
            c.client_area > 0,
            c.creation_time,
            c.pid,
        )
    })
}

/// Enumerates live processes matching `target_exe` (case-insensitive) and returns the best
/// candidate `(pid, creation_time)`.
#[cfg(windows)]
pub fn find_best_target_pid(target_exe: &str) -> Option<(u32, u64)> {
    let entries = crate::win32::enumerate_processes(target_exe);
    if entries.is_empty() {
        return None;
    }
    let pids: Vec<u32> = entries.iter().map(|e| e.pid).collect();
    let windows = crate::win32::query_visible_windows(&pids);

    let candidates: Vec<ProcessCandidate> = entries
        .into_iter()
        .map(|e| {
            let win = windows.get(&e.pid);
            ProcessCandidate {
                pid: e.pid,
                creation_time: e.creation_time,
                has_visible_main_window: win.is_some_and(|w| w.has_visible_main_window),
                is_foreground: win.is_some_and(|w| w.is_foreground),
                client_area: win.map_or(0, |w| w.client_area),
            }
        })
        .collect();

    select_best_process(&candidates).map(|c| (c.pid, c.creation_time))
}

#[cfg(not(windows))]
pub fn find_best_target_pid(_target_exe: &str) -> Option<(u32, u64)> {
    None
}
