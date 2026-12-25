//! Thread bins: which cores each emulator thread may run on.
//!
//! Every core in a cluster shares one clock, set by the cluster's busiest core, and the fast
//! cores draw about twice the current of the others for the same work. The guest's processor
//! threads keep every core, so the kernel gives the busiest of them a fast core. The threads that
//! serve them every frame (graphics commands, audio, timers) are held to the remaining cores. A
//! service thread that fills its core is released to every core until it calms down. Every other
//! thread keeps the kernel's own placement, including the pipeline and shader compilers the
//! graphics thread can wait on.
//!
//! The constants come from samples taken on the phone; see
//! `docs/architecture/wolfram-derivations.md` (W10 to W13).
#![cfg_attr(not(any(target_os = "android", target_os = "linux")), allow(dead_code))]

use std::collections::HashMap;
use std::sync::Mutex;
#[cfg(any(target_os = "android", target_os = "linux"))]
use std::sync::PoisonError;
use std::time::Instant;

/// A service thread busier than this share of one core (per mille, over one scan) is released to
/// every core: it is the thread its cluster's clock is following (W13).
const RELEASE_BUSY_PERMILLE: u64 = 720;
/// A released thread returns to its bin at or below this share. A released thread runs on the
/// fast cores, where the load that read 720 on a slower core reads as little as 538, so the line
/// sits midway between that and the calm level of 387 (W13).
const REBIND_BUSY_PERMILLE: u64 = 460;
/// A gap between scans longer than this is a pause, not a measurement window.
const LONGEST_WINDOW_MS: u64 = 6_000;
/// The host calls in every 500 ms; names and loads are read on every fourth call.
const CALLS_PER_SCAN: u32 = 4;
/// `/proc` reports thread CPU time in units of 1/100 s on every Linux ABI.
const TICKS_PER_SECOND: u64 = 100;

/// Whether a thread belongs to the service bin, by the name the kernel reports (at most 15
/// bytes): it works for the guest every frame with a small load.
fn is_service(comm: &str) -> bool {
    const SERVICE: [&str; 7] = [
        "GPU Commands",
        "GPU Frame limit",
        "Audio Worker",
        "Audio Media Pla",
        "Guest Scheduler",
        "Guest I/O",
        "Kernel Dispatch",
    ];
    SERVICE.iter().any(|prefix| comm.starts_with(prefix))
}

/// Core masks `(all, slow)` from each core's capacity, where `slow` is every core below the
/// largest capacity. `None` when the cores are all alike, where bins have nothing to separate.
fn core_masks(capacities: &[u32]) -> Option<(u64, u64)> {
    let fastest = *capacities.iter().max()?;
    let mut all = 0u64;
    let mut slow = 0u64;
    for (cpu, capacity) in capacities.iter().enumerate().take(64) {
        all |= 1 << cpu;
        if *capacity < fastest {
            slow |= 1 << cpu;
        }
    }
    (slow != 0).then_some((all, slow))
}

/// CPU ticks (user plus system) from a `/proc/<pid>/task/<tid>/stat` line. The name field may
/// hold spaces and parentheses, so the fields are counted from the last `)`.
fn cpu_ticks(stat: &str) -> Option<u64> {
    let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
    let user: u64 = fields.nth(11)?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    Some(user + system)
}

/// Share of one core, per mille, that `ticks` of CPU time are of `elapsed_ms`.
fn busy_permille(ticks: u64, elapsed_ms: u64) -> u64 {
    ticks.saturating_mul(1_000_000) / (TICKS_PER_SECOND * elapsed_ms.max(1))
}

/// Whether a service thread is released to every core, from its previous state and its load.
/// The share counts kernel time, so a thread that spins on a system call is released too, which
/// is where the kernel would have put it.
fn released(was_released: bool, busy_permille: u64) -> bool {
    if was_released {
        busy_permille > REBIND_BUSY_PERMILLE
    } else {
        busy_permille >= RELEASE_BUSY_PERMILLE
    }
}

#[derive(Clone, Copy)]
struct Seen {
    ticks: u64,
    released: bool,
}

