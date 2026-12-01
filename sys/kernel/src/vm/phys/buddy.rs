// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! The buddy allocator.
//!
//! Free memory is kept in blocks of 2^order pages, each aligned to its own size, on one free list
//! per order. A block's buddy is the other half of the block it was split from, at the page
//! number with bit `order` flipped. Allocating splits a larger block until one of the right order
//! remains. Freeing merges a block with its buddy, for as long as the buddy is free too.
//!
//! A free block is represented by its first page, its head: the head is on the free list for the
//! block's order and records that order in its [`Link`]. The block's other pages aren't on any
//! list, and their links say they're not heads.

use core::ops::Range;

use crate::vm::{
    PAGE_SHIFT, PhysAddr,
    phys::{Page, PageIndex},
};

/// The largest order: blocks of up to 2^10 pages (4 MiB).
pub const MAX_ORDER: usize = 10;

/// A page's place on a free list, kept in its [`Page`] and reached through [`Page::link`].
pub struct Link {
    /// The previous head on the same free list.
    prev: Option<PageIndex>,
    /// The next head on the same free list.
    next: Option<PageIndex>,
    /// The order of the free block this page heads, or [`NOT_HEAD`](Self::NOT_HEAD).
    order: u8,
}

impl Link {
    /// The order of a page that doesn't head a free block: one that's allocated, reserved, or
    /// inside a larger free block.
    const NOT_HEAD: u8 = u8::MAX;

    /// Returns the link of a page that isn't on any free list.
    pub fn new() -> Link {
        Self {
            prev: None,
            next: None,
            order: Self::NOT_HEAD,
        }
    }
}

impl Page {
    /// Returns the page's free-list link.
    ///
    /// The allocator stands for the right to touch the link: a page's link is only reached
    /// through the allocator whose lists it's on, or would be on once freed. The result borrows
    /// the allocator, so only one page's link is reachable at a time.
    fn link<'a>(&'a self, _allocator: &'a mut BuddyAllocator) -> &'a mut Link {
        // SAFETY: A page's link is only reached through `link`, with mutable access to the one
        // allocator that manages the page: in the kernel, the global allocator under its lock. The
        // result borrows that allocator, so no other reference to any link exists meanwhile.
        unsafe { &mut *self.list_link.get() }
    }
}

/// Returns the buddy of the order-`order` block that starts at `page`, if it's in memory.
fn buddy_of(page: &Page, order: u8) -> Option<&'static Page> {
    let ppn = page.phys().page_number() ^ (1 << order);
    super::page_of(PhysAddr::new(ppn << PAGE_SHIFT))
}

/// Returns the page with page number `ppn`, which must be in memory.
fn page_number_to_page(ppn: usize) -> &'static Page {
    super::page_of(PhysAddr::new(ppn << PAGE_SHIFT)).unwrap()
}

/// A buddy allocator: the free lists, one per order.
///
/// It doesn't track page states; its callers do. Each page is managed by at most one allocator.
pub(super) struct BuddyAllocator {
    /// The first head on each order's free list.
    heads: [Option<PageIndex>; MAX_ORDER + 1],
}

impl BuddyAllocator {
    /// Creates an allocator with no free memory.
    pub const fn new() -> Self {
        Self {
            heads: [None; MAX_ORDER + 1],
        }
    }

    /// Puts the order-`order` block that starts at `page` on its free list, without merging.
    fn push(&mut self, page: &Page, order: u8) {
        let head = self.heads[order as usize];
        let link = page.link(self);

        *link = Link {
            prev: None,
            next: head,
            order,
        };

        if let Some(head) = head {
            head.get().link(self).prev = Some(page.index());
        }

        self.heads[order as usize] = Some(page.index());
    }

    /// Takes the order-`order` block headed by `page` off its free list.
    fn remove(&mut self, page: &Page, order: u8) {
        let link = page.link(self);
        debug_assert_eq!(link.order, order);
        // Only one page's link is reachable at a time, so copy the neighbors out before
        // relinking them.
        let (prev, next) = (link.prev.take(), link.next.take());

        link.order = Link::NOT_HEAD;

        match prev {
            Some(prev) => prev.get().link(self).next = next,
            None => self.heads[order as usize] = next,
        }

        if let Some(next) = next {
            next.get().link(self).prev = prev;
        }
    }

