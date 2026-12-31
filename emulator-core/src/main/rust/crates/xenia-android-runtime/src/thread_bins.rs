//! Thread bins: which cores each emulator thread may run on.
//!
//! Every core in a cluster shares one clock, set by the cluster's busiest core. Masks come from
//! each online core's `cpu_capacity`: `all` is every such core, `fast` is every core at the largest
//! capacity, and `slow` is every core below it with at least half of it. A core with less than half
//! (the two efficiency cores of the Exynos 2500, at 249 of 1024) is in `slow` only when there is no
//! other: a guest thread, the graphics command thread or a compiler there stalls the frame. The
//! Fold 7 has no such core. Production code never names a core index or a recorded mask.
//!
//! Guest processor threads that need a fast core are pinned to `fast`: the busiest one always, and
//! further ones that fill a slower core, up to one thread per fast core. Every other guest
//! thread, the shader and pipeline compilers, and the service threads stay on `slow`. A service
//! thread that fills its core (the graphics command thread in a draw-heavy scene) is released to
//! every core until it calms down; a compiler is not, because a compiler is always busy while it
//! works and would take the pinned threads' cores.
//!
//! The bins hold in every thermal tier: at each clock cap recorded on the phone a fast core still
//! does 7 to 19% more work than a slower one, so moving a pinned thread off it when hot only
//! slows the title. Heat is governed by the frame-rate cap of `adpf_governor`, for every driver.
//!
//! The constants come from samples and models in `docs/architecture/wolfram-derivations.md`
//! (W10 to W21), ADR-0014 and ADR-0015.
#![cfg_attr(not(any(target_os = "android", target_os = "linux")), allow(dead_code))]

use std::collections::HashMap;
use std::sync::Mutex;
#[cfg(any(target_os = "android", target_os = "linux"))]
use std::sync::PoisonError;
use std::time::Instant;

/// A thread busier than this share of one core (per mille, over one scan) needs more than its
/// slower core: a service thread is released to every core (W13), a guest thread asks for a fast
/// core. For a guest that is 551 units of work, inside the 534 to 614 where W21 finds the fast
/// cores become the cheaper place for a second one.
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

/// Which bin a kernel thread name belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ThreadClass {
    Service,
    Compiler,
    Guest,
    Unrestricted,
}

/// Classifies a thread by the name the kernel reports (at most 15 bytes).
fn classify(comm: &str) -> ThreadClass {
    const SERVICE: [&str; 10] = [
        "GPU Commands",
        "GPU Submission",
        "GPU Frame limit",
        "Audio Worker",
        "Audio Media Pla",
        "Guest Scheduler",
        "Guest I/O",
        "Kernel Dispatch",
        "AAudio",
        "Logging Writer",
    ];
    const COMPILER: [&str; 3] = ["Vulkan Pipeline", "Shader Translat", "Precompile"];
    if SERVICE.iter().any(|prefix| comm.starts_with(prefix)) {
        ThreadClass::Service
    } else if COMPILER.iter().any(|prefix| comm.starts_with(prefix)) {
        ThreadClass::Compiler
    } else if comm.starts_with("Guest CPU") {
        ThreadClass::Guest
    } else {
        ThreadClass::Unrestricted
    }
}

/// Parses a Linux `online`/`present` CPU list (`0-5,7`) into a 64-bit mask.
fn parse_cpu_list(list: &str) -> u64 {
    let mut mask = 0u64;
    for part in list.trim().split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((start, end)) = part.split_once('-') {
            let Ok(start) = start.trim().parse::<u32>() else {
                continue;
            };
            let Ok(end) = end.trim().parse::<u32>() else {
                continue;
            };
            if start > end {
                continue;
            }
            for cpu in start..=end {
                if cpu < 64 {
                    mask |= 1 << cpu;
                }
            }
        } else if let Ok(cpu) = part.parse::<u32>() {
            if cpu < 64 {
                mask |= 1 << cpu;
            }
        }
    }
    mask
}

