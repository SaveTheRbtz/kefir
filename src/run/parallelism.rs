pub(crate) fn available() -> usize {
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

// The pool schedules runnable work, never semantic reservations. In particular
// limiting execution threads must not repartition already assigned judgments.
use rayon_core::{Scope, ThreadPool, ThreadPoolBuilder};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, OnceLock};

fn build(n: usize) -> Option<Arc<ThreadPool>> {
    ThreadPoolBuilder::new()
        .num_threads(n)
        .start_handler(|_| WORKER.set(true))
        .stack_size(crate::check::environment::kernel::CHECK_STACK)
        .build()
        .ok()
        .map(Arc::new)
}

pub(super) fn pool() -> Option<&'static Arc<ThreadPool>> {
    static POOL: OnceLock<Option<Arc<ThreadPool>>> = OnceLock::new();
    POOL.get_or_init(|| build(available())).as_ref()
}

thread_local! {
    static WORKER: Cell<bool> = const { Cell::new(false) };
    static READER: RefCell<Option<Arc<ThreadPool>>> = const { RefCell::new(None) };
}

/// An external reader executes one branch itself. Pooled readers already
/// occupy one of the team's threads.
pub(crate) fn reader_width() -> usize {
    READER.with_borrow(|team| {
        team.as_ref().map_or(1, |pool| {
            pool.current_num_threads() + usize::from(!WORKER.get())
        })
    })
}

// An evaluator running in our pool can offer the second premise to a
// thief. A blocking reader runs the first half on its own stack. Never
// enter a caller-owned Rayon pool with an unknown stack size.
pub(crate) fn join<A: Send, B: Send>(
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    if WORKER.get() {
        return rayon_core::join(a, b);
    }
    let Some(p) = READER.with_borrow(Clone::clone) else {
        return (a(), b());
    };

    let mut right = None;
    let left = p.in_place_scope(|s| {
        s.spawn(|_| right = Some(b()));
        a()
    });
    (left, right.unwrap())
}

// No global lock is held while parsing, checking, doing I/O or waiting for
// a sibling. Restore the calling reader across nested checks and unwinding.
pub(crate) fn with_team<R>(threads: usize, f: impl FnOnce() -> R) -> R {
    let team = if threads <= 1 {
        None
    } else if threads < available() {
        build(threads - 1)
    } else {
        pool().cloned()
    };
    struct Restore(Option<Arc<ThreadPool>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            READER.replace(self.0.take());
        }
    }
    let _reset = Restore(READER.replace(team));
    f()
}

// Joining outstanding work returns unused capacity. The reader keeps the
// same pool across these joins, including when the user limits its size.
pub(crate) fn scope<R>(f: impl FnOnce(Option<&Scope<'_>>) -> R) -> R {
    match READER.with_borrow(Clone::clone) {
        Some(p) => p.in_place_scope(|s| f(Some(s))),
        None => f(None),
    }
}
