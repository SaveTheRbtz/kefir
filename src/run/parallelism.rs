// The CLI selects the process pool once, before opening any inputs.
// Library callers can still request a smaller team for a single Run.
static CLI_THREADS: OnceLock<usize> = OnceLock::new();

impl super::Run {
    #[doc(hidden)]
    pub fn cli_threads(limit: Option<usize>) -> usize {
        *CLI_THREADS.get_or_init(|| limit.unwrap_or(usize::MAX).min(detect()).max(1))
    }
    // Readers submitted from outside the pool can wait behind the whole
    // backlog of stealable proofs. Let each worker pull the next file as
    // soon as it finishes one, keeping output in the caller's order.
    #[doc(hidden)]
    pub fn cli_batch(files: &[std::ffi::OsString], drive: impl Fn() + Sync) {
        let drivers = available().min(files.len());
        if drivers > 1
            && files.iter().all(|p| std::path::Path::new(p).is_file())
            && let Some(pool) = pool()
        {
            pool.broadcast(|_| drive());
            return;
        }
        // Keep potentially blocking streams outside the proof pool.
        std::thread::scope(|scope| {
            for _ in 1..drivers {
                if std::thread::Builder::new()
                    .spawn_scoped(scope, &drive)
                    .is_err()
                {
                    break;
                }
            }
            drive();
        });
    }
}

pub(crate) fn available() -> usize {
    CLI_THREADS.get().copied().unwrap_or_else(detect)
}

fn detect() -> usize {
    #[cfg(windows)]
    if let Some(cpus) = windows_process_cpus() {
        return cpus;
    }
    std::thread::available_parallelism().map_or(1, |count| count.get())
}

#[cfg(windows)]
fn windows_process_cpus() -> Option<usize> {
    use windows_sys::Win32::System::Threading::{
        GetActiveProcessorCount, GetActiveProcessorGroupCount, GetCurrentProcess,
        GetProcessAffinityMask, GetProcessGroupAffinity,
    };

    // SAFETY: Both calls take no arguments. The process pseudo-handle stays
    // valid throughout this query and needs no CloseHandle.
    let (process, group_count) = unsafe { (GetCurrentProcess(), GetActiveProcessorGroupCount()) };
    let single_group = || {
        let mut process_mask = 0;
        let mut system_mask = 0;
        // SAFETY: Both outputs point to initialized, writable pointer-sized words.
        let ok = unsafe { GetProcessAffinityMask(process, &mut process_mask, &mut system_mask) };
        (ok != 0 && process_mask != 0).then(|| process_mask.count_ones() as usize)
    };
    if group_count <= 1 {
        return single_group();
    }

    // A process mask covers one group. On a multi-group system first ask
    // which groups the process belongs to, then count only those groups.
    let mut groups = Vec::new();
    groups.try_reserve_exact(usize::from(group_count)).ok()?;
    groups.resize(usize::from(group_count), 0);
    let mut used = group_count;
    // SAFETY: groups has room for the number of u16 entries supplied in used.
    if unsafe { GetProcessGroupAffinity(process, &mut used, groups.as_mut_ptr()) } == 0 {
        return None;
    }
    if used == 1 {
        return single_group();
    }
    let cpus = groups
        .get(..usize::from(used))?
        .iter()
        .try_fold(0usize, |total, &group| {
            // SAFETY: group is an identifier returned for this process by Windows.
            let active = unsafe { GetActiveProcessorCount(group) };
            (active != 0).then_some(())?;
            total.checked_add(active as usize)
        })?;
    (cpus != 0).then_some(cpus)
}

use rayon_core::{Scope, ThreadPool, ThreadPoolBuilder};
use std::cell::Cell;
use std::sync::OnceLock;

fn build(n: usize) -> Option<ThreadPool> {
    ThreadPoolBuilder::new()
        .num_threads(n)
        .start_handler(move |_| WIDTH.set(n))
        .stack_size(crate::check::environment::kernel::CHECK_STACK)
        .build()
        .ok()
}

pub(super) fn pool() -> Option<&'static ThreadPool> {
    static POOL: OnceLock<Option<ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| build(available())).as_ref()
}

thread_local! {
    static WIDTH: Cell<usize> = const { Cell::new(0) };
    static JOINING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn team_size() -> usize {
    WIDTH.get().max(1)
}

pub(crate) fn helping() -> bool {
    JOINING.get()
}

// Only pool workers have the checker's stack and can offer a premise
// to a thief. The sibling learns whether it migrated. An inline pair
// must never enter a caller-owned Rayon pool.
pub(crate) fn join<A: Send, B: Send>(
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce(bool) -> B + Send,
) -> (A, B) {
    if WIDTH.get() != 0 {
        // Rayon can run another consumer here while a stolen child finishes.
        struct Restore(bool);
        impl Drop for Restore {
            fn drop(&mut self) {
                JOINING.set(self.0);
            }
        }
        let _restore = Restore(JOINING.replace(true));
        #[cfg(feature = "cache-stats")]
        let b = move |stolen| crate::cache_stats::scheduler::task(|| b(stolen));
        rayon_core::join_context(|_| a(), |cx| b(cx.migrated()))
    } else {
        (a(), b(false))
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn only_checker_workers_share_the_retention_allowance() {
    assert_eq!(team_size(), 1);
    let caller = ThreadPoolBuilder::new().num_threads(2).build().unwrap();
    assert_eq!(caller.install(team_size), 1);
    let team = build(3).unwrap();
    assert_eq!(team.broadcast(|_| team_size()), [3; 3]);
    assert_eq!(team_size(), 1);
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn nested_joins_restore_the_consumers_role() {
    build(1).unwrap().install(|| {
        assert!(!helping());
        join(
            || {
                join(|| assert!(helping()), |_| assert!(helping()));
                assert!(helping());
            },
            |_| assert!(helping()),
        );
        assert!(!helping());
    });
}

pub(crate) fn team(threads: usize, limited: &mut Option<ThreadPool>) -> Option<&ThreadPool> {
    if threads <= 1 {
        None
    } else if threads < available() {
        *limited = build(threads - 1);
        limited.as_ref()
    } else {
        pool()
    }
}

pub(crate) fn scope<'s, R>(
    team: Option<&ThreadPool>,
    f: impl FnOnce(Option<&Scope<'s>>) -> R,
) -> R {
    match team {
        Some(p) => p.in_place_scope(|s| f(Some(s))),
        None => f(None),
    }
}

#[cfg(all(
    any(feature = "introspection", feature = "cache-stats"),
    target_os = "linux",
    target_pointer_width = "64"
))]
pub(crate) fn clock_ns(clock: i32) -> Option<u64> {
    unsafe extern "C" {
        fn clock_gettime(clock: i32, ts: *mut [i64; 2]) -> i32;
    }
    let mut ts = [0; 2];
    // SAFETY: Linux LP64 timespec has two signed longs. The call
    // initializes this local object and retains no pointer.
    if unsafe { clock_gettime(clock, &mut ts) } != 0 {
        return None;
    }
    u64::try_from(ts[0])
        .ok()?
        .checked_mul(1_000_000_000)?
        .checked_add(u64::try_from(ts[1]).ok()?)
}
