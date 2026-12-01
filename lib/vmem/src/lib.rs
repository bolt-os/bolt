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
    alloc::{Allocator, Layout as MemLayout},
    cmp,
    ptr::{self, NonNull},
};

use sync::mutex::{Mutex, MutexGuard, RawLock};

mod allocation_table;
mod segment_list;

use self::{
    allocation_table::AllocationTable,
    segment_list::{LinkedListLink, SegmentList, SegmentQueue},
};

const NUM_FREE_LISTS: usize = usize::BITS as usize;
const NUM_HASH_BUCKETS: usize = 16;

/// The most boundary tags one operation takes: two for a span it imports, and two for the
/// free segments left on either side of what it allocates.
const TAGS_PER_OP: usize = 4;

/// How much tag memory an arena asks its [`TagMemory`] for at a time, in bytes.
const TAG_CHUNK_SIZE: usize = 4096;

/// The boundary tags in a chunk. The first is the chunk's header, which links the arena's chunks
/// together; the rest go in the arena's reserve.
const TAGS_PER_CHUNK: usize = TAG_CHUNK_SIZE / size_of::<Bt>();

fn freelist_for_size(size: usize) -> usize {
    NUM_FREE_LISTS - size.leading_zeros() as usize - 1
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

/// Memory for an arena's boundary tags.
///
/// An arena asks for a chunk at a time, with its lock released, when its reserve of tags runs
/// low, and gives every chunk back when it's dropped. It's implemented for every
/// [`Allocator`], which ignores `wait`; something that can wait for memory, as a kernel's page
/// allocator can, implements it directly.
///
/// An arena's tag memory mustn't itself need tags from that arena.
///
/// # Safety
///
/// [`allocate`](TagMemory::allocate) must return memory that's valid for reads and writes of
/// `layout`'s size, aligned to its alignment, and used by nothing else until it's given back
/// to [`deallocate`](TagMemory::deallocate).
pub unsafe trait TagMemory: Sync {
    /// Allocates memory for `layout`, waiting for it if `wait` allows, or returns `None`.
    fn allocate(&self, layout: MemLayout, wait: Wait) -> Option<NonNull<u8>>;

    /// Gives back memory [`allocate`](TagMemory::allocate) returned.
    ///
    /// # Safety
    ///
    /// `ptr` must have come from `allocate` on the same `TagMemory`, with the same `layout`, and
    /// nothing may use the memory afterwards.
    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: MemLayout);
}

// SAFETY: An `Allocator` guarantees what `TagMemory` requires of the memory it returns.
unsafe impl<A: Allocator + Sync> TagMemory for A {
    fn allocate(&self, layout: MemLayout, _wait: Wait) -> Option<NonNull<u8>> {
        Allocator::allocate(self, layout).ok().map(NonNull::cast)
    }

    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: MemLayout) {
        // SAFETY: The caller gives back memory `allocate` returned, from this allocator.
        unsafe { Allocator::deallocate(self, ptr, layout) };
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
    tag_memory: &'src dyn TagMemory,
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
    /// The reserve: tags not in use, linked through `segment_queue_link.next`.
    tags: *mut Bt,
    /// How many tags are in the reserve.
    ntags: usize,
    /// The headers of the chunks of tag memory the arena holds, linked through
    /// `segment_queue_link.next`.
    chunks: *mut Bt,
}

// SAFETY: The boundary tags the pointers lead to belong to the arena, and are only reached
// through its locked state, from whichever thread holds the lock.
unsafe impl Send for VmemInner {}

