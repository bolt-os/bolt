// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// SPDX-FileCopyrightText:  2022-2026 xvanc <xvanc@trpn.cc>
// SPDX-FileCopyrightText:  2006-2009 YAMAMOTO Takashi
//
// Based mainly on the paper by Jeff Bonwick and Jonathan Adams, "Magazines and Vmem: Extending
// the Slab Allocator to Many CPUs and Arbitrary Resources", with reference to the implementation
// in NetBSD ($NetBSD: subr_vmem.c,v 1.108 2022/05/31 08:43:16 andvar Exp $).

#![doc = include_str!("../README.md")]
#![cfg_attr(not(test), no_std)]
#![warn(clippy::pedantic)]
#![allow(clippy::must_use_candidate)]

use core::{
    cmp, ptr,
    sync::atomic::{AtomicPtr, Ordering},
};

use sync::mutex::{Mutex, RawLock};

mod allocation_table;
mod segment_list;

use self::{
    allocation_table::AllocationTable,
    segment_list::{LinkedListLink, SegmentList, SegmentQueue},
};

const NUM_FREE_LISTS: usize = usize::BITS as usize;
const NUM_HASH_BUCKETS: usize = 16;
const NUM_STATIC_BTS: usize = 4096;

fn freelist_for_size(size: usize) -> usize {
    NUM_FREE_LISTS - size.leading_zeros() as usize - 1
}

/// Bootstrap the vmem system
///
/// # Safety
///
/// This function must only be called once.
#[allow(clippy::needless_range_loop)]
pub unsafe fn bootstrap() {
    // Init the list of static boundary tags.
    for i in 0..NUM_STATIC_BTS {
        // SAFETY: Called once, before any arena is used, so nothing else touches the storage.
        unsafe {
            let bt = ptr::addr_of_mut!(STATIC_BOUNDARY_TAG_STORAGE[i]);
            (*bt).segment_queue_link.next = STATIC_BOUNDARY_TAGS.load(Ordering::Relaxed);
            STATIC_BOUNDARY_TAGS.store(bt, Ordering::Relaxed);
        }
    }
}

/// Align to the next multiple of `align` which is greater-than or equal-to `x`
///
/// `align` must be a power-of-two.
const fn pow2_align_up(x: usize, align: usize) -> usize {
    debug_assert!(align.is_power_of_two(), "`align` must be a power-of-two");
    (x.wrapping_neg() & align.wrapping_neg()).wrapping_neg()
}

/// Checks if the range `start ..= end` crosses a multiple of `align`
///
/// `align` must be a power-of-two.
const fn pow2_crosses_boundary(start: usize, end: usize, align: usize) -> bool {
    debug_assert!(
        align == 0 || align.is_power_of_two(),
        "`align` must be a power-of-two"
    );
    (start ^ end) & align.wrapping_neg() != 0
}

#[derive(Debug)]
pub enum Error {
    OutOfMemory,
    OutOfTags,
}

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum BtKind {
    #[default]
    Span,
    SpanImported,
    Free,
    Used,
}

/// Boundary Tag
///
/// A boundary tag is allocated for each span and each free or used segment within each span.
#[derive(Debug, Default)]
struct Bt {
    kind: BtKind,
    base: usize,
    size: usize,

    /// Segment List Link
    ///
    /// Each boundary tag is linked into a list of all span/segments owned by an arena.
    segment_list_link: LinkedListLink,

    /// Segment Queue Link
    ///
    /// Based on the segment's type, the boundary tag is also linked into one of two "queues":
    ///
    /// - [`Free`](BtKind::Free) tags are linked into a power-of-two freelist based on their size.
    ///
    /// - [`Used`][BtKind::Used] tags are linked into an allocation hash table for easy lookup
    ///   when freed.
    segment_queue_link: LinkedListLink,
}

/// Boundary Tag Allocation
impl Bt {
    /// Allocate a new boundary tag
    fn alloc(base: usize, size: usize, kind: BtKind) -> Result<*mut Bt> {
        let bt = alloc_static_bt()?;
        // SAFETY: The pool handed `bt` to us alone, and it points into the static storage.
        unsafe {
            *bt = Bt::new(base, size, kind);
        }
        Ok(bt)
    }

    /// Free a boundary tag
    unsafe fn free(bt: *mut Bt) {
        // SAFETY: The caller passes a tag from `Bt::alloc`, which came from the static pool.
        unsafe { free_static_bt(bt) };
    }
}

impl Bt {
    /// Create a new boundary tag
    const fn new(base: usize, size: usize, kind: BtKind) -> Bt {
        Self {
            kind,
            base,
            size,
            segment_list_link: LinkedListLink::new(),
            segment_queue_link: LinkedListLink::new(),
        }
    }

