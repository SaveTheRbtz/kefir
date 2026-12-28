//! Always-on semantic accounting, independent of optional diagnostics.
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;

pub(crate) mod failure;

pub(crate) mod charged;
#[allow(
    dead_code,
    reason = "Complete accepted profile is shared with build identity tooling"
)]
pub(crate) mod profile;
#[cfg(target_family = "wasm")]
#[allow(
    dead_code,
    reason = "Linker settings are read by build.rs; the library reads the stack size"
)]
pub(crate) mod wasm_layout;

pub(crate) const CONTEXT_DEPTH: usize = profile::CONTEXT_DEPTH;
pub(crate) const INPUT_BYTES: u64 = profile::INPUT_BYTES;
pub(crate) const JSON_DEPTH: u32 = profile::JSON_DEPTH;
pub(crate) const READER_BUFFER_BYTES: usize = profile::READER_BUFFER_BYTES;
pub(crate) const RECORD_BYTES: usize = profile::RECORD_BYTES;
pub(crate) const EXPRESSION_DEPTH: u32 = profile::EXPRESSION_DEPTH;
pub(crate) const STRUCTURE_DEPTH: u32 = profile::STRUCTURE_DEPTH;
const WORKLIST_FRAMES: usize = profile::WORKLIST_FRAMES;
const WORK: u64 = profile::WORK_CHARGED;
const STORAGE: u64 = profile::MANAGED_LIVE_BYTES;

#[derive(Clone, Copy)]
pub(crate) enum Bucket {
    Input,
    Report,
    Declaration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResourceError {
    InputBytes,
    RecordBytes,
    StructureDepth,
    ContextDepth,
    ReductionPath,
    Work,
    Storage,
    Report,
    Counter,
    Allocation,
    Invariant,
}

/// A staged telescope carries the head rewrites performed by its graph
/// queries. Each query accumulates fresh head steps, including dependent
/// calls. Cache reads charge work but do not repeat completed rewrites.
/// Independent declaration graphs use the global work bound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ReductionPath(u32);
impl ReductionPath {
    fn limit() -> u32 {
        profile::REDUCTION_PATH
    }
    /// Join of completed independent premises, never their sum.
    pub(crate) fn maximum(self, other: Self) -> Self {
        Self(self.0.max(other.0))
    }

    pub(crate) fn start() -> Self {
        Self(0)
    }
    /// Reserve a possible successful step before executing it. This value is
    /// published only with a completed reduction; failure returns no new route.
    /// Fixed arithmetic is covered by the evaluator's charged worklist step.
    pub(crate) fn after_reduction(self) -> Result<Self, ResourceError> {
        if self.0 >= Self::limit() {
            return Err(ResourceError::ReductionPath);
        }
        Ok(Self(self.0 + 1))
    }
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<ReductionPath>() == 4);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Snapshot {
    pub work_charged: u64,
    pub live_capacity_bytes: u64,
    pub peak_live_capacity_bytes: u64,
}

/// Mandatory reporting mirrors for one run, retained outside the checking stack.
/// These counts confer no completion evidence and never feed semantic budgets.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Progress {
    pub input_bytes: u64,
    pub records: u64,
    pub checked_declarations: u64,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Progress>() == 24);

pub(crate) struct Budget {
    work_limit: u64,
    storage_limit: u64,
    snapshot: Snapshot,
    progress: Progress,
    frames: usize,
    #[cfg(feature = "introspection")]
    diagnostics: Diagnostics,
    #[cfg(feature = "introspection")]
    rows: Option<crate::report::attribution::Rows>,
    #[cfg(feature = "introspection")]
    failure_snapshot: Option<crate::report::failure_snapshot::Snapshot>,
}

impl Budget {
    pub(crate) fn new() -> Self {
        let (work_limit, storage_limit) = (WORK, STORAGE);
        #[cfg(feature = "introspection")]
        let mut diagnostics = Diagnostics::default();
        #[cfg(feature = "introspection")]
        let rows = Some(crate::report::attribution::Rows::new(&mut diagnostics));
        Self {
            work_limit,
            storage_limit,
            snapshot: Snapshot::default(),
            progress: Progress::default(),
            frames: 0,
            #[cfg(feature = "introspection")]
            diagnostics,
            #[cfg(feature = "introspection")]
            rows,
            #[cfg(feature = "introspection")]
            failure_snapshot: None,
        }
    }

