// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! The page array: a [`Page`] for every page of physical memory, and the lookups between pages,
//! their addresses, and their indices.
//!
//! Everything that knows where a `Page` is kept lives here, so the layout can change (to a
//! virtually contiguous array indexed by page number, say) without its users noticing.

use core::{
    alloc::Layout,
    mem::MaybeUninit,
    num::NonZeroU32,
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};

use crate::{
    arch::mmu,
    kern::console::println,
    vm::{
        PAGE_SIZE, PhysAddr,
        phys::{Page, memory_map::MemoryMap, page::PageState},
    },
};

/// A range of physical memory with pages in the array, one per range of the boot memory map.
struct Segment {
    /// The page number of the segment's first page.
    start: u32,
    /// The page number just past the segment's last page.
    end: u32,
    /// Index into `pages` of the segment's first page.
    first_index: u32,
}

/// The index of a [`Page`] in the page array, for linking pages together.
///
/// It's half the size of a reference, and `Option<PageIndex>` is the same size as a
/// `PageIndex`. Index 0 is never a page.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PageIndex(NonZeroU32);

impl PageIndex {
    /// Returns the page this index refers to.
    pub fn get(self) -> &'static Page {
        &get().pages[self.0.get() as usize]
    }
}

impl Page {
    /// Returns the index of this page in the page array.
    pub fn index(&self) -> PageIndex {
        let pages = get().pages;
        let range = pages.as_ptr_range();
        let ptr = ptr::from_ref(self);

        assert!(range.contains(&ptr), "page isn't in the page array");

        // SAFETY: `ptr` is within `pages`, so both pointers are in the same allocation
        // and `ptr` is at or past the start.
        let offset = unsafe { ptr.offset_from_unsigned(pages.as_ptr()) };

        PageIndex(NonZeroU32::new(offset as u32).expect("slot 0 has no page"))
    }
}

/// Every [`Page`], with the segments that map page numbers to them.
///
/// It lives in one boot allocation, along with its segments and pages, made by [`init`].
pub struct PageArray {
    /// Sorted by page number, and never overlapping or touching.
    segments: &'static [Segment],
    /// Slot 0 is a placeholder, so that no page has index 0.
    pages: &'static [Page],
}

impl PageArray {
    /// Returns the [`Page`] for the page containing `pa`, or `None` if one doesn't exist.
    pub fn page_of(&self, pa: PhysAddr) -> Option<&Page> {
        let ppn = u32::try_from(pa.page_number()).ok()?;

        let i = self.segments.partition_point(|s| s.end <= ppn);
        let segment = self.segments.get(i).filter(|s| s.start <= ppn)?;

        let index = segment.first_index + ppn - segment.start;

        Some(&self.pages[index as usize])
    }
}

/// The page array, once [`init`] has built it; null before that.
static PAGE_ARRAY: AtomicPtr<PageArray> = AtomicPtr::new(ptr::null_mut());

/// Builds the page array from the memory in `map`, allocating it from `map`.
///
/// Every page of memory gets a [`Page`]: [`Free`](PageState::Free) if it's free in `map` once
/// the array itself is allocated, [`Reserved`](PageState::Reserved) otherwise.
///
/// # Panics
///
/// If the array has been built already, if there's no memory for it, or if memory extends
/// past what a `u32` page number can hold (16 TiB).
pub fn init(map: &mut MemoryMap) -> &'static PageArray {
    assert!(
        PAGE_ARRAY.load(Ordering::Acquire).is_null(),
        "page array already initialized"
    );

    let memory = map.memory();
    let num_segments = memory.len();
    let num_pages = 1 + memory
        .iter()
        .map(|r| (r.end - r.start) / PAGE_SIZE)
        .sum::<usize>();

    assert!(
        num_pages <= u32::MAX as usize,
        "too many pages for a u32 index"
    );

    let (layout, segments_offset) = Layout::new::<PageArray>()
        .extend(Layout::array::<Segment>(num_segments).unwrap())
        .unwrap();
    let (layout, pages_offset) = layout
        .extend(Layout::array::<Page>(num_pages).unwrap())
        .unwrap();

    let base = map
        .alloc(layout.size(), layout.align())
        .expect("no memory for page array");
    let page_array = mmu::phys_to_ptr::<PageArray>(base);

    println!(
        "vm::phys: {} pages in {} segment{}, page array at {:?} ({} KiB)",
        num_pages - 1,
        num_segments,
        if num_segments == 1 { "" } else { "s" },
        base..base + layout.size(),
        layout.size().div_ceil(1024),
    );

    fn ppn(pa: PhysAddr) -> u32 {
        u32::try_from(pa.page_number()).expect("physical address past 16 TiB")
    }

    // SAFETY: The memory is freshly allocated (nothing else owns it), has the correct layout,
    // and is mapped through the direct map. Every element is initialized before the calls to
    // `.assume_init()` and creation of the reference.
    let page_array = unsafe {
        let segments = &mut *page_array
            .byte_add(segments_offset)
            .cast::<MaybeUninit<Segment>>()
            .cast_slice(num_segments);
        let pages = &mut *page_array
            .byte_add(pages_offset)
            .cast::<MaybeUninit<Page>>()
            .cast_slice(num_pages);

        pages[0].write(Page::new(0));

        let mut next_index = 1;
        for (segment, range) in segments.iter_mut().zip(map.memory()) {
            let start = ppn(range.start);
            let end = ppn(range.end);
            segment.write(Segment {
                start,
                end,
                first_index: next_index,
            });

            for (i, ppn) in (start..end).enumerate() {
                pages[next_index as usize + i].write(Page::new(ppn));
            }

            next_index += end - start;
        }

        page_array.write(PageArray {
            segments: segments.assume_init_ref(),
            pages: pages.assume_init_ref(),
        });

        // Publish the page array.
        PAGE_ARRAY.store(page_array, Ordering::Release);

        &*page_array
    };

    for range in map.free_regions() {
        for pa in (range.start.as_usize()..range.end.as_usize()).step_by(PAGE_SIZE) {
            let page = page_array
                .page_of(PhysAddr::new(pa))
                .expect("free memory outside page array");
            page.set_state(PageState::Free);
        }
    }

    page_array
}