    /// Returns `true` if this boundary tag is a span marker.
    const fn is_span(&self) -> bool {
        matches!(self.kind, BtKind::Span | BtKind::SpanImported)
    }

    /// Check if a segment can satisfy an allocation
    ///
    /// If successful, returns the offset into the segment at which an allocation respecting
    /// the given constraints could be made.
    ///
    /// # Panics
    ///
    /// The caller must have already checked that the span is large enough to potentially
    /// satisfy the allocation.
    fn can_satisfy(&self, layout: &Layout) -> Option<usize> {
        // Align up while respecting `phase`.
        const fn pow2_align_up_phase(start: usize, align: usize, phase: usize) -> usize {
            pow2_align_up(start - phase, align) + phase
        }

        debug_assert!(matches!(self.kind, BtKind::Free));
        debug_assert!(
            self.size >= layout.size,
            "sanity: `can_satisfy` called on insufficiently-sized tag"
        );

        // I don't fully understand why this works, thank you NetBSD <3

        let mut start = self.base;
        let mut end = self.base + self.size - 1;

        start = cmp::max(start, layout.minaddr);
        end = cmp::min(end, layout.maxaddr);
        if start > end {
            return None;
        }

        start = pow2_align_up_phase(start, layout.align, layout.phase);
        if start < self.base {
            start += layout.align;
        }

        if pow2_crosses_boundary(start, start + layout.size - 1, layout.nocross) {
            start = pow2_align_up_phase(start, layout.nocross, layout.phase);
        }

        if start <= end && end - start >= layout.size - 1 {
            Some(start - self.base)
        } else {
            None
        }
    }
}

static mut STATIC_BOUNDARY_TAG_STORAGE: [Bt; NUM_STATIC_BTS] = {
    const UNINIT: Bt = Bt::new(0, 0, BtKind::Span);
    [UNINIT; NUM_STATIC_BTS]
};

static STATIC_BOUNDARY_TAGS: AtomicPtr<Bt> = AtomicPtr::new(ptr::null_mut());

fn alloc_static_bt() -> Result<*mut Bt> {
    let mut bt;
    loop {
        bt = STATIC_BOUNDARY_TAGS.load(Ordering::Relaxed);
        if bt.is_null() {
            break Err(Error::OutOfTags);
        }
        // SAFETY: `bt` points into the static storage, so the memory is always valid.
        // XXX: Not sound under concurrency: another thread can pop `bt` and push it back between
        // the load and this read, so the read races with that push's write, and the exchange
        // below can succeed with a stale `new_head` (the ABA problem). Fine while one arena is
        // used at a time; the pool is to be replaced.
        let new_head = unsafe { (*bt).segment_queue_link.next };
        if STATIC_BOUNDARY_TAGS
            .compare_exchange_weak(bt, new_head, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            break Ok(bt);
        }
        core::hint::spin_loop();
    }
}

unsafe fn free_static_bt(bt: *mut Bt) {
    debug_assert!(!bt.is_null(), "sanity: freeing null tag");

    loop {
        let old_head = STATIC_BOUNDARY_TAGS.load(Ordering::Relaxed);
        // SAFETY: The caller gives back a tag from the pool, which no one else uses now.
        unsafe { (*bt).segment_queue_link.next = old_head };
        if STATIC_BOUNDARY_TAGS
            .compare_exchange_weak(old_head, bt, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            break;
        }
        core::hint::spin_loop();
    }
}

#[derive(Debug)]
struct FreeLists {
    lists: [SegmentQueue; NUM_FREE_LISTS],
}

impl FreeLists {
    unsafe fn insert(&mut self, bt: *mut Bt) {
        // SAFETY: The caller passes a live free tag that's on no free list.
        unsafe { self.lists[freelist_for_size((*bt).size)].insert_head(bt) };
    }

    unsafe fn remove(&mut self, bt: *mut Bt) {
        // SAFETY: The caller passes a live tag on the free list for its size.
        unsafe { self.lists[freelist_for_size((*bt).size)].remove(bt) };
    }
}

/// Layout of a constrained allocation
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    size: usize,
    align: usize,
    phase: usize,
    nocross: usize,
    minaddr: usize,
    maxaddr: usize,
}

impl Layout {
    /// Create a new layout describing a region of `size` bytes.
    ///
    /// # Panics
    ///
    /// This function will panic if `size` is `0`.
    pub const fn new(size: usize) -> Layout {
        assert!(size > 0, "`size` must be greater than zero");
        Self {
            size,
            align: 0,
            phase: 0,
            nocross: 0,
            minaddr: 0,
            maxaddr: usize::MAX,
        }
    }