    pub(crate) fn progress(&self) -> Progress {
        self.progress
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn capture_failure(&mut self, snapshot: crate::report::failure_snapshot::Snapshot) {
        match &mut self.failure_snapshot {
            None => self.failure_snapshot = Some(snapshot),
            Some(current) if !current.has_rules() && snapshot.has_rules() => {
                *current = snapshot;
            }

            Some(_) => {}
        }
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn replace_failure(&mut self, snapshot: crate::report::failure_snapshot::Snapshot) {
        self.failure_snapshot = Some(snapshot);
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn ensure_failure_invariant(
        &mut self,
        invariant: crate::report::failure_snapshot::Invariant,
    ) {
        if let Some(snapshot) = &mut self.failure_snapshot {
            snapshot.ensure_invariant(invariant);
        }
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn failure_snapshot(&self) -> Option<&crate::report::failure_snapshot::Snapshot> {
        self.failure_snapshot.as_ref()
    }
    // Called immediately after authoritative checked counter updates, before
    // fallible work or external callbacks. Never reset or reuse this run owner.
    pub(crate) fn admitted_input(&mut self, bytes: u64) {
        self.progress.input_bytes = bytes;
    }
    pub(crate) fn decoded_records(&mut self, records: u64) {
        self.progress.records = records;
    }
    pub(crate) fn checked_declarations(&mut self, count: u64) {
        self.progress.checked_declarations = count;
    }

    /// Diagnostic observation only. Never branch semantic execution on counters.
    /// Production builds without introspection keep no diagnostic state.
    #[inline]
    pub(crate) fn observe(&mut self, event: Event, count: u64) {
        #[cfg(feature = "introspection")]
        {
            self.diagnostics.event(event, count);
            if self.diagnostics.events().is_none()
                && let Some(rows) = &mut self.rows
            {
                rows.discard(&mut self.diagnostics);
            }
        }
        #[cfg(not(feature = "introspection"))]
        let _ = (event, count);
    }

    #[cfg(feature = "introspection")]
    fn point(&self) -> Option<crate::report::attribution::Point> {
        Some(crate::report::attribution::Point {
            additive: [
                self.progress.input_bytes,
                self.progress.records,
                self.snapshot.work_charged,
            ],
            events: *self.diagnostics.events()?,
            live: self.snapshot.live_capacity_bytes,
        })
    }

    #[inline]
    pub(crate) fn switch_bucket(&mut self, bucket: Bucket) {
        #[cfg(feature = "introspection")]
        {
            let point = self.point();
            if let Some(rows) = &mut self.rows {
                match point {
                    Some(point) => rows.switch(bucket, point, &mut self.diagnostics),
                    None => rows.discard(&mut self.diagnostics),
                }
            }
        }
        #[cfg(not(feature = "introspection"))]
        let _ = bucket;
    }

    #[inline]
    pub(crate) fn begin_declaration(
        &mut self,
        ordinal: u64,
        name: crate::syntax::levels::NameId,
        names: &crate::syntax::names::Names,
    ) {
        #[cfg(feature = "introspection")]
        {
            let point = self.point();
            if let Some(rows) = &mut self.rows {
                match point {
                    Some(point) => {
                        rows.declaration(ordinal, name, names, point, &mut self.diagnostics)
                    }
                    None => rows.discard(&mut self.diagnostics),
                }
            }
        }
        #[cfg(not(feature = "introspection"))]
        let _ = (ordinal, name, names);
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn encode_detail<'a>(&mut self, output: &'a mut [u8]) -> Option<&'a [u8]> {
        let point = self.point();
        let mut rows = self.rows.take()?;
        let result = if self.diagnostics.charge_work(64) {
            point
                .and_then(|point| rows.finish(point, &mut self.diagnostics))
                .and_then(|detail| detail.encode(output, &mut self.diagnostics))
        } else {
            None
        };
        rows.retire(&mut self.diagnostics);
        // Retirement itself can invalidate auxiliary accounting. A previously
        // encoded fragment is usable only while its originating ledger is valid.
        self.diagnostics.events().and(result)
    }

    /// Charge an entire bounded operation before starting it; never refund work.
    pub(crate) fn charge_work(&mut self, units: u64) -> Result<(), ResourceError> {
        let next = self
            .snapshot
            .work_charged
            .checked_add(units)
            .ok_or(ResourceError::Counter)?;
        if next > self.work_limit {
            return Err(ResourceError::Work);
        }
        self.snapshot.work_charged = next;
        Ok(())
    }

    /// Reserve the entire new requested layout while the old layout remains live.
    pub(crate) fn reserve(&mut self, bytes: u64) -> Result<(), ResourceError> {
        let next = self
            .snapshot
            .live_capacity_bytes
            .checked_add(bytes)
            .ok_or(ResourceError::Counter)?;
        if next > self.storage_limit {
            return Err(ResourceError::Storage);
        }
        self.snapshot.live_capacity_bytes = next;
        self.snapshot.peak_live_capacity_bytes = self.snapshot.peak_live_capacity_bytes.max(next);
        #[cfg(feature = "introspection")]
        if let Some(rows) = &mut self.rows {
            rows.observe_live(next, &mut self.diagnostics);
        }
        Ok(())
    }

    /// Upper bounds for a private span that cannot interleave other charges.
    /// The span must still publish the exact charges for its completed prefix.
    pub(crate) fn remaining_work(&self) -> u64 {
        self.work_limit - self.snapshot.work_charged
    }

    pub(crate) fn remaining_storage(&self) -> u64 {
        self.storage_limit - self.snapshot.live_capacity_bytes
    }

    /// Test whether a complete arithmetic plan fits before selecting its algorithm.
    pub(crate) fn has_work_headroom(&self, work: u64) -> bool {
        self.snapshot
            .work_charged
            .checked_add(work)
            .is_some_and(|end| end <= self.work_limit)
    }

    /// Deterministic optional-cache admission check; this does not reserve any
    /// storage. The owner must reserve immediately before attempting allocation.
    pub(crate) fn has_storage_headroom(&self, bytes: u64) -> bool {
        self.snapshot
            .live_capacity_bytes
            .checked_add(bytes)
            .is_some_and(|next| next <= self.storage_limit)
    }
    /// Call only after the corresponding requested allocation is no longer owned.
    pub(crate) fn release(&mut self, bytes: u64) -> Result<(), ResourceError> {
        self.snapshot.live_capacity_bytes = self
            .snapshot
            .live_capacity_bytes
            .checked_sub(bytes)
            .ok_or(ResourceError::Invariant)?;
        Ok(())
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        self.snapshot
    }

    /// All simultaneously owned semantic worklists share this count. Reserve
    /// before pushing, undo a failed push, and release only after removing frames.
    pub(crate) fn reserve_frames(&mut self, count: usize) -> Result<(), ResourceError> {
        let next = self
            .frames
            .checked_add(count)
            .ok_or(ResourceError::Counter)?;
        if next > WORKLIST_FRAMES {
            return Err(ResourceError::Storage);
        }
        self.frames = next;
        Ok(())
    }

    pub(crate) fn release_frames(&mut self, count: usize) -> Result<(), ResourceError> {
        self.frames = self
            .frames
            .checked_sub(count)
            .ok_or(ResourceError::Invariant)?;
        Ok(())
    }

    /// The vector's existing capacity must already be charged to this ledger.
    /// T must have constant-time drop without recursively following child links.
    /// Charges use T's 64-bit size on every target.
    pub(crate) fn grow_vec<T: charged::Charged>(
        &mut self,
        values: &mut Vec<T>,
        required: usize,
    ) -> Result<(), ResourceError> {
        if required <= values.capacity() {
            return Ok(());
        }
        let old = values.capacity();
        let capacity = old
            .checked_mul(2)
            .ok_or(ResourceError::Counter)?
            .max(required)
            .max(8);
        // Byte counts are u64 on every target: a 32-bit usize must not turn a
        // charge that native makes into a counter overflow.
        let item = charged::bytes::<T>() as u64;
        let new_bytes = (capacity as u64)
            .checked_mul(item)
            .ok_or(ResourceError::Counter)?;
        let old_bytes = (old as u64)
            .checked_mul(item)
            .ok_or(ResourceError::Counter)?;
        // Reallocation can copy the entire old requested layout. Charge once
        // before entering the allocator; the loop is bounded by this byte span.
        self.charge_work(old_bytes.checked_add(1).ok_or(ResourceError::Counter)?)?;
        self.reserve(new_bytes)?;
        if values.try_reserve_exact(capacity - values.len()).is_err() {
            self.release(new_bytes)?;
            return Err(ResourceError::Allocation);
        }
        // One physically successful semantic allocator request.
        // A later invariant failure does not undo that observed allocation.
        self.observe(Event::Allocations, 1);
        // Rust may expose allocator excess capacity. Such an allocator requires a
        // separate layout argument; do not continue with undercharged storage.
        if values.capacity() != capacity {
            return Err(ResourceError::Invariant);
        }
        self.release(old_bytes)
    }

    /// Charge growth of a logical vector of `T` whose charged capacity is
    /// `*capacity`, exactly as `grow_vec` would for a `Vec<T>` of that capacity:
    /// the same doubling, copy charge, reserve, release and allocation event.
    /// `allocate` provides the new capacity physically (or nothing, for storage
    /// that is already reserved); on its failure the new bytes are released and
    /// the old capacity kept. Uses this where physical layout differs
    /// from the streaming vector whose charges it follows.
    pub(crate) fn grow_logical<T: charged::Charged>(
        &mut self,
        capacity: &mut usize,
        required: usize,
        allocate: impl FnOnce(usize) -> Result<(), ResourceError>,
    ) -> Result<(), ResourceError> {
        if required <= *capacity {
            return Ok(());
        }
        let old = *capacity;
        let next = old
            .checked_mul(2)
            .ok_or(ResourceError::Counter)?
            .max(required)
            .max(8);
        let item = charged::bytes::<T>() as u64;
        let new_bytes = (next as u64)
            .checked_mul(item)
            .ok_or(ResourceError::Counter)?;
        let old_bytes = (old as u64)
            .checked_mul(item)
            .ok_or(ResourceError::Counter)?;
        self.charge_work(old_bytes.checked_add(1).ok_or(ResourceError::Counter)?)?;
        self.reserve(new_bytes)?;
        if let Err(error) = allocate(next) {
            self.release(new_bytes)?;
            return Err(error);
        }
        self.observe(Event::Allocations, 1);
        *capacity = next;
        self.release(old_bytes)
    }
}

/// One ledger shared by ALL optional cache tables of one ordinary declaration.
/// This tracks requested capacity, including simultaneous old/new arrays, not
/// occupied entries or retained expression graphs. Semantic storage remains in
/// Budget. Never give each table a fresh ledger to multiply the session limit.
#[derive(Default)]
pub(crate) struct SessionCacheBudget {
    live: u64,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<SessionCacheBudget>() == 8);
impl SessionCacheBudget {
    pub(crate) fn reserve(&mut self, bytes: u64) -> Result<bool, ResourceError> {
        let next = self.live.checked_add(bytes).ok_or(ResourceError::Counter)?;
        if next > profile::CACHE_BYTES_PER_SESSION {
            return Ok(false);
        }
        self.live = next;
        Ok(true)
    }
    pub(crate) fn release(&mut self, bytes: u64) -> Result<(), ResourceError> {
        self.live = self
            .live
            .checked_sub(bytes)
            .ok_or(ResourceError::Invariant)?;
        Ok(())
    }
}

/// Closed event slots. These observations never authorize semantic work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Event {
    DeclarationsInstalled,
    Inferences,
    ConversionSteps,
    Reductions,
    Allocations,
    TableLookups,
    EnvironmentLookups,
    MachineSteps,
    NormalizationCacheProbes,
    NormalizationCacheHits,
    NormalizationCacheInsertions,
}
#[cfg(feature = "introspection")]
impl Event {
    pub(crate) const ALL: [Self; 11] = [
        Self::DeclarationsInstalled,
        Self::Inferences,
        Self::ConversionSteps,
        Self::Reductions,
        Self::Allocations,
        Self::TableLookups,
        Self::EnvironmentLookups,
        Self::MachineSteps,
        Self::NormalizationCacheProbes,
        Self::NormalizationCacheHits,
        Self::NormalizationCacheInsertions,
    ];
    pub(crate) fn wire_name(self) -> &'static str {
        match self {
            Self::DeclarationsInstalled => "declarations_installed",
            Self::Inferences => "inferences",
            Self::ConversionSteps => "conversion_steps",
            Self::Reductions => "reductions",
            Self::Allocations => "allocations",
            Self::TableLookups => "table_lookups",
            Self::EnvironmentLookups => "environment_lookups",
            Self::MachineSteps => "machine_steps",
            Self::NormalizationCacheProbes => "normalization_cache_probes",
            Self::NormalizationCacheHits => "normalization_cache_hits",
            Self::NormalizationCacheInsertions => "normalization_cache_insertions",
        }
    }
}

/// Auxiliary accounting has no reference to the semantic ledger. No caller may
/// branch a semantic operation on auxiliary availability. It only selects detail.
#[cfg(feature = "introspection")]
#[derive(Default)]
pub(crate) struct Diagnostics {
    live: u64,
    work: u64,
    events: [u64; 11],
    unavailable: bool,
}

#[cfg(feature = "introspection")]
impl Diagnostics {
    /// Optional copying/rendering work is never charged to semantic fuel.
    /// Exhaustion is sticky for the whole input, including later bucket changes.
    pub(crate) fn charge_work(&mut self, units: u64) -> bool {
        if self.unavailable {
            return false;
        }
        match self.work.checked_add(units) {
            Some(next) if next <= profile::DETAIL_WORK => {
                self.work = next;
                true
            }
            _ => {
                self.unavailable = true;
                false
            }
        }
    }

