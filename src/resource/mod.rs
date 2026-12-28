//! Always-on semantic accounting, independent of optional diagnostics.
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;

use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};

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

// Shared counters grant capacity. They never supply cache policy, proof
// order or a racing high-water mark. No graph data is published through them.
struct Shared {
    bytes: AtomicU64,
    work: AtomicU64,
    exhausted: AtomicBool,
    start: (Progress, Snapshot),
    // The only waiter is the reader. Provisional checks can always
    // unwind to a cold boundary, and never wait for one another.
    requested: AtomicU64,
    changed: Mutex<bool>,
    ready: Condvar,
}

// The reader may need the memory held by a provisional proof. Only a
// failed reservation can ask an owner to relinquish its private graph.
pub(crate) trait Reclaim: Send + Sync {
    fn reclaim(&self) -> Result<bool, ResourceError>;
}

impl Shared {
    // Mark a request claimed without hiding its size from other refunds.
    const CLAIMED: u64 = 1 << 63;
    fn decline(&self, error: ResourceError) -> ResourceError {
        self.exhausted.store(true, Relaxed);
        error
    }
    // A worker checks in after making its loan available under the lane
    // lock. The reader never holds this signal lock while visiting lanes.
    fn signal(&self) {
        if self.requested.load(Relaxed) != 0 {
            *self.changed.lock().unwrap() = true;
            self.ready.notify_one();
        }
    }

    fn refund(&self, bytes: u64) {
        let free = self.bytes.fetch_add(bytes, Relaxed) + bytes;
        let wanted = self.requested.load(Relaxed) & !Self::CLAIMED;
        if wanted != 0 && free >= wanted {
            self.signal();
        }
    }

    fn take(&self, bytes: u64) -> Result<u64, u64> {
        self.bytes
            .fetch_update(Relaxed, Relaxed, |free| free.checked_sub(bytes))
    }
}

// A worker posts complete blocks to the shared counter. Its private
// total is exact, including the partial block checked at join.
pub(crate) const WORK_BLOCK: u64 = 4096;
const PARTIAL: u64 = WORK_BLOCK - 1;

// A required owner has priority. A provisional graph can be displaced
// only by genuine contention and never requests eviction of a peer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Required,
    Provisional,
    Displaced,
}