    /// Request an allocation aligned to a specific boundary
    ///
    /// # Panics
    ///
    /// `align` must be a nonzero power-of-two.
    #[must_use]
    pub const fn align(mut self, align: usize) -> Layout {
        assert!(align.is_power_of_two(), "`align` must be a power-of-two");
        assert!(
            self.nocross == 0 || align >= self.nocross,
            "`align` must be greater-than or equal-to `nocross`"
        );
        self.align = align;
        self
    }

    /// Specify a specific offset from the layout's alignment
    #[must_use]
    pub const fn phase(mut self, phase: usize) -> Layout {
        self.phase = phase;
        self
    }

    /// Specify a specific boundary which the allocation must not cross.
    ///
    /// The region described by this layout will not cross a `nocross`-aligned boundary.
    ///
    /// # Panics
    ///
    /// `nocross` must be a power-of-two
    #[must_use]
    pub const fn nocross(mut self, nocross: usize) -> Layout {
        assert!(
            nocross >= self.size,
            "`nocross` must be greater-than or equal-to `size`"
        );
        self.nocross = nocross;
        self
    }

    /// Specify a range which the allocation must be made within
    ///
    /// # Panics
    ///
    /// The end of `range` must be greater than the beginning.
    #[must_use]
    pub const fn within(mut self, range: core::ops::RangeInclusive<usize>) -> Layout {
        assert!(
            *range.start() <= *range.end(),
            "`minaddr` must be less-than or equal-to `maxaddr`"
        );
        self.minaddr = *range.start();
        self.maxaddr = *range.end();
        self
    }

    #[inline]
    pub const fn get_size(&self) -> usize {
        self.size
    }

    #[inline]
    pub const fn get_align(&self) -> usize {
        self.align
    }

    #[inline]
    pub const fn get_phase(&self) -> usize {
        self.phase
    }

    #[inline]
    pub const fn get_nocross(&self) -> usize {
        self.nocross
    }

    #[inline]
    pub const fn get_minaddr(&self) -> usize {
        self.minaddr
    }

    #[inline]
    pub const fn get_maxaddr(&self) -> usize {
        self.maxaddr
    }

    /// Round the size and alignment of this layout to `quantum`.
    fn quantum_align(&mut self, quantum: usize) {
        debug_assert!(
            quantum.is_power_of_two(),
            "sanity: quantum is not a power-of-two"
        );
        self.size = cmp::max(quantum, self.size);
        self.align = cmp::max(quantum, self.align);
    }
}

/// Allocation Strategy
#[repr(u32)]
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub enum AllocStrategy {
    /// Best Fit
    ///
    /// This strategy searches the freelist for the smallest segment which can satisfy the request.
    BestFit = 0,
    /// Instant Fit
    ///
    /// This strategy searches the freelist for the next power-of-two which is greater-than or
    /// equal-to the size of the request. Any segment on this list is guaranteed to be large
    ///  enough to satisfy the request.
    #[default]
    InstantFit,
    /// Next Fit
    ///
    /// This strategy ignores the freelist and instead searches the arena for the next segment
    /// after the one previously allocated. This strategy is particularly useful for resources
    /// such as process IDs, to cycle through all available IDs before recycling old ones.
    NextFit,
}

/// Whether a call may wait for resources to become available.
///
/// An arena never waits itself: it passes this on to whatever supplies it, its [`Source`], and
/// calls that with its lock released, so a supplier that waits doesn't hold the arena up.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wait {
    /// The supplier may block until resources are available.
    Wait,
    /// The supplier must fail at once instead of blocking.
    NoWait,
}

/// Types from which a [`Vmem`] arena can import spans.
///
/// # Safety
pub unsafe trait Source: Send + Sync {
    /// Import a span from this source, waiting for one if `wait` allows.
    ///
    /// # Errors
    ///
    /// Returns [`Err`] if no resources are available, and `wait` doesn't allow waiting or
    /// waiting didn't help.
    fn import(&self, size: usize, wait: Wait) -> Result<usize>;

    /// Release a segment back to its source
    ///
    /// # Safety
    ///
    /// The segment `base .. base + size` must have been previously allocated by a call to
    /// [`import()`](Source::import) on the same source.
    unsafe fn release(&self, base: usize, size: usize);
}

// SAFETY: `import` hands out a segment allocated from the arena, and `release` frees one, as
// the trait requires.
unsafe impl<L: RawLock + Send + Sync> Source for Vmem<'_, '_, L> {
    fn import(&self, size: usize, wait: Wait) -> Result<usize> {
        self.alloc(size, AllocStrategy::BestFit, wait)
    }