    /// Diagnostic vectors have flat destruction and already-charged capacity.
    /// The caller must discard retained detail after false, never stop checking.
    /// No semantic allocation helper, syntax store or event is touched here.
    pub(crate) fn grow_vec<T>(&mut self, values: &mut Vec<T>, required: usize) -> bool {
        if self.unavailable {
            return false;
        }
        if required <= values.capacity() {
            return true;
        }
        let old = values.capacity();
        let sizes = old
            .checked_mul(2)
            .map(|n| n.max(required).max(8))
            .and_then(|capacity| {
                Some((
                    capacity,
                    u64::try_from(old.checked_mul(size_of::<T>())?).ok()?,
                    u64::try_from(capacity.checked_mul(size_of::<T>())?).ok()?,
                ))
            });
        let Some((capacity, old_bytes, new_bytes)) = sizes else {
            self.allocation_failed();
            return false;
        };
        let Some(work) = old_bytes.checked_add(1) else {
            self.allocation_failed();
            return false;
        };
        if !self.charge_work(work) || !self.reserve(new_bytes) {
            return false;
        }
        let allocation = { values.try_reserve_exact(capacity - values.len()) };
        if allocation.is_err() {
            self.release(new_bytes);
            self.allocation_failed();
            return false;
        }
        if values.capacity() != capacity {
            // An unsupported allocator layout disables detail; its owner drops
            // the vector. Never publish a snapshot with undercharged storage.
            self.allocation_failed();
            return false;
        }
        self.release(old_bytes);
        !self.unavailable
    }

