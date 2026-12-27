//! Thread bins: which cores each emulator thread may run on.
//!
//! Every core in a cluster shares one clock, set by the cluster's busiest core. Masks come from
//! each online core's `cpu_capacity`: `all` is every such core, `slow` is every core below the
//! largest capacity, and `fast` is every core at the largest capacity. Production code never
//! names a core index or a recorded mask.
//!
//! While the governor is Cool and not degraded, service threads stay on `slow` (W11, W13),
//! compiler threads default to `slow` and return to `all` on compile-wait or a filled core, the
//! single busiest `Guest CPU*` is preferred on `fast`, and every other `Guest CPU*` stays on
//! `slow`. Warm, Throttled, a degraded governor, a failed affinity call, an empty fast set, and
//! the kill switch give the preferred guest, the other guests, and the compilers every core.
//! Service threads keep `slow` and the 720/460 rule in those tiers. The preferred guest does
//! not treat 720 as a Cool overflow (W18: the recorded busiest guest is 973 permille).
//!
//! The constants come from samples and models in `docs/architecture/wolfram-derivations.md`
//! (W10 to W20) and ADR-0014.
#![cfg_attr(not(any(target_os = "android", target_os = "linux")), allow(dead_code))]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
#[cfg(any(target_os = "android", target_os = "linux"))]
use std::sync::PoisonError;
use std::time::Instant;

use adpf_governor::ThermalTier;

/// A service or compiler thread busier than this share of one core (per mille, over one scan)
/// is released to every core: it is the thread its cluster's clock is following (W13).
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

/// Last shader-compile stall delta from `xe_rt_on_frame_presented`. The host already differences
/// the session total, so this is the per-report delta, not a running count.
static LAST_STALL_DELTA: AtomicU32 = AtomicU32::new(0);

/// Serializes stall recording in unit tests against frame-report tests in the same crate.
#[cfg(test)]
static STALL_LOCK: Mutex<()> = Mutex::new(());

fn record_stall_delta(delta: u32) {
    LAST_STALL_DELTA.store(delta, Ordering::Release);
}

/// Records the shader-compile stall delta the host already computed for this frame report.
/// Additive: telemetry still copies the same field into the ring slot.
pub(crate) fn note_shader_compile_stalls(delta: u32) {
    #[cfg(test)]
    let _guard = STALL_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    record_stall_delta(delta);
}

/// Whether the last frame report's stall delta is non-zero.
fn compile_wait_active() -> bool {
    LAST_STALL_DELTA.load(Ordering::Acquire) != 0
}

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
    const SERVICE: [&str; 7] = [
        "GPU Commands",
        "GPU Frame limit",
        "Audio Worker",
        "Audio Media Pla",
        "Guest Scheduler",
        "Guest I/O",
        "Kernel Dispatch",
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
/// is every included core below the largest capacity; `fast` is every included core at that
/// capacity. `None` when the included cores are all alike, or when `fast` or `slow` is empty.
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
    let mut fast = 0u64;
    for (cpu, capacity) in capacities.iter().copied().enumerate().take(64) {
        if online & (1 << cpu) == 0 {
            continue;
        }
        let bit = 1u64 << cpu;
        all |= bit;
        if capacity < fastest {
            slow |= bit;
        } else {
            fast |= bit;
        }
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

/// Whether a service or compiler thread is released to every core, from its previous state and
/// its load. The share counts kernel time, so a thread that spins on a system call is released
/// too, which is where the kernel would have put it.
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
// SHORTCUT: a new service or compiler thread waits one scan (2 s) before it can be released.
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

/// The busiest `Guest CPU*` with a usable window. Ties take the lowest tid. A thread seen for
/// the first time has no window and is not preferred until the next scan.
fn elect_preferred(candidates: &[(i32, Option<u64>)]) -> Option<i32> {
    candidates
        .iter()
        .filter_map(|&(tid, busy)| busy.map(|share| (tid, share)))
        .max_by(|left, right| left.1.cmp(&right.1).then(right.0.cmp(&left.0)))
        .map(|(tid, _)| tid)
}

/// Why a scan is not binding Cool masks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanGate {
    Bind,
    Overflow,
    Disabled,
}

/// Load-based release for a service or compiler thread (W13).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadGate {
    Bound,
    Released,
}

/// Compile-wait pressure from the last frame report's stall delta.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CompileWait {
    Idle,
    Stalled,
}

/// Inputs that decide a binned thread's mask for one scan.
#[derive(Clone, Copy)]
struct Place {
    class: ThreadClass,
    preferred: bool,
    gate: ScanGate,
    load: LoadGate,
    compile_wait: CompileWait,
}