    unsafe fn release(&self, base: usize, size: usize) {
        // SAFETY: The caller releases a segment `import` returned, which `alloc` allocated.
        unsafe { self.free(base, size) };
    }
}

/// Vmem Arena
///
/// See [the crate-level documentation](crate) for more information. `L` is the lock around the
/// arena's state, so the arena works with whatever lock its user has: a spin lock or a sleeping
/// lock in a kernel, say.
pub struct Vmem<'name, 'src, L: RawLock> {
    name: &'name str,
    quantum: usize,
    source: Option<&'src dyn Source>,
    l: Mutex<VmemInner, L>,
}

/// The inner, locked portion of a [`Vmem`] arena
struct VmemInner {
    segment_list: SegmentList,
    allocation_table: AllocationTable,
    freelist: FreeLists,
    /// Where next fit starts looking: the end of the latest allocation.
    next_fit: usize,
    bytes_total: usize,
    bytes_allocated: usize,
}

// SAFETY: The boundary tags the pointers lead to belong to the arena, and are only reached
// through its locked state, from whichever thread holds the lock.
unsafe impl Send for VmemInner {}

impl<'name, 'src, L: RawLock> Vmem<'name, 'src, L> {
    /// Create a new arena, whose state is guarded by `lock`, which must be free.
    ///
    /// # Panics
    ///
    /// `quantum` must be a power-of-two.
    #[allow(clippy::must_use_candidate)]
    pub const fn new(
        name: &'name str,
        quantum: usize,
        source: Option<&'src dyn Source>,
        lock: L,
    ) -> Self {
        Self::new_inner(name, quantum, source, lock)
    }

    /// Create a new arena with an initial span
    ///
    /// # Errors
    ///
    /// This function errors only if resources cannot be allocated to describe the new span.
    ///
    /// # Panics
    ///
    /// `quantum` must be a power-of-two.
    pub fn with_span(
        name: &'name str,
        quantum: usize,
        source: Option<&'src dyn Source>,
        lock: L,
        base: usize,
        size: usize,
    ) -> Result<Self> {
        let vmem = Self::new_inner(name, quantum, source, lock);
        vmem.add(base, size)?;
        Ok(vmem)
    }
}

impl<'name, 'src, L: RawLock> Vmem<'name, 'src, L> {
    #[allow(clippy::must_use_candidate)]
    const fn new_inner(
        name: &'name str,
        quantum: usize,
        source: Option<&'src dyn Source>,
        lock: L,
    ) -> Self {
        assert!(
            quantum.is_power_of_two(),
            "`quantum` must be a power-of-two"
        );
        let inner = VmemInner {
            allocation_table: AllocationTable::new(),
            freelist: FreeLists {
                lists: [SegmentQueue::EMPTY; NUM_FREE_LISTS],
            },
            segment_list: SegmentList::new(),
            next_fit: 0,
            bytes_total: 0,
            bytes_allocated: 0,
        };
        Self {
            name,
            quantum,
            source,
            l: Mutex::from_raw(lock, inner),
        }
    }
}

impl<L: RawLock> Vmem<'_, '_, L> {
    #[track_caller]
    fn alloc_constrained_inner(
        &self,
        mut layout: Layout,
        mut strategy: AllocStrategy,
        wait: Wait,
    ) -> Result<usize> {
        layout.quantum_align(self.quantum);

        let mut l = self.l.lock();

        // Select a segment from which to allocate.
        #[allow(clippy::never_loop)]
        let (bt, alloc_offset) = loop {
            let opt = match strategy {
                AllocStrategy::BestFit => l.choose_best_fit(&layout),
                AllocStrategy::InstantFit => l.choose_instant_fit(&layout),
                AllocStrategy::NextFit => l.choose_next_fit(&layout),
            };

            if let Some(bt) = opt {
                break bt;
            }

            // If Instant Fit didn't work, fall back to Best Fit.
            if strategy == AllocStrategy::InstantFit {
                strategy = AllocStrategy::BestFit;
                continue;
            }

            // If we have a source, import from it, without holding the lock: the source may
            // wait, and may be slow.
            if let Some(source) = self.source {
                let size = (0x1000 * 64).max(layout.size); // ?????
                drop(l);
                let imported = source.import(size, wait);
                l = self.l.lock();
                if let Ok(base) = imported {
                    l.add(base, size, BtKind::SpanImported)?;
                    continue;
                }
            }

            return Err(Error::OutOfMemory);
        };

        // Ensure spooky events have not occurred.
        debug_assert!(!bt.is_null(), "sanity: allocated null tag");

        // SAFETY: `bt` is a live free tag of this arena, chosen under the lock, which is still
        // held.
        unsafe {
            // Remove the segment from the free list.
            l.freelist.remove(bt);

            // Split the segment up if needed.
            if let Err(err) = l.split(bt, alloc_offset, layout.size) {
                l.freelist.insert(bt);
                return Err(err);
            }
            (*bt).kind = BtKind::Used;

            // Insert the segment into the allocation table.
            l.allocation_table.insert(bt);
            l.next_fit = (*bt).base.saturating_add((*bt).size);

            l.bytes_allocated += layout.size;

            Ok((*bt).base)
        }
    }