impl<'name, 'src, L: RawLock> Vmem<'name, 'src, L> {
    /// Create a new arena, whose state is guarded by `lock`, which must be free, and whose
    /// boundary tags come from `tag_memory`.
    ///
    /// # Panics
    ///
    /// `quantum` must be a power-of-two.
    #[allow(clippy::must_use_candidate)]
    pub const fn new(
        name: &'name str,
        quantum: usize,
        source: Option<&'src dyn Source>,
        tag_memory: &'src dyn TagMemory,
        lock: L,
    ) -> Self {
        Self::new_inner(name, quantum, source, tag_memory, lock)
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
    #[allow(clippy::too_many_arguments)]
    pub fn with_span(
        name: &'name str,
        quantum: usize,
        source: Option<&'src dyn Source>,
        tag_memory: &'src dyn TagMemory,
        lock: L,
        base: usize,
        size: usize,
        wait: Wait,
    ) -> Result<Self> {
        let vmem = Self::new_inner(name, quantum, source, tag_memory, lock);
        vmem.add(base, size, wait)?;
        Ok(vmem)
    }
}

impl<'name, 'src, L: RawLock> Vmem<'name, 'src, L> {
    #[allow(clippy::must_use_candidate)]
    const fn new_inner(
        name: &'name str,
        quantum: usize,
        source: Option<&'src dyn Source>,
        tag_memory: &'src dyn TagMemory,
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
            tags: ptr::null_mut(),
            ntags: 0,
            chunks: ptr::null_mut(),
        };
        Self {
            name,
            quantum,
            source,
            tag_memory,
            l: Mutex::from_raw(lock, inner),
        }
    }

    /// The layout of a chunk of tag memory.
    const fn chunk_layout() -> MemLayout {
        match MemLayout::array::<Bt>(TAGS_PER_CHUNK) {
            Ok(layout) => layout,
            Err(_) => panic!("chunk layout overflows"),
        }
    }

    /// Takes the lock, with at least `n` tags in the reserve, getting more chunks of tag memory
    /// first if needed, with the lock released while they're allocated.
    fn lock_with_tags(&self, n: usize, wait: Wait) -> Result<MutexGuard<'_, VmemInner, L>> {
        let mut l = self.l.lock();
        while l.ntags < n {
            drop(l);
            let chunk = self
                .tag_memory
                .allocate(Self::chunk_layout(), wait)
                .ok_or(Error::OutOfTags)?;
            l = self.l.lock();
            // SAFETY: `allocate` returned the chunk for this layout, to us alone.
            unsafe { l.add_chunk(chunk.cast()) };
        }
        Ok(l)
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