    #[inline]
    pub(crate) fn event(&mut self, event: Event, count: u64) {
        if !self.unavailable {
            if let Some(next) = self.events[event as usize].checked_add(count) {
                self.events[event as usize] = next;
            } else {
                self.unavailable = true;
            }
        }
    }

    /// No partial counter snapshot may be emitted after any auxiliary failure.
    pub(crate) fn events(&self) -> Option<&[u64; 11]> {
        (!self.unavailable).then_some(&self.events)
    }

    pub(crate) fn reserve(&mut self, bytes: u64) -> bool {
        if self.unavailable {
            return false;
        }
        match self.live.checked_add(bytes) {
            Some(next) if next <= profile::DIAGNOSTIC_LIVE_BYTES => {
                self.live = next;
                true
            }
            _ => {
                self.unavailable = true;
                false
            }
        }
    }

    pub(crate) fn release(&mut self, bytes: u64) {
        match self.live.checked_sub(bytes) {
            Some(next) => self.live = next,
            None => self.unavailable = true,
        }
    }

    pub(crate) fn allocation_failed(&mut self) {
        self.unavailable = true;
    }
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    (u32, u32, ReductionPath) => 12,
}

impl Budget {
    // A split owns disjoint credit. Count only the peaks that can actually
    // overlap, and return all unused credit after joining the owners.
    pub(crate) fn begin_overlap(&mut self) -> Snapshot {
        let prior = self.snapshot;
        self.snapshot.peak_live_capacity_bytes = prior.live_capacity_bytes;
        prior
    }