/// Mask for a classified thread. Unrestricted threads are not placed here.
fn desired_mask(place: Place, all: u64, slow: u64, fast: u64) -> u64 {
    if place.gate == ScanGate::Disabled || fast == 0 || slow == 0 {
        return all;
    }
    let released = place.load == LoadGate::Released;
    match place.class {
        ThreadClass::Unrestricted => all,
        ThreadClass::Service => {
            if released {
                all
            } else {
                slow
            }
        }
        ThreadClass::Compiler => {
            if place.gate == ScanGate::Overflow
                || place.compile_wait == CompileWait::Stalled
                || released
            {
                all
            } else {
                slow
            }
        }
        ThreadClass::Guest => {
            if place.gate == ScanGate::Overflow {
                all
            } else if place.preferred {
                fast
            } else {
                slow
            }
        }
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

/// Governor overflow: Warm, Throttled, or a degraded thermal source. Cool overflow for the
/// preferred guest does not use the W13 720 line.
fn governor_overflow() -> bool {
    crate::GLOBAL_ADPF.is_degraded() || crate::GLOBAL_ADPF.current_tier() != ThermalTier::Cool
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
    load: LoadGate,
}

/// Guest `(tid, busy share)` pairs gathered for the preferred-thread election.
#[cfg(any(target_os = "android", target_os = "linux"))]
type GuestBusy = (i32, Option<u64>);

/// Classified threads from one `/proc` walk, plus the guest election inputs.
#[cfg(any(target_os = "android", target_os = "linux"))]
type ScanBatch = (Vec<Sample>, Vec<GuestBusy>);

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
        let load = if next_released(before, ticks, elapsed_ms) {
            LoadGate::Released
        } else {
            LoadGate::Bound
        };
        if class == ThreadClass::Guest {
            guests.push((tid, window_busy(before, ticks, elapsed_ms)));
        }
        samples.push(Sample {
            tid,
            class,
            ticks,
            load,
        });
    }
    Some((samples, guests))
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn apply_samples(
    samples: Vec<Sample>,
    guests: &[GuestBusy],
    all: u64,
    slow: u64,
    fast: u64,
) -> HashMap<i32, Seen> {
    let preferred = elect_preferred(guests);
    let gate = if governor_overflow() {
        ScanGate::Overflow
    } else {
        ScanGate::Bind
    };
    let compile_wait = if compile_wait_active() {
        CompileWait::Stalled
    } else {
        CompileWait::Idle
    };
    let mut threads = HashMap::new();
    for sample in samples {
        let mask = desired_mask(
            Place {
                class: sample.class,
                preferred: preferred == Some(sample.tid),
                gate,
                load: sample.load,
                compile_wait,
            },
            all,
            slow,
            fast,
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
                released: sample.load == LoadGate::Released,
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
    state.threads = apply_samples(samples, &guests, all, slow, fast);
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

    fn place(class: ThreadClass) -> Place {
        Place {
            class,
            preferred: false,
            gate: ScanGate::Bind,
            load: LoadGate::Bound,
            compile_wait: CompileWait::Idle,
        }
    }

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
            assert_eq!(classify(name), ThreadClass::Service, "{name}");
        }
        for name in ["Vulkan Pipeline", "Shader Translat", "Precompile 3"] {
            assert_eq!(classify(name), ThreadClass::Compiler, "{name}");
        }
        for name in ["Guest CPU 0", "Guest CPU 2"] {
            assert_eq!(classify(name), ThreadClass::Guest, "{name}");
        }
        for name in [
            "Logging Writer",
            "RenderThread",
            "AAudio_7",
            "com.xenia.fold7",
            "",
        ] {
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
    fn same_capacity_is_a_no_op() {
        assert_eq!(core_masks(&[765; 8], ALL_ONLINE), None);
        let all = all_mask(&[765; 8], ALL_ONLINE);
        assert_eq!(desired_mask(place(ThreadClass::Guest), all, 0, 0), all);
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
    fn preferred_election_picks_the_busiest_guest_then_the_lowest_tid() {
        assert_eq!(
            elect_preferred(&[(11, None), (12, None)]),
            None,
            "first sight has no window"
        );
        assert_eq!(
            elect_preferred(&[(30, Some(400)), (12, Some(973)), (18, Some(200))]),
            Some(12)
        );
        assert_eq!(
            elect_preferred(&[(40, Some(800)), (7, Some(800)), (9, Some(800))]),
            Some(7)
        );
    }

    #[test]
    fn cool_preferred_guest_is_fast_and_other_guests_and_services_are_slow() {
        let (all, slow, fast) = fold7_masks();
        let mut preferred = place(ThreadClass::Guest);
        preferred.preferred = true;
        assert_eq!(desired_mask(preferred, all, slow, fast), fast);
        assert_eq!(
            desired_mask(place(ThreadClass::Guest), all, slow, fast),
            slow
        );
        assert_eq!(
            desired_mask(place(ThreadClass::Service), all, slow, fast),
            slow
        );
        assert_ne!(
            desired_mask(place(ThreadClass::Service), all, slow, fast),
            fast
        );
        // GPU Commands and audio are service names, so they never receive `fast`.
        assert_eq!(classify("GPU Commands"), ThreadClass::Service);
        assert_eq!(classify("Audio Worker"), ThreadClass::Service);
    }

    #[test]
    fn gpu_commands_and_audio_stay_slow_unless_720_release() {
        let (all, slow, fast) = fold7_masks();
        for name in ["GPU Commands", "Audio Worker", "Audio Media Pla"] {
            assert_eq!(classify(name), ThreadClass::Service, "{name}");
            let mut bound = place(classify(name));
            assert_eq!(desired_mask(bound, all, slow, fast), slow, "{name} bound");
            assert_ne!(desired_mask(bound, all, slow, fast), fast, "{name}");
            bound.load = LoadGate::Released;
            assert_eq!(
                desired_mask(bound, all, slow, fast),
                all,
                "{name} released at 720"
            );
        }
        assert!(released(false, RELEASE_BUSY_PERMILLE));
        assert!(!released(false, RELEASE_BUSY_PERMILLE - 1));
    }

    #[test]
    fn other_guest_overflows_to_all_without_the_preferred_flag() {
        let (all, slow, fast) = fold7_masks();
        let mut other = place(ThreadClass::Guest);
        other.preferred = false;
        other.gate = ScanGate::Overflow;
        assert_eq!(desired_mask(other, all, slow, fast), all);
    }

    #[test]
    fn recorded_busy_preferred_guest_stays_on_fast_while_cool() {
        let (all, slow, fast) = fold7_masks();
        let mut preferred = place(ThreadClass::Guest);
        preferred.preferred = true;
        // 973 permille is the recorded busiest guest. 720 is not a Cool overflow for it.
        const { assert!(973 >= RELEASE_BUSY_PERMILLE) };
        assert_eq!(desired_mask(preferred, all, slow, fast), fast);
        preferred.load = LoadGate::Released;
        assert_eq!(desired_mask(preferred, all, slow, fast), fast);
    }

    #[test]
    fn overflow_gives_guests_and_compilers_every_core() {
        let (all, slow, fast) = fold7_masks();
        for class in [ThreadClass::Guest, ThreadClass::Compiler] {
            let mut overflowed = place(class);
            overflowed.gate = ScanGate::Overflow;
            overflowed.preferred = class == ThreadClass::Guest;
            assert_eq!(desired_mask(overflowed, all, slow, fast), all, "{class:?}");
        }
        // Service threads keep slow and the 720/460 rule while Warm or Throttled.
        let mut service = place(ThreadClass::Service);
        service.gate = ScanGate::Overflow;
        assert_eq!(desired_mask(service, all, slow, fast), slow);
        service.load = LoadGate::Released;
        assert_eq!(desired_mask(service, all, slow, fast), all);
    }

    #[test]
    fn compilers_default_to_slow_and_release_on_stall_or_720() {
        let (all, slow, fast) = fold7_masks();
        assert_eq!(
            desired_mask(place(ThreadClass::Compiler), all, slow, fast),
            slow
        );
        let mut stalled = place(ThreadClass::Compiler);
        stalled.compile_wait = CompileWait::Stalled;
        assert_eq!(desired_mask(stalled, all, slow, fast), all);
        let mut busy = place(ThreadClass::Compiler);
        busy.load = LoadGate::Released;
        assert_eq!(desired_mask(busy, all, slow, fast), all);
    }

    #[test]
    fn compile_wait_follows_the_host_reported_delta() {
        let _guard = STALL_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // A new title's first report of 0 is idle. Two equal non-zero deltas stay in
        // compile-wait; a later 0 rebinds. Reports are already deltas, not totals.
        record_stall_delta(0);
        assert!(!compile_wait_active());
        record_stall_delta(3);
        assert!(compile_wait_active());
        record_stall_delta(3);
        assert!(compile_wait_active());
        record_stall_delta(0);
        assert!(!compile_wait_active());
    }

    #[test]
    fn kill_switch_and_empty_fast_restore_every_core() {
        let (all, slow, fast) = fold7_masks();
        for class in [
            ThreadClass::Service,
            ThreadClass::Compiler,
            ThreadClass::Guest,
        ] {
            let mut off = place(class);
            off.gate = ScanGate::Disabled;
            off.preferred = true;
            assert_eq!(desired_mask(off, all, slow, fast), all, "{class:?}");
        }
        let mut preferred = place(ThreadClass::Guest);
        preferred.preferred = true;
        assert_eq!(desired_mask(preferred, all, slow, 0), all);
        assert_eq!(
            mask_after_affinity(fast, all, AffinityResult::Failed, ThreadClass::Guest),
            all,
            "affinity failure overflows"
        );
        assert_eq!(
            mask_after_affinity(slow, all, AffinityResult::Failed, ThreadClass::Compiler),
            all,
            "compiler affinity failure restores all"
        );
        assert_eq!(
            mask_after_affinity(slow, all, AffinityResult::Applied, ThreadClass::Guest),
            slow
        );
        assert_eq!(
            mask_after_affinity(slow, all, AffinityResult::Failed, ThreadClass::Service),
            slow,
            "service affinity failure keeps the slow bin"
        );
    }

    #[test]
    fn inherit_repair_restores_all_for_a_non_binned_child() {
        let (all, slow, fast) = fold7_masks();
        assert_eq!(inherited_repair(slow, all, slow, fast), Some(all));
        assert_eq!(inherited_repair(fast, all, slow, fast), Some(all));
        assert_eq!(inherited_repair(all, all, slow, fast), None);
        assert_eq!(classify("Logging Writer"), ThreadClass::Unrestricted);
    }
}