pub(crate) struct Budget {
    work_bound: u64,
    owners: Vec<Arc<dyn Reclaim>>,
    // Already paid for by the reader, available to the next record.
    spare: u32,
    role: Role,
    shared: Option<Arc<Shared>>,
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

/// All storage in a flat vector of Copy values belongs to the vector itself.
/// Return its charge only after the allocation has been dropped.
pub(crate) fn release_vec<T: Copy + charged::Charged>(
    values: Vec<T>,
    budget: &mut Budget,
) -> Result<(), ResourceError> {
    let bytes = (values.capacity() as u64)
        .checked_mul(charged::bytes::<T>() as u64)
        .ok_or(ResourceError::Counter)?;
    drop(values);
    budget.release(bytes)
}

impl Budget {
    pub(crate) fn new() -> Self {
        #[cfg(feature = "introspection")]
        let mut diagnostics = Diagnostics::default();
        #[cfg(feature = "introspection")]
        let rows = Some(crate::report::attribution::Rows::new(&mut diagnostics));
        Self {
            shared: None,
            work_bound: WORK,
            owners: Vec::new(),
            spare: 0,
            role: Role::Required,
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

    /// Charge the entire bounded operation before starting it.
    pub(crate) fn charge_work(&mut self, units: u64) -> Result<(), ResourceError> {
        let next = self
            .snapshot
            .work_charged
            .checked_add(units)
            .ok_or(ResourceError::Counter)?;
        if next > self.work_bound.min(WORK) {
            self.post_work(next)?;
        } else {
            cache_event!(WorkCharges, lookup(true));
        }
        self.snapshot.work_charged = next;
        Ok(())
    }

    // A single large operation must also pay for all the blocks it spans.
    #[cold]
    fn post_work(&mut self, next: u64) -> Result<(), ResourceError> {
        let pool = self.shared.as_ref().ok_or(ResourceError::Work)?;
        let last = self.work_bound - PARTIAL;
        pool.work
            .fetch_update(Relaxed, Relaxed, |free| free.checked_sub(next - last))
            .map_err(|_free| {
                #[cfg(feature = "cache-stats")]
                self.refusal("work", next - last, _free, 0);
                pool.decline(ResourceError::Work)
            })?;
        cache_event!(WorkCharges, lookup(false));
        self.work_bound = next + PARTIAL;
        Ok(())
    }

    /// Reserve the entire new requested layout while the old layout remains live.
    pub(crate) fn reserve(&mut self, bytes: u64) -> Result<(), ResourceError> {
        let next = self
            .snapshot
            .live_capacity_bytes
            .checked_add(bytes)
            .ok_or(ResourceError::Counter)?;
        if bytes == 0 {
            return Ok(());
        }
        let spare = u64::from(self.spare);
        if bytes <= spare {
            self.spare -= bytes as u32;
        } else if let Some(pool) = &self.shared {
            let extra = bytes - spare;
            let _free = match pool.take(extra) {
                Ok(free) => free,
                Err(_free) => {
                    #[cfg(feature = "cache-stats")]
                    self.refusal("storage", extra, _free, spare);
                    self.shortage(extra)?
                }
            };
            self.spare = 0;
            cache_event!(ManagedStorage, peak(STORAGE - _free + extra));
        } else if next > STORAGE {
            return Err(ResourceError::Storage);
        } else {
            cache_event!(ManagedStorage, peak(next));
        }
        cache_event!(
            ManagedStorage,
            lookup(bytes <= spare || self.shared.is_none())
        );
        self.snapshot.live_capacity_bytes = next;
        self.snapshot.peak_live_capacity_bytes = self.snapshot.peak_live_capacity_bytes.max(next);
        #[cfg(feature = "introspection")]
        if let Some(rows) = &mut self.rows {
            rows.observe_live(next, &mut self.diagnostics);
        }
        Ok(())
    }

    #[cfg(feature = "cache-stats")]
    fn refusal(&self, resource: &'static str, requested: u64, available: u64, local: u64) {
        use crate::cache_stats::scheduler;
        scheduler::update(|s| {
            s.refusals.push(scheduler::Refusal {
                resource,
                provisional: self.tentative(),
                requested,
                available,
                local,
            })
        });
    }

    #[cold]
    fn shortage(&mut self, extra: u64) -> Result<u64, ResourceError> {
        if self.tentative() {
            self.role = Role::Displaced;
            return Err(ResourceError::Storage);
        }
        let pool = self.shared.as_ref().ok_or(ResourceError::Invariant)?;
        if extra > self.remaining_storage() - u64::from(self.spare) {
            return Err(pool.decline(ResourceError::Storage));
        }
        // First look for parked graphs, including those with queued work.
        // Announce pressure only if every remaining graph is executing.
        // Scan again after announcing so a racing return cannot be lost.
        let mut waiting = false;
        let result = 'reserve: loop {
            if let Ok(free) = pool.take(extra) {
                break Ok(free);
            }
            for i in (0..self.owners.len()).rev() {
                match self.owners[i].reclaim() {
                    Ok(false) => continue,
                    Err(e) => break 'reserve Err(e),
                    Ok(true) => drop(self.owners.swap_remove(i)),
                }
                if let Ok(free) = pool.take(extra) {
                    break 'reserve Ok(free);
                }
            }
            if self.owners.is_empty() {
                break Err(pool.decline(ResourceError::Storage));
            }
            if waiting {
                let changed = pool.changed.lock().unwrap();
                *pool.ready.wait_while(changed, |v| !*v).unwrap() = false;
            }
            waiting = true;
            pool.requested.store(extra, Relaxed);
        };
        pool.requested.store(0, Relaxed);
        result
    }

    pub(crate) fn parked(&self) {
        if let Some(pool) = &self.shared {
            pool.signal();
        }
    }

    // Check only at judgment or work-block boundaries. One volunteer
    // per request, even if many evaluators reach a checkpoint together.
    pub(crate) fn yield_to_reader(&mut self) -> bool {
        if self.role == Role::Provisional
            && let Some(pool) = &self.shared
        {
            let wanted = pool.requested.load(Relaxed);
            if wanted != 0
                && wanted & Shared::CLAIMED == 0
                && pool.bytes.load(Relaxed) < wanted
                && pool
                    .requested
                    .compare_exchange(wanted, wanted | Shared::CLAIMED, Relaxed, Relaxed)
                    .is_ok()
            {
                self.role = Role::Displaced;
            }
        }
        self.displaced()
    }

    /// Upper bounds for a private span that cannot interleave other charges.
    /// The span must still publish the exact charges for its completed prefix.
    pub(crate) fn remaining_work(&self) -> u64 {
        WORK - self.snapshot.work_charged
    }

    pub(crate) fn remaining_storage(&self) -> u64 {
        STORAGE - self.snapshot.live_capacity_bytes
    }

    /// Test whether a complete arithmetic plan fits before selecting its algorithm.
    pub(crate) fn has_work_headroom(&self, work: u64) -> bool {
        self.snapshot
            .work_charged
            .checked_add(work)
            .is_some_and(|end| end <= WORK)
    }

    /// Deterministic optional-cache admission check; this does not reserve any
    /// storage. The owner must reserve immediately before attempting allocation.
    pub(crate) fn has_storage_headroom(&self, bytes: u64) -> bool {
        self.snapshot
            .live_capacity_bytes
            .checked_add(bytes)
            .is_some_and(|next| next <= STORAGE)
    }
    /// Call only after the corresponding requested allocation is no longer owned.
    pub(crate) fn release(&mut self, bytes: u64) -> Result<(), ResourceError> {
        self.snapshot.live_capacity_bytes = self
            .snapshot
            .live_capacity_bytes
            .checked_sub(bytes)
            .ok_or(ResourceError::Invariant)?;
        if bytes != 0
            && let Some(pool) = &self.shared
        {
            // Only the reader watches provisional graphs. Keep at most
            // one input buffer's worth of returned scratch per run.
            let refund = bytes + u64::from(self.spare);
            if !self.owners.is_empty() && refund <= READER_BUFFER_BYTES as u64 {
                self.spare = refund as u32;
            } else {
                self.spare = 0;
                pool.refund(refund);
            }
        }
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
        let mut capacity = values.capacity();
        self.grow_logical::<T>(&mut capacity, required, |next| {
            values
                .try_reserve_exact(next - values.len())
                .map_err(|_| ResourceError::Allocation)
        })?;
        // Do not expose allocator slack without a matching reservation.
        if values.capacity() != capacity {
            return Err(ResourceError::Invariant);
        }
        Ok(())
    }

    /// Charge growth of a logical vector of `T` whose charged capacity is
    /// `*capacity`, exactly as `grow_vec` would for a `Vec<T>` of that capacity:
    /// the same doubling, copy charge, reserve, release and allocation event.
    /// `allocate` provides the new capacity physically (or nothing, for storage
    /// that is already reserved); on its failure the new bytes are released and
    /// the old capacity kept. Use this where physical layout differs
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
    /// The first deferred declaration starts one concurrent accounting
    /// interval. All descendants draw from this same run's physical pool.
    pub(crate) fn share(&mut self, lanes: usize) -> Result<(), ResourceError> {
        if self.shared.is_some() {
            return Err(ResourceError::Invariant);
        }
        // The pipeline charges its lane table including one owner per lane.
        self.owners
            .try_reserve_exact(lanes)
            .map_err(|_| ResourceError::Allocation)?;
        self.reserve(Self::POOL_BYTES)?;
        // The reader has installed the first provisional declaration.
        let mut prefix = self.progress;
        prefix.checked_declarations = prefix.checked_declarations.saturating_sub(1);
        self.shared = Some(Arc::new(Shared {
            bytes: AtomicU64::new(self.remaining_storage()),
            work: AtomicU64::new(self.remaining_work()),
            exhausted: AtomicBool::new(false),
            start: (prefix, self.snapshot),
            requested: AtomicU64::new(0),
            changed: Mutex::new(false),
            ready: Condvar::new(),
        }));
        #[cfg(all(
            feature = "cache-stats",
            target_os = "linux",
            target_pointer_width = "64"
        ))]
        if let Some(pool) = &self.shared {
            crate::cache_stats::scheduler::region(Arc::as_ptr(pool), size_of::<Shared>());
        }
        self.work_bound = self.snapshot.work_charged + PARTIAL;
        Ok(())
    }
    const POOL_BYTES: u64 =
        (std::mem::size_of::<Shared>() + 2 * std::mem::size_of::<usize>()) as u64;

    pub(crate) fn watch<T: Reclaim + 'static>(
        &mut self,
        build: impl FnOnce(Self) -> T,
    ) -> Result<Arc<T>, ResourceError> {
        // The owner table is preallocated and charged by the pipeline.
        if self.owners.len() == self.owners.capacity() {
            return Err(ResourceError::Invariant);
        }
        let owner = Arc::new(build(Self {
            role: Role::Provisional,
            ..self.child()
        }));
        self.owners.push(owner.clone());
        Ok(owner)
    }
    pub(crate) fn unwatch(&mut self) {
        self.owners = Vec::new();
        self.return_spare();
    }

    pub(crate) fn return_spare(&mut self) {
        if self.spare != 0
            && let Some(pool) = &self.shared
        {
            pool.bytes
                .fetch_add(u64::from(std::mem::take(&mut self.spare)), Relaxed);
        }
    }

    pub(crate) fn child(&self) -> Self {
        Self {
            shared: self.shared.clone(),
            work_bound: PARTIAL,
            role: self.role,
            ..Self::new()
        }
    }

    pub(crate) fn tentative(&self) -> bool {
        self.role != Role::Required
    }
    pub(crate) fn displaced(&self) -> bool {
        self.role == Role::Displaced
    }

    /// The graph is gone. Undo only the charges since its cold start.
    /// Posted work excludes the private partial block, which can straddle
    /// the checkpoint. Repeated eviction before resumption is a no-op.
    pub(crate) fn displace(&mut self, saved: Snapshot) -> Result<(), ResourceError> {
        let pool = self.shared.as_ref().ok_or(ResourceError::Invariant)?;
        if !self.tentative()
            || saved.live_capacity_bytes != 0
            || saved.work_charged > self.snapshot.work_charged
        {
            return Err(ResourceError::Invariant);
        }
        pool.refund(self.snapshot.live_capacity_bytes);
        let refund = (self.work_bound - PARTIAL).saturating_sub(saved.work_charged);
        pool.work.fetch_add(refund, Relaxed);
        self.work_bound -= refund;
        self.snapshot = saved;
        self.role = Role::Displaced;
        Ok(())
    }

    pub(crate) fn resume(&mut self) {
        debug_assert!(self.displaced());
        self.role = Role::Required;
    }

    // A physical shortage can belong to different tasks under different
    // schedules. Only the prefix preceding the concurrent interval can
    // supply public counters for a failed aggregate reservation.
    pub(crate) fn conflict(&self) -> Option<(Progress, Snapshot)> {
        let pool = self.shared.as_ref()?;
        pool.exhausted.load(Relaxed).then_some(pool.start)
    }

    pub(crate) fn close(&mut self) -> Option<()> {
        if let Some(pool) = &self.shared {
            if Arc::strong_count(pool) != 1
                || pool.bytes.load(Relaxed) != self.remaining_storage()
                || pool.work.load(Relaxed) != WORK - (self.work_bound - PARTIAL)
            {
                return None;
            }
            if !pool.exhausted.load(Relaxed) {
                #[cfg(all(
                    feature = "cache-stats",
                    target_os = "linux",
                    target_pointer_width = "64"
                ))]
                crate::cache_stats::scheduler::region(Arc::as_ptr(pool), 0);
                self.shared = None;
                self.work_bound = WORK;
                self.release(Self::POOL_BYTES).ok()?;
            }
        }
        Some(())
    }

    // A feasible ordering runs each child alone with the parent storage
    // pinned at its fork. Other children do not coexist in this ordering.
    pub(crate) fn merge(&mut self, child: Self, pinned: u64) -> Option<()> {
        // Each child must retire its own allocations exactly once.
        if child.snapshot.live_capacity_bytes != 0
            || !Arc::ptr_eq(self.shared.as_ref()?, child.shared.as_ref()?)
        {
            return None;
        }
        // The shared counter already includes the child's published work.
        // Check the exact combined charge, including both unfinished blocks.
        self.work_bound += child.work_bound - PARTIAL;
        let total = self.snapshot.work_charged + child.snapshot.work_charged;
        if total > WORK || (total > self.work_bound && self.post_work(total).is_err()) {
            self.shared.as_ref()?.exhausted.store(true, Relaxed);
        }
        self.snapshot.work_charged = total.min(WORK);
        if child.displaced() {
            self.role = Role::Displaced;
        }
        let peak = pinned + child.snapshot.peak_live_capacity_bytes;
        if peak > STORAGE {
            self.shared.as_ref()?.decline(ResourceError::Storage);
        }
        self.snapshot.peak_live_capacity_bytes = self
            .snapshot
            .peak_live_capacity_bytes
            .max(peak.min(STORAGE));
        Some(())
    }
}