    pub(crate) fn lend(&mut self, part: usize, total: usize) -> Self {
        assert!(part > 0 && part <= total);
        let share = |free: u64| ((u128::from(free) * part as u128) / total as u128) as u64;
        let mut child = Self::new();
        child.work_limit = share(self.remaining_work());
        // A later borrower overlaps the same interval. Keep the reader's
        // peak covered even if some of that memory has since been freed.
        child.storage_limit = share(self.storage_limit - self.snapshot.peak_live_capacity_bytes);
        self.work_limit -= child.work_limit;
        self.storage_limit -= child.storage_limit;
        child
    }

    pub(crate) fn reclaim(&mut self, child: Self) -> Option<()> {
        self.work_limit = self.work_limit.checked_add(child.work_limit)?;
        self.storage_limit = self.storage_limit.checked_add(child.storage_limit)?;
        self.charge_work(child.snapshot.work_charged).ok()?;
        let peak = self
            .snapshot
            .peak_live_capacity_bytes
            .checked_add(child.snapshot.peak_live_capacity_bytes)?;
        if peak > self.storage_limit {
            return None;
        }
        self.snapshot.peak_live_capacity_bytes = peak;
        Some(())
    }

    pub(crate) fn end_overlap(&mut self, prior: Snapshot) {
        self.snapshot.peak_live_capacity_bytes = self
            .snapshot
            .peak_live_capacity_bytes
            .max(prior.peak_live_capacity_bytes);
    }