/// Core masks `(all, slow, fast)` from each core's capacity, intersected with `online`. `slow`
/// is every included core below the largest capacity that has at least half of it, or every one
/// below it when none has; `fast` is every included core at the largest capacity. `None` when the included cores are all alike, or when `fast` or `slow` is empty.
fn core_masks(capacities: &[u32], online: u64) -> Option<(u64, u64, u64)> {
    let mut fastest = 0u32;
    let mut any = false;
    for (cpu, capacity) in capacities.iter().copied().enumerate().take(64) {
        if online & (1 << cpu) == 0 {
            continue;
        }
        any = true;
        fastest = fastest.max(capacity);
    }
    if !any {
        return None;
    }
    let mut all = 0u64;
    let mut slow = 0u64;
    let mut little = 0u64;
    let mut fast = 0u64;
    for (cpu, capacity) in capacities.iter().copied().enumerate().take(64) {
        if online & (1 << cpu) == 0 {
            continue;
        }
        let bit = 1u64 << cpu;
        all |= bit;
        if capacity == fastest {
            fast |= bit;
        } else if capacity >= fastest.div_ceil(2) {
            slow |= bit;
        } else {
            little |= bit;
        }
    }
    if slow == 0 {
        slow = little;
    }
    (slow != 0 && fast != 0).then_some((all, slow, fast))
}

/// Every online core that reported a capacity.
fn all_mask(capacities: &[u32], online: u64) -> u64 {
    let mut all = 0u64;
    for cpu in 0..capacities.len().min(64) {
        if online & (1 << cpu) != 0 {
            all |= 1 << cpu;
        }
    }
    all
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

/// Whether a thread needs more than a slower core, from its previous state and its load. The share
/// counts kernel time, so a thread that spins on a system call needs it too.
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
// SHORTCUT: a new thread waits one scan (2 s) before it can be released.
// ceiling: a graphics-bound title runs its command thread on the slower cores for that long
// after launch. upgrade: sample new threads on the next host tick if a title shows a slow start.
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

/// Busy share of a thread over the last usable window, or `None` on first sight or a pause.
fn window_busy(before: Option<Seen>, ticks: u64, elapsed_ms: Option<u64>) -> Option<u64> {
    let seen = before?;
    let elapsed_ms = elapsed_ms?;
    if elapsed_ms > LONGEST_WINDOW_MS {
        return None;
    }
    Some(busy_permille(ticks.saturating_sub(seen.ticks), elapsed_ms))
}

/// One `Guest CPU*` thread in the election: its id, its busy share over the last usable window,
/// and whether its load needs more than a slower core.
#[derive(Clone, Copy)]
struct GuestLoad {
    tid: i32,
    busy: Option<u64>,
    released: bool,
}

/// The guest threads that get the fast cores, at most `seats` of them: the busiest one, then those
/// whose load needs more than a slower core. Ties take the lowest tid. A thread with no window yet
/// is chosen only if it was already in need before the pause.
fn elect_heavy(mut guests: Vec<GuestLoad>, seats: usize) -> Vec<i32> {
    guests.sort_by_key(|guest| (std::cmp::Reverse(guest.busy), guest.tid));
    guests
        .iter()
        .enumerate()
        .filter(|(rank, guest)| guest.released || (*rank == 0 && guest.busy.is_some()))
        .map(|(_, guest)| guest.tid)
        .take(seats)
        .collect()
}

/// Mask for a classified thread. `heavy` is the election's result for a guest thread and
/// `released` the load rule's for a service thread.
fn desired_mask(
    class: ThreadClass,
    heavy: bool,
    released: bool,
    (all, slow, fast): (u64, u64, u64),
) -> u64 {
    match class {
        ThreadClass::Unrestricted => all,
        ThreadClass::Service if released => all,
        ThreadClass::Guest if heavy => fast,
        ThreadClass::Service | ThreadClass::Compiler | ThreadClass::Guest => slow,
    }
}

/// A non-binned thread that inherited a bin mask gets `all` back.
fn inherited_repair(current: u64, all: u64, slow: u64, fast: u64) -> Option<u64> {
    if current != all && (current == slow || current == fast) {
        Some(all)
    } else {
        None
    }
}

/// Result of `sched_setaffinity` for one thread.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AffinityResult {
    Applied,
    Failed,
}

/// After `sched_setaffinity` fails, guests and compilers fall back to `all`.
fn mask_after_affinity(desired: u64, all: u64, result: AffinityResult, class: ThreadClass) -> u64 {
    let overflow_on_fail = matches!(class, ThreadClass::Compiler | ThreadClass::Guest);
    if result == AffinityResult::Applied || !overflow_on_fail || desired == all {
        desired
    } else {
        all
    }
}