#[test]
fn vector_growth_reserves_before_replacing_and_releases_after_use() {
    let mut b = Budget::new();
    let mut values = Vec::<u32>::new();
    b.grow_vec(&mut values, 4).unwrap();
    values.extend(0..4);
    let old = b.snapshot().live_capacity_bytes;
    assert_eq!(old, 8 * 4);
    // One byte short of fitting both the old and new buffers.
    let hold = b.remaining_storage() - (2 * old - 1);
    b.reserve(hold).unwrap();
    assert_eq!(b.grow_vec(&mut values, 9), Err(ResourceError::Storage));
    assert_eq!(values.capacity(), 8);
    assert_eq!(b.snapshot().live_capacity_bytes, hold + old);
    b.release(hold).unwrap();
    b.grow_vec(&mut values, 9).unwrap();
    assert_eq!(values, [0, 1, 2, 3]);
    assert_eq!(b.snapshot().live_capacity_bytes, 2 * old);
    release_vec(values, &mut b).unwrap();
    assert_eq!(b.snapshot().live_capacity_bytes, 0);
}

#[test]
fn nested_work_adds_without_summing_scratch_peaks() {
    let mut reader = Budget::new();
    reader.share(0).unwrap();
    let mut b = reader.child();
    b.reserve(100).unwrap();
    b.release(90).unwrap();
    for (size, peak) in [(20, 100), (120, 130), (30, 130)] {
        let mut other = b.child();
        other.reserve(size).unwrap();
        other.release(size).unwrap();
        other.charge_work(3).unwrap();
        b.reserve(10).unwrap();
        b.release(10).unwrap();
        b.charge_work(7).unwrap();
        b.merge(other, 10).unwrap();
        assert_eq!(b.snapshot().peak_live_capacity_bytes, peak);
    }
    assert_eq!(b.snapshot().work_charged, 30);
    assert_eq!(b.snapshot().live_capacity_bytes, 10);
}