    /// Returns the name of this arena.
    #[inline]
    pub fn name(&self) -> &str {
        self.name
    }

    /// Returns the total number of bytes managed by the arena
    #[inline]
    pub fn capacity(&self) -> usize {
        self.l.lock().bytes_total
    }

    /// Returns the total number of bytes currently allocated from the arena
    #[inline]
    pub fn capacity_used(&self) -> usize {
        self.l.lock().bytes_allocated
    }

    /// Returns the total number of bytes in the arena available for allocation
    #[inline]
    pub fn capacity_free(&self) -> usize {
        let l = self.l.lock();
        l.bytes_total - l.bytes_allocated
    }

    /// Add a span to this arena
    ///
    /// # Errors
    ///
    /// This function errors only if resources cannot be allocated to describe the new span.
    pub fn add(&self, base: usize, size: usize) -> Result<()> {
        self.l.lock().add(base, size, BtKind::Span)
    }

    /// Allocate `size` bytes from this arena.
    ///
    /// If the arena has no room, it imports a span from its source, which may wait for one if
    /// `wait` allows.
    ///
    /// # Errors
    ///
    /// This function errors if the requested allocation cannot be satisfied by this arena.
    pub fn alloc(&self, size: usize, strategy: AllocStrategy, wait: Wait) -> Result<usize> {
        self.alloc_constrained(Layout::new(size).align(self.quantum), strategy, wait)
    }

    /// Free a segment allocated by [`alloc()`](Vmem::alloc)
    ///
    /// # Safety
    ///
    /// The segment must have previously been allocated by a call to [`alloc()`](Vmem::alloc).
    ///
    /// # Panics
    ///
    /// This function panics if the segment cannot be found in the allocation hash table.
    pub unsafe fn free(&self, base: usize, size: usize) {
        // SAFETY: The caller frees a segment `alloc` returned, which `alloc_constrained` made.
        unsafe { self.free_constrained(base, size) };
    }

    /// Allocate a segment which respects the constraints of `layout`.
    ///
    /// If the arena has no room, it imports a span from its source, which may wait for one if
    /// `wait` allows.
    ///
    /// # Errors
    ///
    /// This function errors if the requested allocation cannot be satisfied by this arena.
    #[track_caller]
    pub fn alloc_constrained(
        &self,
        layout: Layout,
        strategy: AllocStrategy,
        wait: Wait,
    ) -> Result<usize> {
        self.alloc_constrained_inner(layout, strategy, wait)
    }

    /// Free a segment allocated by [`alloc_constrained()`](Vmem::alloc_constrained)
    ///
    /// # Safety
    ///
    /// The segment must have previously been allocated by a call to
    /// [`alloc_constrained()`](Vmem::alloc_constrained).
    ///
    /// # Panics
    ///
    /// This function panics if a matching segment cannot be found in the allocation table.
    pub unsafe fn free_constrained(&self, base: usize, size: usize) {
        let mut l = self.l.lock();

        // Find the tag for the allocation.
        // If it doesn't exist this is very likely a double-free.
        let bt = l
            .allocation_table
            .find(base)
            .expect("freed tag not in allocation table");

        let (mut free_bts, mut release_span) = ([ptr::null_mut(); 2], ptr::null_mut());

        'b: {
            // SAFETY: `bt` is the live tag of the allocation being freed, and its neighbors are
            // live tags of the same arena, all reached under the arena's lock.
            unsafe {
                let alloc_size = cmp::max(self.quantum, size);

                // The sizes should match up, otherwise this is very likely
                // a double-free. Since a tag was found for the address this
                // also likely means memory corruption has occurred.
                assert!(
                    (*bt).size == alloc_size,
                    "freed size does not match allocation"
                );

                l.allocation_table.remove(bt);
                l.bytes_allocated -= alloc_size;

                let (prev, next) = l.merge(bt);

                // Check if the entire span is now free.
                if (*prev).is_span() && (next.is_null() || (*next).is_span()) {
                    // If the span was imported release it back to its source.
                    if (*prev).kind == BtKind::SpanImported {
                        // Remove the span marker and the now free segment from the
                        // arena's segment list.
                        l.segment_list.remove(prev);
                        l.segment_list.remove(bt);
                        l.bytes_total -= (*prev).size;

                        release_span = prev;
                        free_bts[0] = prev;
                        free_bts[1] = bt;
                        break 'b;
                    }
                }

                (*bt).kind = BtKind::Free;
                l.freelist.insert(bt);
            }
        }