struct State {
    calls: u32,
    masks: Option<(u64, u64, u64)>,
    last_all: u64,
    last_slow: u64,
    last_fast: u64,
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
fn set_affinity(tid: i32, mask: u64) -> bool {
    // A thread that has exited makes the call fail, which changes nothing.
    let result = {
        // SAFETY: `mask` is a live 8-byte CPU set and the length passed matches it.
        unsafe { sys::sched_setaffinity(tid, core::mem::size_of::<u64>(), &raw const mask) }
    };
    result == 0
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

/// Online cores from sysfs, or every reported capacity when the file is missing.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn read_online(capacity_count: usize) -> u64 {
    let reported = if capacity_count >= 64 {
        u64::MAX
    } else {
        (1u64 << capacity_count) - 1
    };
    match std::fs::read_to_string("/sys/devices/system/cpu/online") {
        Ok(list) => {
            let online = parse_cpu_list(&list);
            if online == 0 {
                reported
            } else {
                online
            }
        }
        Err(_) => reported,
    }
}

/// Gives every thread the bins touched its full core set back.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn release_all(state: &mut State, all: u64) {
    for (tid, _) in state.threads.drain() {
        let _ = set_affinity(tid, all);
    }
}

/// Restores `all` on threads that inherited a bin mask and are not currently in a bin.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn repair_inherited(all: u64, slow: u64, fast: u64) {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return;
    };
    for task in tasks.flatten() {
        let Some(tid) = task
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
        else {
            continue;
        };
        let Some(current) = affinity(tid) else {
            continue;
        };
        if let Some(repaired) = inherited_repair(current, all, slow, fast) {
            let _ = set_affinity(tid, repaired);
        }
    }
}

#[cfg(any(target_os = "android", target_os = "linux"))]
struct Sample {
    tid: i32,
    class: ThreadClass,
    ticks: u64,
    released: bool,
}

/// Classified threads from one `/proc` walk, plus the guest election inputs.
#[cfg(any(target_os = "android", target_os = "linux"))]
type ScanBatch = (Vec<Sample>, Vec<GuestLoad>);