#[test]
fn reader_scratch_returns_to_the_same_pool_at_any_fork_depth() {
    struct Owner(std::sync::Mutex<Option<Budget>>);
    impl Reclaim for Owner {
        fn reclaim(&self) -> Result<bool, ResourceError> {
            self.0
                .lock()
                .unwrap()
                .take()
                .unwrap()
                .displace(Snapshot::default())
                .map(|()| true)
        }
    }
    fn nested(b: &mut Budget, depth: usize, bytes: u64) {
        if depth == 0 {
            b.reserve(bytes).unwrap();
            b.release(bytes).unwrap();
        } else {
            let mut child = b.child();
            nested(&mut child, depth - 1, bytes);
            b.merge(child, 0).unwrap();
        }
    }

    let mut reader = Budget::new();
    reader.share(24).unwrap();
    let owner = reader
        .watch(|b| Owner(std::sync::Mutex::new(Some(b))))
        .unwrap();
    let mut lane = owner.0.lock().unwrap().take().unwrap();
    let available = reader.remaining_storage();
    let free = || lane.shared.as_ref().unwrap().bytes.load(Relaxed);
    for size in [1024, 512, 1024] {
        reader.reserve(size).unwrap();
        reader.release(size).unwrap();
        assert_eq!(free(), available - 1024);
        assert_eq!(reader.remaining_storage(), available);
    }
    reader.return_spare();
    nested(&mut lane, 4, available);
    assert_eq!(lane.snapshot().peak_live_capacity_bytes, available);

    // Reclaim one byte from the worker. The rest of the request fits
    // only if the reader also consumes its own outstanding reservation.
    lane.reserve(1).unwrap();
    *owner.0.lock().unwrap() = Some(lane);
    reader.reserve(1024).unwrap();
    reader.release(1024).unwrap();
    reader.reserve(available).unwrap();
    assert!(owner.0.lock().unwrap().is_none());
    reader.release(available).unwrap();
    reader.unwatch();
    reader.close().unwrap();
    assert!(reader.conflict().is_none());
}