        // Release the lock before freeing everything.
        drop(l);

        // SAFETY: The span and both tags were taken off every list above, under the lock, so
        // nothing else reaches them; the span came from `source`, which must be set to have
        // imported it.
        unsafe {
            if !release_span.is_null() {
                // We must have a source if we have an imported span.
                self.source
                    .expect("have imported span with no source")
                    .release((*release_span).base, (*release_span).size);
            }
            if !free_bts[0].is_null() {
                Bt::free(free_bts[0]);
                Bt::free(free_bts[1]);
            }
        }
    }
}

impl VmemInner {
    fn choose_instant_fit(&mut self, layout: &Layout) -> Option<(*mut Bt, usize)> {
        // By rounding `layout.size` to the next power-of-two >= itself, we start with
        // the first free list which is guaranteed to have segments large enough to
        // satisfy the allocation.
        let first = freelist_for_size(layout.size.next_power_of_two());
        for list in &mut self.freelist.lists[first..] {
            if !list.head.is_null() {
                // SAFETY: Tags on the free lists are live tags of this arena.
                if let Some(offset) = unsafe { (*list.head).can_satisfy(layout) } {
                    return Some((list.head, offset));
                }
            }
        }
        None
    }

    fn choose_best_fit(&mut self, layout: &Layout) -> Option<(*mut Bt, usize)> {
        let first = freelist_for_size(layout.size);
        for list in &mut self.freelist.lists[first..] {
            let mut bt = list.head;
            while !bt.is_null() {
                // SAFETY: Tags on the free lists are live tags of this arena.
                unsafe {
                    if let Some(offset) = (*bt).can_satisfy(layout) {
                        return Some((bt, offset));
                    }
                    bt = (*bt).segment_queue_link.next;
                }
            }
        }
        None
    }

    fn choose_next_fit(&mut self, layout: &Layout) -> Option<(*mut Bt, usize)> {
        // Search from the end of the latest allocation to the end of the arena first, then
        // wrap around and search all of it.
        let mut after = *layout;
        after.minaddr = cmp::max(after.minaddr, self.next_fit);
        self.choose_first_fit(&after)
            .or_else(|| self.choose_first_fit(layout))
    }

    /// Returns the lowest free segment that can satisfy `layout`, and the offset into it.
    fn choose_first_fit(&self, layout: &Layout) -> Option<(*mut Bt, usize)> {
        let mut bt = self.segment_list.head;
        while !bt.is_null() {
            // SAFETY: Tags on the segment list are live tags of this arena.
            unsafe {
                if (*bt).kind == BtKind::Free && (*bt).size >= layout.size {
                    if let Some(offset) = (*bt).can_satisfy(layout) {
                        return Some((bt, offset));
                    }
                }
                bt = (*bt).segment_list_link.next;
            }
        }
        None
    }

    fn add(&mut self, base: usize, size: usize, span_kind: BtKind) -> Result<()> {
        let span = Bt::alloc(base, size, span_kind)?;
        let free = Bt::alloc(base, size, BtKind::Free)?;
        // SAFETY: Both tags are fresh from the pool, on no list yet.
        unsafe {
            self.segment_list.insert_ordered_span(span, free);
            self.freelist.insert(free);
        }
        self.bytes_total += size;

        Ok(())
    }

    unsafe fn split(&mut self, bt: *mut Bt, offset: usize, size: usize) -> Result<()> {
        assert!(!bt.is_null());
        // SAFETY: The caller passes a live tag of this arena, taken off the free list, and the
        // new tags are fresh from the pool.
        unsafe {
            // `can_satisfy` shouldn't return an insufficiently-sized tag
            assert!((*bt).size >= offset + size);

            let bt_base = (*bt).base;
            let bt_size = (*bt).size;
            let rem_front = offset;
            let rem_back = bt_size - offset - size;

            (*bt).base += offset;
            (*bt).size = size;

            if rem_front > 0 {
                let free = Bt::alloc(bt_base, rem_front, BtKind::Free)?;
                self.segment_list.insert_ordered(free);
                self.freelist.insert(free);
            }

            if rem_back > 0 {
                let free = Bt::alloc(bt_base + offset + size, rem_back, BtKind::Free)?;
                self.segment_list.insert_ordered(free);
                self.freelist.insert(free);
            }
        }

        Ok(())
    }

