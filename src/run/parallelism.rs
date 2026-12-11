pub(super) fn available() -> usize {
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