    /// Allocates a block of 2^`order` pages, returning its first page, or `None` if no free block
    /// is large enough.
    ///
    /// The smallest free block that's large enough is split, and the halves not returned go back
    /// on the free lists.
    pub fn alloc_block(&mut self, order: u8) -> Option<&'static Page> {
        let found =
            (order..=MAX_ORDER as u8).find(|&order| self.heads[order as usize].is_some())?;
        let page = self.heads[found as usize].unwrap().get();

        self.remove(page, found);

        // Halve the block until it's the size asked for, keeping the lower half each time and
        // freeing the upper.
        for lower in (order..found).rev() {
            let upper = page_number_to_page(page.phys().page_number() + (1 << lower));
            self.push(upper, lower);
        }

        Some(page)
    }

    /// Frees the block of 2^`order` pages that starts at `page`.
    ///
    /// The block is merged with its buddy for as long as the buddy is a free block of the same
    /// order, up to [`MAX_ORDER`].
    pub fn free_block(&mut self, mut page: &Page, mut order: u8) {
        debug_assert_eq!(page.link(self).order, Link::NOT_HEAD, "page freed twice");

        while (order as usize) < MAX_ORDER {
            let Some(buddy) = buddy_of(page, order) else {
                break;
            };

            if buddy.link(self).order != order {
                // Not a free block of this order: allocated, split, or a different size.
                break;
            }
            self.remove(buddy, order);

            // The merged block starts at whichever of the two comes first.
            if buddy.phys() < page.phys() {
                page = buddy;
            }
            order += 1;
        }

        self.push(page, order);
    }

    /// Adds a range of free memory, which must be in whole pages and not already free here.
    ///
    /// The range is cut into the largest aligned blocks that fit, which go on the free lists
    /// without merging, so the range mustn't touch other free memory. (Free regions from the boot
    /// memory map never touch.)
    pub fn add_region(&mut self, range: Range<PhysAddr>) {
        let (mut ppn, end) = (range.start.page_number(), range.end.page_number());
        while ppn < end {
            // The largest order `ppn` is aligned to (64 for page 0, which the `min`s cap), and
            // the largest that fits before `end`.
            let align = ppn.trailing_zeros();
            let fit = (end - ppn).ilog2();
            let order = align.min(fit).min(MAX_ORDER as u32) as u8;

            self.push(page_number_to_page(ppn), order);

            ppn += 1 << order;
        }
    }
}

#[cfg(ktest)]
mod tests {
    use collections::FixedVec;

    use super::{BuddyAllocator, Link, MAX_ORDER, buddy_of, page_number_to_page};
    use crate::{
        kern::ktest::ktest,
        vm::{
            PAGE_SIZE,
            phys::{MEMORY_MAP, PAGE_ALLOCATOR, Page, alloc_page, free_page, page::PageState},
        },
    };

    /// Counts the free blocks of each order, checking each list's links on the way.
    fn counts(allocator: &mut BuddyAllocator) -> [usize; MAX_ORDER + 1] {
        let mut counts = [0; MAX_ORDER + 1];
        for (order, count) in counts.iter_mut().enumerate() {
            let mut prev = None;
            let mut cur = allocator.heads[order];
            while let Some(index) = cur {
                let page = index.get();
                let link = page.link(allocator);
                let (link_prev, link_order, link_next) = (link.prev, link.order, link.next);
                assert_eq!(link_prev, prev, "broken prev link");
                assert_eq!(link_order as usize, order, "head on the wrong list");
                assert_eq!(
                    page.phys().page_number() % (1 << order),
                    0,
                    "misaligned block"
                );
                prev = cur;
                cur = link_next;
                *count += 1;
            }
        }
        counts
    }

    /// The number of free pages `counts` describes.
    fn pages(counts: &[usize; MAX_ORDER + 1]) -> usize {
        counts.iter().enumerate().map(|(order, n)| n << order).sum()
    }