/// Returns the page array.
///
/// # Panics
///
/// If [`init`] hasn't built it yet.
pub fn get() -> &'static PageArray {
    let ptr = PAGE_ARRAY.load(Ordering::Acquire);
    assert!(!ptr.is_null(), "page array not initialized");
    // SAFETY: If the pointer isn't null, the page array has been set up.
    unsafe { &*ptr }
}

/// Tests on the page array the kernel built at boot.
#[cfg(ktest)]
mod tests {
    use core::ptr;

    use super::get;
    use crate::{
        arch::mmu,
        kern::ktest::ktest,
        vm::{
            PAGE_SHIFT, PAGE_SIZE, PhysAddr,
            phys::{MEMORY_MAP, Page, page::PageState},
        },
    };

    fn page_at(ppn: u32) -> PhysAddr {
        PhysAddr::new((ppn as usize) << PAGE_SHIFT)
    }

    fn state_at(pa: PhysAddr) -> PageState {
        get().page_of(pa).expect("no page for the address").state()
    }

    ktest! {
        fn every_page_has_its_number() {
            let array = get();
            let mut expected_index = 1;
            for s in array.segments {
                assert_eq!(s.first_index, expected_index, "segments aren't packed in order");
                let pages = &array.pages[s.first_index as usize..][..(s.end - s.start) as usize];
                for (page, ppn) in pages.iter().zip(s.start..s.end) {
                    assert_eq!(page.phys(), page_at(ppn));
                }
                expected_index += s.end - s.start;
            }
            assert_eq!(expected_index as usize, array.pages.len(), "pages left over");
        }

        fn lookups_round_trip() {
            let array = get();
            for s in array.segments {
                for ppn in [s.start, s.end - 1] {
                    let page = array.page_of(page_at(ppn)).expect("no page in a segment");
                    assert_eq!(page.phys(), page_at(ppn));
                    // An address inside the page finds the same page.
                    let inside = page_at(ppn) + (PAGE_SIZE - 1);
                    assert!(ptr::eq(array.page_of(inside).unwrap(), page));
                    assert!(ptr::eq(page.index().get(), page));
                }
            }
        }

        fn no_page_outside_memory() {
            let array = get();
            let first = array.segments.first().unwrap();
            let last = array.segments.last().unwrap();
            if first.start > 0 {
                assert!(array.page_of(page_at(first.start - 1)).is_none());
            }
            assert!(array.page_of(page_at(last.end)).is_none());
            // Past what a page number can hold.
            assert!(array.page_of(PhysAddr::new(usize::MAX)).is_none());
            for pair in array.segments.windows(2) {
                assert!(array.page_of(page_at(pair[0].end)).is_none());
                assert!(array.page_of(page_at(pair[1].start - 1)).is_none());
            }
        }

        fn kernel_and_array_are_reserved() {
            let image = mmu::kernel_image();
            assert_eq!(state_at(image.start), PageState::Reserved);
            assert_eq!(state_at(image.end - PAGE_SIZE), PageState::Reserved);

            let array = mmu::ptr_to_phys(ptr::from_ref(get())).unwrap();
            assert_eq!(state_at(array), PageState::Reserved);
            let pages = get().pages.as_ptr_range();
            let last_page = mmu::ptr_to_phys(pages.end.cast::<u8>().wrapping_sub(1)).unwrap();
            assert_eq!(state_at(last_page), PageState::Reserved);
        }

        fn free_memory_is_free() {
            let map = MEMORY_MAP.lock();
            let mut free = 0;
            for range in map.free_regions() {
                assert_eq!(state_at(range.start), PageState::Free);
                assert_eq!(state_at(range.end - PAGE_SIZE), PageState::Free);
                free += (range.end - range.start) / PAGE_SIZE;
            }
            assert!(free > 0, "no free memory");

            let counted = get()
                .pages
                .iter()
                .filter(|p: &&Page| p.state() == PageState::Free)
                .count();
            assert_eq!(counted, free, "free pages don't match the free regions");
        }
    }
}