/// The release state of a thread after a scan. A thread seen for the first time is bound, and a
/// scan with no usable window (the first one, or the first after a pause) keeps the state.
// SHORTCUT: a new service thread waits one scan (2 s) before it can be released. ceiling: a
// graphics-bound title runs its command thread on the slower cores for that long after launch.
// upgrade: sample new threads on the next host tick if a title shows a slow start.
fn next_released(before: Option<Seen>, ticks: u64, elapsed_ms: Option<u64>) -> bool {
    let Some(seen) = before else {
        return false;
    };
    match elapsed_ms {
        Some(elapsed_ms) if elapsed_ms <= LONGEST_WINDOW_MS => released(
            seen.released,
            busy_permille(ticks.saturating_sub(seen.ticks), elapsed_ms),
        ),
        _ => seen.released,
    }
}

struct State {
    calls: u32,
    masks: Option<(u64, u64)>,
    scanned_at: Option<Instant>,
    threads: HashMap<i32, Seen>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

#[cfg(any(target_os = "android", target_os = "linux"))]
mod sys {
    extern "C" {
        pub fn sched_setaffinity(pid: i32, cpu_set_size: usize, mask: *const u64) -> i32;
        pub fn sched_getaffinity(pid: i32, cpu_set_size: usize, mask: *mut u64) -> i32;
        #[cfg(target_os = "android")]
        pub fn __system_property_get(
            name: *const core::ffi::c_char,
            value: *mut core::ffi::c_char,
        ) -> i32;
    }
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn set_affinity(tid: i32, mask: u64) {
    // A thread that has exited makes the call fail, which changes nothing.
    // SAFETY: `mask` is a live 8-byte CPU set and the length passed matches it.
    unsafe { sys::sched_setaffinity(tid, core::mem::size_of::<u64>(), &raw const mask) };
}

/// The cores a thread may run on, or `None` when it has exited.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn affinity(tid: i32) -> Option<u64> {
    let mut mask = 0u64;
    // SAFETY: `mask` is a live 8-byte CPU set and the length passed matches it.
    let result = unsafe { sys::sched_getaffinity(tid, core::mem::size_of::<u64>(), &raw mut mask) };
    (result == 0).then_some(mask)
}

/// The bins are on unless the debug property `debug.xf7.thread_bins` is `0`, which lets a
/// measurement compare both states in one session.
#[cfg(target_os = "android")]
fn enabled() -> bool {
    // `PROP_VALUE_MAX` is 92 bytes including the terminator.
    let mut value = [0 as core::ffi::c_char; 92];
    // SAFETY: the name ends in NUL and `value` holds `PROP_VALUE_MAX` bytes, the most written.
    let len = unsafe {
        sys::__system_property_get(c"debug.xf7.thread_bins".as_ptr(), value.as_mut_ptr())
    };
    !(len == 1 && value[0] == b'0' as core::ffi::c_char)
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn enabled() -> bool {
    true
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn read_capacities() -> Vec<u32> {
    (0..64)
        .map_while(|cpu| {
            let path = format!("/sys/devices/system/cpu/cpu{cpu}/cpu_capacity");
            std::fs::read_to_string(path).ok()?.trim().parse().ok()
        })
        .collect()
}

/// Gives every thread the bins touched its full core set back.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn release_all(state: &mut State, all: u64) {
    for (tid, _) in state.threads.drain() {
        set_affinity(tid, all);
    }
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn scan(state: &mut State) {
    let Some((all, slow)) = state.masks else {
        return;
    };
    if !enabled() {
        release_all(state, all);
        state.scanned_at = None;
        return;
    }
    let now = Instant::now();
    let elapsed_ms = state
        .scanned_at
        .map(|then| u64::try_from(now.duration_since(then).as_millis()).unwrap_or(u64::MAX));
    state.scanned_at = Some(now);
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return;
    };
    let mut threads = HashMap::new();
    for task in tasks.flatten() {
        let Some(tid) = task
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
        else {
            continue;
        };
        let path = task.path();
        let Ok(comm) = std::fs::read_to_string(path.join("comm")) else {
            continue;
        };
        if !is_service(comm.trim_end()) {
            // A thread started by a bound thread inherits its core set; only the bin is bound.
            if affinity(tid) == Some(slow) {
                set_affinity(tid, all);
            }
            continue;
        }
        // A thread whose time cannot be read has exited.
        let Some(ticks) = std::fs::read_to_string(path.join("stat"))
            .ok()
            .and_then(|stat| cpu_ticks(&stat))
        else {
            continue;
        };
        let released = next_released(state.threads.get(&tid).copied(), ticks, elapsed_ms);
        // Applied on every scan: the system resets a thread's core set when the app moves
        // between the foreground and background groups.
        set_affinity(tid, if released { all } else { slow });
        threads.insert(tid, Seen { ticks, released });
    }
    state.threads = threads;
}

/// Sorts the emulator's threads into their bins. The host calls it on its 500 ms tick.
#[no_mangle]
pub extern "C" fn xe_rt_apply_thread_bins() {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        let mut guard = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let state = guard.get_or_insert_with(|| State {
            calls: 0,
            masks: core_masks(&read_capacities()),
            scanned_at: None,
            threads: HashMap::new(),
        });
        if state.calls.is_multiple_of(CALLS_PER_SCAN) {
            scan(state);
        }
        state.calls = state.calls.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_names_sort_into_bins() {
        for name in [
            "GPU Commands (0",
            "GPU Frame limit",
            "Audio Worker (0",
            "Audio Media Pla",
            "Guest Scheduler",
            "Guest I/O Timer",
            "Kernel Dispatch",
        ] {
            assert!(is_service(name), "{name}");
        }
        for name in [
            "Guest CPU 2",
            "Vulkan Pipeline",
            "Shader Translat",
            "Precompile 3",
            "Logging Writer",
            "RenderThread",
            "AAudio_7",
            "com.xenia.fold7",
            "",
        ] {
            assert!(!is_service(name), "{name}");
        }
    }

    #[test]
    fn fast_cores_are_left_out_of_the_slow_mask() {
        let fold7 = [765, 765, 765, 765, 765, 765, 1024, 1024];
        assert_eq!(core_masks(&fold7), Some((0xFF, 0x3F)));
        assert_eq!(core_masks(&[1024; 8]), None);
        assert_eq!(core_masks(&[]), None);
    }

    #[test]
    fn cpu_time_is_read_past_a_name_with_spaces_and_parentheses() {
        let stat = "20702 (GPU Commands (0) S 1189 1189 0 0 -1 4194368 410798 0 8547 0 2430 11260 0 0 20 0 60 0";
        assert_eq!(cpu_ticks(stat), Some(2430 + 11260));
        assert_eq!(cpu_ticks("garbage"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_core_set_reads_back_as_it_was_written() {
        // Thread id 0 is the calling thread.
        let mask = affinity(0).expect("the calling thread has a core set");
        assert_ne!(mask, 0);
        set_affinity(0, mask);
        assert_eq!(affinity(0), Some(mask));
    }

    #[test]
    fn busy_share_is_per_mille_of_one_core() {
        assert_eq!(busy_permille(100, 2000), 500);
        assert_eq!(busy_permille(0, 0), 0);
    }

    #[test]
    fn a_service_thread_is_released_and_rebound_with_hysteresis() {
        assert!(!released(false, 719));
        assert!(released(false, 720));
        assert!(released(true, 461));
        assert!(!released(true, 460));
    }

    #[test]
    fn a_thread_is_bound_when_first_seen_and_keeps_its_state_across_a_pause() {
        let calm = Seen {
            ticks: 1000,
            released: false,
        };
        let hot = Seen {
            ticks: 1000,
            released: true,
        };
        // First sight: bound, whatever its lifetime CPU time is.
        assert!(!next_released(None, 90_000, Some(2000)));
        // 160 ticks in 2 s is 800 per mille: released. 80 ticks is 400: rebound.
        assert!(next_released(Some(calm), 1160, Some(2000)));
        assert!(!next_released(Some(hot), 1080, Some(2000)));
        // No window, or one that spans a pause: the state stays.
        assert!(next_released(Some(hot), 1000, None));
        assert!(next_released(Some(hot), 1001, Some(600_000)));
        assert!(!next_released(Some(calm), 1160, Some(600_000)));
    }
}