    pub(crate) fn fork(&mut self, part: usize, total: usize) -> (Self, Snapshot) {
        let prior = self.begin_overlap();
        (self.lend(part, total), prior)
    }
    pub(crate) fn join(&mut self, (child, prior): (Self, Snapshot)) -> Option<()> {
        self.reclaim(child)?;
        self.end_overlap(prior);
        Some(())
    }
}

#[test]
fn disjoint_forks_add_work_and_only_overlap_concurrent_peaks() {
    let mut b = Budget::new();
    b.reserve(100).unwrap();
    b.release(90).unwrap();
    for (size, peak) in [(20, 100), (120, 140), (30, 140)] {
        let (mut other, prior) = b.fork(1, 2);
        other.reserve(size).unwrap();
        other.release(size).unwrap();
        other.charge_work(3).unwrap();
        b.reserve(10).unwrap();
        b.release(10).unwrap();
        b.charge_work(7).unwrap();
        b.join((other, prior)).unwrap();
        assert_eq!(b.snapshot().peak_live_capacity_bytes, peak);
    }
    assert_eq!(b.snapshot().work_charged, 30);
    assert_eq!(b.snapshot().live_capacity_bytes, 10);
}

#[test]
fn late_loans_cover_prior_peaks_and_return_unused_credit() {
    for reverse in [false, true] {
        let mut b = Budget::new();
        b.storage_limit = 300;
        b.work_limit = 90;
        b.reserve(250).unwrap();
        b.release(250).unwrap();
        let prior = b.begin_overlap();
        let mut first = b.lend(1, 3);
        assert_eq!(
            (first.remaining_storage(), first.remaining_work()),
            (100, 30)
        );
        b.reserve(190).unwrap();
        b.release(190).unwrap();
        let mut later = b.lend(1, 2);
        assert_eq!((later.remaining_storage(), later.remaining_work()), (5, 30));
        assert_eq!(later.reserve(6), Err(ResourceError::Storage));
        assert_eq!(b.charge_work(31), Err(ResourceError::Work));
        first.charge_work(7).unwrap();
        later.charge_work(4).unwrap();
        b.charge_work(1).unwrap();
        for mut child in if reverse {
            [later, first]
        } else {
            [first, later]
        } {
            let bytes = child.remaining_storage();
            child.reserve(bytes).unwrap();
            child.release(bytes).unwrap();
            b.reclaim(child).unwrap();
        }
        b.end_overlap(prior);
        assert_eq!(b.snapshot().peak_live_capacity_bytes, 295);
        assert_eq!((b.remaining_storage(), b.remaining_work()), (300, 78));
        b.charge_work(78).unwrap();
        b.reserve(300).unwrap();
    }
}