#[cfg(any(target_os = "android", target_os = "linux"))]
fn refresh_masks(state: &mut State) {
    let capacities = read_capacities();
    let online = read_online(capacities.len());
    let all = all_mask(&capacities, online);
    if all != 0 {
        state.last_all = all;
    }
    state.masks = core_masks(&capacities, online);
    if let Some((_, slow, fast)) = state.masks {
        state.last_slow = slow;
        state.last_fast = fast;
    }
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn restore_inactive(state: &mut State) {
    let restore = state.last_all;
    if restore != 0 {
        release_all(state, restore);
        if state.last_slow != 0 || state.last_fast != 0 {
            repair_inherited(restore, state.last_slow, state.last_fast);
        }
    }
    state.scanned_at = None;
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn collect_samples(
    state: &State,
    elapsed_ms: Option<u64>,
    all: u64,
    slow: u64,
    fast: u64,
) -> Option<ScanBatch> {
    let tasks = std::fs::read_dir("/proc/self/task").ok()?;
    let mut samples = Vec::new();
    let mut guests = Vec::new();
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
        let class = classify(comm.trim_end());
        if class == ThreadClass::Unrestricted {
            if let Some(current) = affinity(tid) {
                if let Some(repaired) = inherited_repair(current, all, slow, fast) {
                    let _ = set_affinity(tid, repaired);
                }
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
        let before = state.threads.get(&tid).copied();
        let released = next_released(before, ticks, elapsed_ms);
        if class == ThreadClass::Guest {
            guests.push(GuestLoad {
                tid,
                busy: window_busy(before, ticks, elapsed_ms),
                released,
            });
        }
        samples.push(Sample {
            tid,
            class,
            ticks,
            released,
        });
    }
    Some((samples, guests))
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn apply_samples(
    samples: Vec<Sample>,
    guests: Vec<GuestLoad>,
    masks: (u64, u64, u64),
) -> HashMap<i32, Seen> {
    let (all, _, fast) = masks;
    let heavy = elect_heavy(guests, fast.count_ones() as usize);
    let mut threads = HashMap::new();
    for sample in samples {
        let mask = desired_mask(
            sample.class,
            heavy.contains(&sample.tid),
            sample.released,
            masks,
        );
        // Applied on every scan: the system resets a thread's core set when the app moves
        // between the foreground and background groups.
        let result = if set_affinity(sample.tid, mask) {
            AffinityResult::Applied
        } else {
            AffinityResult::Failed
        };
        let placed = mask_after_affinity(mask, all, result, sample.class);
        if placed != mask {
            let _ = set_affinity(sample.tid, placed);
        }
        threads.insert(
            sample.tid,
            Seen {
                ticks: sample.ticks,
                released: sample.released,
            },
        );
    }
    threads
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn scan(state: &mut State) {
    refresh_masks(state);
    if !enabled() || state.masks.is_none() {
        restore_inactive(state);
        return;
    }
    let Some((all, slow, fast)) = state.masks else {
        return;
    };

    let now = Instant::now();
    let elapsed_ms = state
        .scanned_at
        .map(|then| u64::try_from(now.duration_since(then).as_millis()).unwrap_or(u64::MAX));
    state.scanned_at = Some(now);
    let Some((samples, guests)) = collect_samples(state, elapsed_ms, all, slow, fast) else {
        return;
    };
    state.threads = apply_samples(samples, guests, (all, slow, fast));
}

/// Sorts the emulator's threads into their bins. The host calls it on its 500 ms tick.
#[no_mangle]
pub extern "C" fn xe_rt_apply_thread_bins() {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        let mut guard = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let state = guard.get_or_insert_with(|| State {
            calls: 0,
            masks: None,
            last_all: 0,
            last_slow: 0,
            last_fast: 0,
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

    const FOLD7: [u32; 8] = [765, 765, 765, 765, 765, 765, 1024, 1024];
    const ALL_ONLINE: u64 = 0xFF;

    fn fold7_masks() -> (u64, u64, u64) {
        core_masks(&FOLD7, ALL_ONLINE).expect("heterogeneous capacities")
    }

    fn guest(tid: i32, busy: Option<u64>, released: bool) -> GuestLoad {
        GuestLoad {
            tid,
            busy,
            released,
        }
    }

    #[test]
    fn thread_names_sort_into_bins() {
        for name in [
            "GPU Commands (0",
            "GPU Submission",
            "GPU Frame limit",
            "Audio Worker (0",
            "Audio Media Pla",
            "Guest Scheduler",
            "Guest I/O Timer",
            "Kernel Dispatch",
            "AAudio_7",
            "Logging Writer",
        ] {
            assert_eq!(classify(name), ThreadClass::Service, "{name}");
        }
        for name in ["Vulkan Pipeline", "Shader Translat", "Precompile 3"] {
            assert_eq!(classify(name), ThreadClass::Compiler, "{name}");
        }
        for name in ["Guest CPU 0", "Guest CPU 2"] {
            assert_eq!(classify(name), ThreadClass::Guest, "{name}");
        }
        for name in ["RenderThread", "com.xenia.fold7", ""] {
            assert_eq!(classify(name), ThreadClass::Unrestricted, "{name}");
        }
    }

    #[test]
    fn masks_come_from_recorded_capacities() {
        let (all, slow, fast) = fold7_masks();
        assert_eq!((all, slow, fast), (0xFF, 0x3F, 0xC0));
        assert_eq!(core_masks(&[1024; 8], ALL_ONLINE), None);
        assert_eq!(core_masks(&[], ALL_ONLINE), None);
        // Fast cores offline: remaining cores are alike, so bins do nothing.
        assert_eq!(core_masks(&FOLD7, 0x3F), None);
        assert_eq!(parse_cpu_list("0-7"), 0xFF);
        assert_eq!(parse_cpu_list("0-5,7"), 0xBF);
    }

    #[test]
    fn efficiency_cores_are_left_out_of_the_slow_bin() {
        // Recorded on the SM-S741U (Exynos 2500).
        let exynos_2500 = [249, 249, 628, 628, 628, 628, 628, 731, 731, 1024];
        assert_eq!(core_masks(&exynos_2500, 0x3FF), Some((0x3FF, 0x1FC, 0x200)));
        // Only efficiency cores are left beside the fastest one.
        assert_eq!(core_masks(&exynos_2500, 0x203), Some((0x203, 0x003, 0x200)));
        // Exactly half is still a slow core.
        assert_eq!(
            core_masks(&[512, 511, 1024], 0b111),
            Some((0b111, 0b001, 0b100))
        );
    }

    #[test]
    fn same_capacity_is_a_no_op() {
        assert_eq!(core_masks(&[765; 8], ALL_ONLINE), None);
        assert_eq!(all_mask(&[765; 8], ALL_ONLINE), ALL_ONLINE);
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
        assert!(set_affinity(0, mask));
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
        assert_eq!(window_busy(None, 90_000, Some(2000)), None);
        assert_eq!(window_busy(Some(calm), 1160, Some(2000)), Some(800));
    }

    #[test]
    fn the_busiest_guest_and_a_second_heavy_one_get_the_fast_cores() {
        // First sight has no window, so nobody is chosen.
        let new = vec![guest(11, None, false), guest(12, None, false)];
        assert!(elect_heavy(new, 2).is_empty());
        // One heavy guest: only that one, even though a second fast core is free.
        let one = vec![
            guest(30, Some(400), false),
            guest(12, Some(973), true),
            guest(18, Some(200), false),
        ];
        assert_eq!(elect_heavy(one, 2), [12]);
        // A light title still gets its busiest guest on a fast core.
        let light = vec![guest(5, Some(300), false), guest(6, Some(310), false)];
        assert_eq!(elect_heavy(light, 2), [6]);
        // A game thread and a render thread: both. A third heavy guest has no fast core left.
        let three = vec![
            guest(1, Some(760), true),
            guest(2, Some(900), true),
            guest(3, Some(990), true),
        ];
        assert_eq!(elect_heavy(three.clone(), 2), [3, 2]);
        assert_eq!(elect_heavy(three, 1), [3]);
        // Ties take the lowest tid, and a pause keeps the pinned threads pinned.
        let tied = vec![guest(9, Some(800), true), guest(7, Some(800), true)];
        assert_eq!(elect_heavy(tied, 1), [7]);
        let paused = vec![guest(4, None, false), guest(8, None, true)];
        assert_eq!(elect_heavy(paused, 2), [8]);
    }

    #[test]
    fn only_heavy_guests_are_pinned_to_the_fast_cores() {
        let masks = fold7_masks();
        let (all, slow, fast) = masks;
        assert_eq!(desired_mask(ThreadClass::Guest, true, true, masks), fast);
        assert_eq!(desired_mask(ThreadClass::Guest, false, false, masks), slow);
        // A third heavy guest and a busy compiler stay off the pinned threads' cores.
        assert_eq!(desired_mask(ThreadClass::Guest, false, true, masks), slow);
        assert_eq!(
            desired_mask(ThreadClass::Compiler, false, true, masks),
            slow
        );
        assert_eq!(
            desired_mask(ThreadClass::Service, false, false, masks),
            slow
        );
        assert_eq!(desired_mask(ThreadClass::Service, false, true, masks), all);
        assert_eq!(
            desired_mask(ThreadClass::Unrestricted, false, true, masks),
            all
        );
    }

    #[test]
    fn a_failed_affinity_call_falls_back_to_every_core() {
        let (all, slow, fast) = fold7_masks();
        for (mask, result, class, placed) in [
            (fast, AffinityResult::Failed, ThreadClass::Guest, all),
            (slow, AffinityResult::Failed, ThreadClass::Compiler, all),
            (slow, AffinityResult::Applied, ThreadClass::Guest, slow),
            (slow, AffinityResult::Failed, ThreadClass::Service, slow),
        ] {
            assert_eq!(mask_after_affinity(mask, all, result, class), placed);
        }
    }

    #[test]
    fn inherit_repair_restores_all_for_a_non_binned_child() {
        let (all, slow, fast) = fold7_masks();
        assert_eq!(inherited_repair(slow, all, slow, fast), Some(all));
        assert_eq!(inherited_repair(fast, all, slow, fast), Some(all));
        assert_eq!(inherited_repair(all, all, slow, fast), None);
        assert_eq!(classify("RenderThread"), ThreadClass::Unrestricted);
    }
}