#[test]
fn one_owner_can_use_all_unclaimed_capacity() {
    let mut b = Budget::new();
    b.charge_work(1).unwrap();
    b.share(0).unwrap();
    let mut first = b.child();
    let mut second = b.child();
    let bytes = b.remaining_storage();
    let big = bytes * 3 / 4;
    first.reserve(big).unwrap();
    second.reserve(bytes - big).unwrap();
    first.charge_work(WORK - 2).unwrap();
    second.charge_work(1).unwrap();
    first.release(big).unwrap();
    second.release(bytes - big).unwrap();
    b.merge(first, Budget::POOL_BYTES).unwrap();
    b.merge(second, Budget::POOL_BYTES).unwrap();
    b.close().unwrap();
    assert_eq!(b.conflict(), None);
    assert_eq!(
        b.snapshot(),
        Snapshot {
            work_charged: WORK,
            live_capacity_bytes: 0,
            peak_live_capacity_bytes: big + Budget::POOL_BYTES
        }
    );
}

#[test]
fn released_peaks_do_not_exhaust_the_pool() {
    for overlap in [false, true] {
        let mut b = Budget::new();
        b.share(0).unwrap();
        let mut left = b.child();
        let mut right = b.child();
        let half = b.remaining_storage() / 2 + 1;
        left.reserve(half).unwrap();
        if overlap {
            assert_eq!(right.reserve(half), Err(ResourceError::Storage));
            assert_eq!(right.snapshot(), Snapshot::default());
            assert!(b.conflict().is_some());
        }
        left.release(half).unwrap();
        right.reserve(half).unwrap();
        right.release(half).unwrap();
        assert_eq!(b.conflict().is_some(), overlap);
        b.merge(left, Budget::POOL_BYTES).unwrap();
        b.merge(right, Budget::POOL_BYTES).unwrap();
        b.close().unwrap();
        assert_eq!(
            b.snapshot().peak_live_capacity_bytes,
            half + Budget::POOL_BYTES
        );
        assert_eq!(b.conflict().is_some(), overlap);
    }
}

#[test]
fn work_blocks_are_local_but_the_last_unit_is_global() {
    for extra in [0, 1] {
        let mut reader = Budget::new();
        reader.charge_work(WORK - 2 * WORK_BLOCK).unwrap();
        reader.share(0).unwrap();
        let mut lane = reader.child();
        let mut child = lane.child();
        for _ in 0..PARTIAL {
            lane.charge_work(1).unwrap();
            child.charge_work(1).unwrap();
        }
        let available = || reader.shared.as_ref().unwrap().work.load(Relaxed);
        assert_eq!(available(), 2 * WORK_BLOCK);
        lane.merge(child, 0).unwrap();
        assert_eq!(available(), 2);
        reader.charge_work(2 + extra).unwrap();
        reader.merge(lane, 0).unwrap();
        reader.close().unwrap();
        assert_eq!(reader.conflict().is_some(), extra != 0);
        assert_eq!(reader.snapshot().work_charged, WORK);
    }
}