        let mut l = self.lock_with_tags(TAGS_PER_OP, wait)?;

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
                let Ok(base) = source.import(size, wait) else {
                    return Err(Error::OutOfMemory);
                };
                match self.lock_with_tags(TAGS_PER_OP, wait) {
                    Ok(relocked) => l = relocked,
                    Err(err) => {
                        // SAFETY: The span was just imported from `source`, and never used.
                        unsafe { source.release(base, size) };
                        return Err(err);
                    }
                }
                l.add(base, size, BtKind::SpanImported);
                continue;
            }

            return Err(Error::OutOfMemory);
        };

        // Ensure spooky events have not occurred.
        debug_assert!(!bt.is_null(), "sanity: allocated null tag");

        // SAFETY: `bt` is a live free tag of this arena, chosen under the lock, which is still
        // held.
        unsafe {
            // Remove the segment from the free list, and split it up if needed.
            l.freelist.remove(bt);
            l.split(bt, alloc_offset, layout.size);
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
    /// This function errors only if resources cannot be allocated to describe the new span:
    /// if the arena needs more tags, and its tag memory has none to give, after waiting if
    /// `wait` allows.
    pub fn add(&self, base: usize, size: usize, wait: Wait) -> Result<()> {
        self.lock_with_tags(TAGS_PER_OP, wait)?
            .add(base, size, BtKind::Span);
        Ok(())
    }

    /// Fills the arena's reserve of boundary tags to at least `n`.
    ///
    /// An arena gets more tags from its tag memory when its reserve runs low. One used where
    /// that memory can't be allocated, such as under a spin lock in a kernel, can be filled
    /// beforehand, from where it can, with enough tags for the most segments it will hold.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfTags`] if the tag memory has no more to give, after waiting if `wait`
    /// allows.
    pub fn reserve_tags(&self, n: usize, wait: Wait) -> Result<()> {
        self.lock_with_tags(n, wait).map(drop)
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

        // The base and size of an imported span to release, once the lock is dropped.
        let mut release = None;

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

                        release = Some(((*prev).base, (*prev).size));
                        l.put_tag(prev);
                        l.put_tag(bt);
                        break 'b;
                    }
                }

                (*bt).kind = BtKind::Free;
                l.freelist.insert(bt);
            }
        }

        // Release the lock before releasing the span: the source may be slow.
        drop(l);

        if let Some((base, size)) = release {
            // We must have a source if we have an imported span.
            let source = self.source.expect("have imported span with no source");
            // SAFETY: The span was imported from `source`, and is now entirely free and out of
            // the arena.
            unsafe { source.release(base, size) };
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

    /// Adds a chunk of tag memory: its first tag becomes the chunk's header, and the rest go
    /// into the reserve.
    ///
    /// # Safety
    ///
    /// `chunk` must be valid for [`TAGS_PER_CHUNK`] tags, from the arena's tag memory, and used
    /// by nothing else.
    unsafe fn add_chunk(&mut self, chunk: NonNull<Bt>) {
        // SAFETY: The chunk holds `TAGS_PER_CHUNK` tags, and is the arena's alone.
        unsafe {
            for i in 0..TAGS_PER_CHUNK {
                chunk.add(i).write(Bt::new(0, 0, BtKind::Free));
            }
            let header = chunk.as_ptr();
            (*header).segment_queue_link.next = self.chunks;
            self.chunks = header;
            for i in 1..TAGS_PER_CHUNK {
                self.put_tag(chunk.add(i).as_ptr());
            }
        }
    }

    /// Takes a tag from the reserve, describing `size` bytes at `base`.
    ///
    /// The reserve must hold one: every operation starts with [`TAGS_PER_OP`] in it.
    fn take_tag(&mut self, base: usize, size: usize, kind: BtKind) -> *mut Bt {
        let bt = self.tags;
        assert!(!bt.is_null(), "sanity: the tag reserve ran out");
        // SAFETY: Tags in the reserve are the arena's, and in no other list.
        unsafe {
            self.tags = (*bt).segment_queue_link.next;
            bt.write(Bt::new(base, size, kind));
        }
        self.ntags -= 1;
        bt
    }

    /// Puts a tag the arena no longer uses back in the reserve.
    ///
    /// # Safety
    ///
    /// `bt` must be one of the arena's tags, in no list.
    unsafe fn put_tag(&mut self, bt: *mut Bt) {
        // SAFETY: The caller passes the arena's own tag, which no list holds.
        unsafe { (*bt).segment_queue_link.next = self.tags };
        self.tags = bt;
        self.ntags += 1;
    }

    fn add(&mut self, base: usize, size: usize, span_kind: BtKind) {
        let span = self.take_tag(base, size, span_kind);
        let free = self.take_tag(base, size, BtKind::Free);
        // SAFETY: Both tags are fresh from the reserve, on no list yet.
        unsafe {
            self.segment_list.insert_ordered_span(span, free);
            self.freelist.insert(free);
        }
        self.bytes_total += size;
    }

    unsafe fn split(&mut self, bt: *mut Bt, offset: usize, size: usize) {
        assert!(!bt.is_null());
        // SAFETY: The caller passes a live tag of this arena, taken off the free list, and the
        // new tags are fresh from the reserve.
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
                let free = self.take_tag(bt_base, rem_front, BtKind::Free);
                self.segment_list.insert_ordered(free);
                self.freelist.insert(free);
            }

            if rem_back > 0 {
                let free = self.take_tag(bt_base + offset + size, rem_back, BtKind::Free);
                self.segment_list.insert_ordered(free);
                self.freelist.insert(free);
            }
        }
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
                self.put_tag(old);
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
                self.put_tag(old);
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
        // Every tag, in use or in the reserve, lives in one of the chunks, so giving the chunks
        // back frees them all.
        let mut chunk = l.chunks;
        while let Some(header) = NonNull::new(chunk) {
            // SAFETY: The arena is being dropped, so nothing reaches its tags any more; each
            // chunk came from `tag_memory` with this layout.
            unsafe {
                chunk = (*header.as_ptr()).segment_queue_link.next;
                self.tag_memory
                    .deallocate(header.cast(), Self::chunk_layout());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        alloc::{Global, Layout as MemLayout},
        ptr::NonNull,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use sync::{Env, mutex::spin::SpinLock};

    use super::{AllocStrategy, Error, Layout, TAGS_PER_CHUNK, TagMemory, Vmem, Wait};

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

    fn arena(base: usize, size: usize, quantum: usize) -> Arena<'static> {
        Vmem::with_span(
            "test",
            quantum,
            None,
            &Global,
            SpinLock::new(()),
            base,
            size,
            Wait::NoWait,
        )
        .unwrap()
    }

    /// Tag memory from the global allocator, at most `budget` chunks of it, counting what's
    /// allocated and given back.
    struct Counted {
        budget: usize,
        allocated: AtomicUsize,
        deallocated: AtomicUsize,
    }

    impl Counted {
        const fn new(budget: usize) -> Counted {
            Counted {
                budget,
                allocated: AtomicUsize::new(0),
                deallocated: AtomicUsize::new(0),
            }
        }
    }

    // SAFETY: The memory comes from `Global`, and goes back to it.
    unsafe impl TagMemory for Counted {
        fn allocate(&self, layout: MemLayout, wait: Wait) -> Option<NonNull<u8>> {
            if self.allocated.load(Ordering::Relaxed) == self.budget {
                return None;
            }
            self.allocated.fetch_add(1, Ordering::Relaxed);
            TagMemory::allocate(&Global, layout, wait)
        }

        unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: MemLayout) {
            self.deallocated.fetch_add(1, Ordering::Relaxed);
            // SAFETY: The caller gives back memory `allocate` got from `Global`.
            unsafe { TagMemory::deallocate(&Global, ptr, layout) };
        }
    }

    #[test]
    fn alloc_and_free() {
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
        let parent = arena(0x10_0000, 0x10_0000, 0x1000);
        let child: Arena<'_> = Vmem::new("child", 1, Some(&parent), &Global, SpinLock::new(()));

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

    #[test]
    fn tags_come_from_tag_memory_and_go_back() {
        let memory = Counted::new(usize::MAX);
        {
            let arena: Arena<'_> = Vmem::new("tags", 1, None, &memory, SpinLock::new(()));
            arena.add(0, 0x1000, Wait::NoWait).unwrap();

            // Every allocation splits off a free segment, so takes a tag: more than one chunk
            // holds.
            let all: Vec<usize> = (0..2 * TAGS_PER_CHUNK)
                .map(|_| {
                    arena
                        .alloc(1, AllocStrategy::InstantFit, Wait::NoWait)
                        .unwrap()
                })
                .collect();
            assert!(memory.allocated.load(Ordering::Relaxed) > 1);

            for a in all {
                // SAFETY: Each came from `alloc` with this size.
                unsafe { arena.free(a, 1) };
            }
        }
        // Dropping the arena gave every chunk back.
        assert_eq!(
            memory.deallocated.load(Ordering::Relaxed),
            memory.allocated.load(Ordering::Relaxed)
        );
    }

    #[test]
    fn running_out_of_tag_memory() {
        let memory = Counted::new(0);
        let arena: Arena<'_> = Vmem::new("tags", 1, None, &memory, SpinLock::new(()));
        assert!(matches!(
            arena.add(0, 0x1000, Wait::NoWait),
            Err(Error::OutOfTags)
        ));
        assert_eq!(arena.capacity(), 0);
    }

    #[test]
    fn reserved_tags_need_no_more_memory() {
        // One chunk, filled into the reserve up front; nothing after that.
        let memory = Counted::new(1);
        let arena: Arena<'_> = Vmem::new("tags", 1, None, &memory, SpinLock::new(()));
        arena
            .reserve_tags(TAGS_PER_CHUNK - 1, Wait::NoWait)
            .unwrap();
        assert!(matches!(
            arena.reserve_tags(TAGS_PER_CHUNK, Wait::NoWait),
            Err(Error::OutOfTags)
        ));

        arena.add(0, 0x1000, Wait::NoWait).unwrap();
        let a = arena
            .alloc(1, AllocStrategy::InstantFit, Wait::NoWait)
            .unwrap();
        // SAFETY: It came from `alloc` with this size.
        unsafe { arena.free(a, 1) };
        assert_eq!(memory.allocated.load(Ordering::Relaxed), 1);
    }
}