    /// The page `n` pages after `page`.
    fn nth(page: &Page, n: usize) -> &'static Page {
        page_number_to_page(page.phys().page_number() + n)
    }

    /// Takes an aligned block of 2^`order` pages from the kernel's allocator, for a test to run
    /// its own allocator over.
    fn borrow_block(order: u8) -> &'static Page {
        PAGE_ALLOCATOR
            .lock()
            .alloc_block(order)
            .expect("no block to borrow")
    }

    /// Gives a borrowed block back, once no test allocator has any of it on its lists.
    fn return_block(page: &'static Page, order: u8) {
        PAGE_ALLOCATOR.lock().free_block(page, order);
    }

    ktest! {
        fn buddy_is_the_flipped_bit() {
            let block = borrow_block(3);
            for order in 0..3 {
                let buddy = buddy_of(block, order).unwrap();
                assert_eq!(buddy.phys(), block.phys() + (PAGE_SIZE << order));
                assert!(core::ptr::eq(buddy_of(buddy, order).unwrap(), block));
            }
            return_block(block, 3);
        }

        fn split_then_merge() {
            let block = borrow_block(3);
            let mut buddy = BuddyAllocator::new();
            buddy.add_region(block.phys()..block.phys() + (PAGE_SIZE << 3));
            assert_eq!(counts(&mut buddy)[..4], [0, 0, 0, 1]);

            // The first page splits the block all the way down.
            let p0 = buddy.alloc_block(0).unwrap();
            assert!(core::ptr::eq(p0, block));
            assert_eq!(counts(&mut buddy)[..4], [1, 1, 1, 0]);

            // The rest come from the halves left over.
            let p1 = buddy.alloc_block(0).unwrap();
            let p2 = buddy.alloc_block(1).unwrap();
            let p4 = buddy.alloc_block(2).unwrap();
            assert!(core::ptr::eq(p1, nth(block, 1)));
            assert!(core::ptr::eq(p2, nth(block, 2)));
            assert!(core::ptr::eq(p4, nth(block, 4)));
            assert_eq!(counts(&mut buddy), [0; MAX_ORDER + 1]);
            assert!(buddy.alloc_block(0).is_none());

            // A block whose buddy is allocated stays as it is.
            buddy.free_block(p4, 2);
            buddy.free_block(p0, 0);
            assert_eq!(counts(&mut buddy)[..4], [1, 0, 1, 0]);

            // Freeing the last buddy merges all the way back up.
            buddy.free_block(p2, 1);
            assert_eq!(counts(&mut buddy)[..4], [1, 1, 1, 0]);
            buddy.free_block(p1, 0);
            assert_eq!(counts(&mut buddy)[..4], [0, 0, 0, 1]);

            assert!(core::ptr::eq(buddy.alloc_block(3).unwrap(), block));
            return_block(block, 3);
        }

        fn too_large_a_block_is_refused() {
            let block = borrow_block(2);
            let mut buddy = BuddyAllocator::new();
            buddy.add_region(block.phys()..block.phys() + (PAGE_SIZE << 2));
            assert!(buddy.alloc_block(3).is_none());
            assert_eq!(counts(&mut buddy)[..3], [0, 0, 1]);
            assert!(core::ptr::eq(buddy.alloc_block(2).unwrap(), block));
            return_block(block, 2);
        }

        fn add_region_cuts_aligned_blocks() {
            let block = borrow_block(4);
            let mut buddy = BuddyAllocator::new();
            // Pages 1 to 11 of the 16: 1, then 2-3, then 4-7 and 8-11.
            buddy.add_region(nth(block, 1).phys()..nth(block, 12).phys());
            assert_eq!(counts(&mut buddy)[..5], [1, 1, 2, 0, 0]);

            let mut taken = 0;
            while buddy.alloc_block(0).is_some() {
                taken += 1;
            }
            assert_eq!(taken, 11);
            return_block(block, 4);
        }

        fn kernel_allocator_holds_the_free_regions() {
            let free: usize = MEMORY_MAP
                .lock()
                .free_regions()
                .map(|r| (r.end - r.start) / PAGE_SIZE)
                .sum();
            let counts = counts(&mut PAGE_ALLOCATOR.lock());
            assert_eq!(pages(&counts), free);
            assert!(counts[MAX_ORDER] > 0, "no blocks of the largest order");
        }

        fn alloc_and_free_pages() {
            let before = counts(&mut PAGE_ALLOCATOR.lock());

            let mut pages = FixedVec::<&'static Page, 256>::new();
            while !pages.is_full() {
                let page = alloc_page().unwrap();
                assert_eq!(page.state(), PageState::Allocated);
                assert_eq!(page.link(&mut PAGE_ALLOCATOR.lock()).order, Link::NOT_HEAD);
                pages.push(page).ok().unwrap();
            }
            pages.sort_unstable_by_key(|p| p.phys());
            for pair in pages.windows(2) {
                assert_ne!(pair[0].phys(), pair[1].phys(), "a page was handed out twice");
            }

            // Free every other page first, so merging happens out of order.
            for page in pages.iter().step_by(2).chain(pages.iter().skip(1).step_by(2)) {
                free_page(page);
                assert_eq!(page.state(), PageState::Free);
            }
            assert_eq!(counts(&mut PAGE_ALLOCATOR.lock()), before);
        }
    }
}