    /// Attempt to merge neighbors into `bt`.
    ///
    /// Returns the new `prev` and `next` pointers, which will have already been updated in `bt`.
    unsafe fn merge(&mut self, bt: *mut Bt) -> (*mut Bt, *mut Bt) {
        debug_assert!(!bt.is_null());
        // SAFETY: The caller passes a live, non-span tag of this arena; its neighbors on the
        // segment list are live tags of the same arena.
        unsafe {
            debug_assert!(!matches!((*bt).kind, BtKind::Span | BtKind::SpanImported));

            let mut prev = (*bt).segment_list_link.prev;
            let mut next = (*bt).segment_list_link.next;

            // Any non-span tag should always be preceded by at least a span tag.
            debug_assert!(!prev.is_null());

            if (*prev).kind == BtKind::Free && (*prev).base + (*prev).size == (*bt).base {
                (*bt).base = (*prev).base;
                (*bt).size += (*prev).size;
                let old = prev;
                prev = (*prev).segment_list_link.prev;
                self.freelist.remove(old);
                self.segment_list.remove(old);
                Bt::free(old);
            }

            if !next.is_null()
                && (*next).kind == BtKind::Free
                && (*bt).base + (*bt).size == (*next).base
            {
                (*bt).size += (*next).size;
                let old = next;
                next = (*next).segment_list_link.next;
                self.freelist.remove(old);
                self.segment_list.remove(old);
                Bt::free(old);
            }

            (prev, next)
        }
    }
}

impl<L: RawLock> Drop for Vmem<'_, '_, L> {
    fn drop(&mut self) {
        let l = self.l.lock();
        assert!(
            l.allocation_table.is_empty(),
            "dropping arena with live allocations"
        );
        let mut bt = l.segment_list.head;
        while !bt.is_null() {
            let ptr = bt;
            // SAFETY: The arena is being dropped and has no allocations, so every tag on its
            // segment list is its own, and nothing else reaches them.
            unsafe {
                bt = (*bt).segment_list_link.next;
                Bt::free(ptr);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex as StdMutex, MutexGuard, Once};

    use sync::{Env, mutex::spin::SpinLock};

    use super::{AllocStrategy, Error, Layout, Vmem, Wait};

    /// The host has no levels to raise.
    struct HostEnv;

    // SAFETY: Nothing interrupts a host thread to run other code on it, so no thread can take a
    // lock its own holder holds.
    unsafe impl Env for HostEnv {
        type Level = ();
        type Held = ();

        fn enter(_level: ()) {}
    }

    type Arena<'src> = Vmem<'static, 'src, SpinLock<HostEnv>>;

    /// Sets up the tag pool once, and runs the tests one at a time: the pool is global, and
    /// isn't safe to share between arenas used at once (see `alloc_static_bt`).
    fn setup() -> MutexGuard<'static, ()> {
        static BOOTSTRAP: Once = Once::new();
        static SERIAL: StdMutex<()> = StdMutex::new(());
        let guard = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: `Once` runs it once, before any arena is used.
        BOOTSTRAP.call_once(|| unsafe { super::bootstrap() });
        guard
    }

    fn arena(base: usize, size: usize, quantum: usize) -> Arena<'static> {
        Vmem::with_span("test", quantum, None, SpinLock::new(()), base, size).unwrap()
    }

    #[test]
    fn alloc_and_free() {
        let _serial = setup();
        let arena = arena(0x1000, 0x10000, 1);
        assert_eq!(arena.capacity(), 0x10000);

        let a = arena
            .alloc(0x100, AllocStrategy::InstantFit, Wait::NoWait)
            .unwrap();
        let b = arena
            .alloc(0x100, AllocStrategy::BestFit, Wait::NoWait)
            .unwrap();
        assert!((0x1000..0x11000 - 0x100).contains(&a));
        assert!(a + 0x100 <= b || b + 0x100 <= a, "allocations overlap");
        assert_eq!(arena.capacity_used(), 0x200);

        // SAFETY: Both came from `alloc` with these sizes.
        unsafe {
            arena.free(a, 0x100);
            arena.free(b, 0x100);
        }
        assert_eq!(arena.capacity_used(), 0);
        assert_eq!(arena.capacity_free(), 0x10000);
    }

    #[test]
    fn sizes_round_to_the_quantum() {
        let _serial = setup();
        let arena = arena(0x10000, 0x10000, 0x1000);
        let a = arena
            .alloc(1, AllocStrategy::InstantFit, Wait::NoWait)
            .unwrap();
        assert_eq!(a % 0x1000, 0);
        assert_eq!(arena.capacity_used(), 0x1000);
        // SAFETY: It came from `alloc` with this size.
        unsafe { arena.free(a, 1) };
    }

    #[test]
    fn constraints_are_met() {
        let _serial = setup();
        let arena = arena(0x1000, 0x10000, 1);

        let phased = Layout::new(10).align(8).phase(6);
        let a = arena
            .alloc_constrained(phased, AllocStrategy::InstantFit, Wait::NoWait)
            .unwrap();
        assert_eq!(a % 8, 6);

        let bounded = Layout::new(0x300).nocross(0x400);
        let b = arena
            .alloc_constrained(bounded, AllocStrategy::BestFit, Wait::NoWait)
            .unwrap();
        assert_eq!(b / 0x400, (b + 0x300 - 1) / 0x400, "crossed a boundary");

        let within = Layout::new(0x100).within(0x8000..=0x8fff);
        let c = arena
            .alloc_constrained(within, AllocStrategy::BestFit, Wait::NoWait)
            .unwrap();
        assert!((0x8000..=0x8f00).contains(&c));

        // SAFETY: Each came from `alloc_constrained` with these sizes.
        unsafe {
            arena.free_constrained(a, 10);
            arena.free_constrained(b, 0x300);
            arena.free_constrained(c, 0x100);
        }
        assert_eq!(arena.capacity_used(), 0);
    }

    #[test]
    fn running_out() {
        let _serial = setup();
        let arena = arena(0x1000, 0x100, 1);
        assert!(matches!(
            arena.alloc(0x200, AllocStrategy::InstantFit, Wait::NoWait),
            Err(Error::OutOfMemory)
        ));
        let a = arena
            .alloc(0x100, AllocStrategy::InstantFit, Wait::NoWait)
            .unwrap();
        assert!(matches!(
            arena.alloc(1, AllocStrategy::BestFit, Wait::NoWait),
            Err(Error::OutOfMemory)
        ));
        // SAFETY: It came from `alloc` with this size.
        unsafe { arena.free(a, 0x100) };
    }

    #[test]
    fn next_fit_moves_on() {
        let _serial = setup();
        let arena = arena(0, 4, 1);
        let a = arena
            .alloc(1, AllocStrategy::NextFit, Wait::NoWait)
            .unwrap();
        // SAFETY: It came from `alloc` with this size.
        unsafe { arena.free(a, 1) };
        // Next fit doesn't reuse what was just freed while there's more ahead.
        let b = arena
            .alloc(1, AllocStrategy::NextFit, Wait::NoWait)
            .unwrap();
        assert_ne!(a, b);
        // SAFETY: It came from `alloc` with this size.
        unsafe { arena.free(b, 1) };
    }

    #[test]
    fn next_fit_wraps_around() {
        let _serial = setup();
        let arena = arena(0, 4, 1);
        let all: Vec<usize> = (0..4)
            .map(|_| {
                arena
                    .alloc(1, AllocStrategy::NextFit, Wait::NoWait)
                    .unwrap()
            })
            .collect();
        assert_eq!(all, [0, 1, 2, 3]);

        // Nothing is free past the latest allocation, so the search wraps around to 1.
        // SAFETY: It came from `alloc` with this size.
        unsafe { arena.free(1, 1) };
        assert_eq!(
            arena
                .alloc(1, AllocStrategy::NextFit, Wait::NoWait)
                .unwrap(),
            1
        );

        for a in all {
            // SAFETY: Each came from `alloc` with this size.
            unsafe { arena.free(a, 1) };
        }
    }

    #[test]
    fn imports_from_a_source() {
        let _serial = setup();
        let parent = arena(0x10_0000, 0x10_0000, 0x1000);
        let child: Arena<'_> = Vmem::new("child", 1, Some(&parent), SpinLock::new(()));

        let a = child
            .alloc(0x100, AllocStrategy::InstantFit, Wait::NoWait)
            .unwrap();
        assert!((0x10_0000..0x20_0000).contains(&a));
        assert!(
            parent.capacity_used() >= 0x100,
            "nothing imported from the parent"
        );

        // Freeing the last allocation releases the imported span back to the parent.
        // SAFETY: It came from `alloc` with this size.
        unsafe { child.free(a, 0x100) };
        assert_eq!(parent.capacity_used(), 0);
        // The child no longer counts the span, or the allocation.
        assert_eq!(child.capacity(), 0);
        assert_eq!(child.capacity_used(), 0);
    }
}
