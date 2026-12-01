// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Physical Memory Map

use core::ops::Range;

use collections::FixedRangeSet;

use crate::vm::{Error, PAGE_SIZE, PhysAddr, Result};

/// The physical memory map used during boot, before the page allocator exists.
///
/// It keeps two sets of page-aligned ranges: the memory in the system, and the reservations
/// within it. Both only grow, and the free memory is always computed as memory minus
/// reservations, so the order in which regions are added and reserved doesn't matter.
pub struct MemoryMap {
    /// All physical memory, with each range shrunk to whole pages.
    memory: FixedRangeSet<PhysAddr, { Self::MAX_REGIONS }>,
    /// Memory which must not be handed out, with each range grown to whole pages.
    reserved: FixedRangeSet<PhysAddr, { Self::MAX_REGIONS }>,
}

impl MemoryMap {
    /// The capacity of each of the two sets.
    const MAX_REGIONS: usize = 64;

    /// Creates an empty map.
    pub const fn new() -> MemoryMap {
        Self {
            memory: FixedRangeSet::new(),
            reserved: FixedRangeSet::new(),
        }
    }

    /// Adds a region of physical memory.
    ///
    /// The region is shrunk to the whole pages inside it, so a partial page at either end is
    /// left out, and a region smaller than a page adds nothing. It's merged with any memory it
    /// overlaps or touches.
    ///
    /// # Errors
    ///
    /// [`Error::MemoryMapFull`] if the region needs a new slot and there's none left.
    pub fn add(&mut self, addr: PhysAddr, size: usize) -> Result<()> {
        let end = (addr + size).align_down(PAGE_SIZE);
        let range = addr.align_up(PAGE_SIZE)..end;

        self.memory.insert(range).map_err(|_| Error::MemoryMapFull)
    }

    /// Reserves a region of physical memory, so it's never among the free regions.
    ///
    /// The region is grown to every page it touches, so a partial page at either end is
    /// reserved whole. The reservation applies to memory added before or after it, and any
    /// part of it outside memory has no effect.
    ///
    /// # Errors
    ///
    /// [`Error::MemoryMapFull`] if the region needs a new slot and there's none left.
    pub fn reserve(&mut self, addr: PhysAddr, size: usize) -> Result<()> {
        let end = (addr + size).align_up(PAGE_SIZE);
        let range = addr.align_down(PAGE_SIZE)..end;

        self.reserved
            .insert(range)
            .map_err(|_| Error::MemoryMapFull)
    }

    /// Returns all physical memory, reserved or not.
    ///
    /// The ranges are whole pages, in ascending order, and no two overlap or touch.
    pub fn memory(&self) -> &[Range<PhysAddr>] {
        self.memory.as_slice()
    }

    /// Returns the reserved regions, including any outside memory.
    ///
    /// The ranges are whole pages, in ascending order, and no two overlap or touch.
    pub fn reserved(&self) -> &[Range<PhysAddr>] {
        self.reserved.as_slice()
    }

    /// Returns an iterator over the free regions: memory not covered by any reservation.
    ///
    /// The regions are whole pages, in ascending order, and none of them are empty.
    pub fn free_regions(&self) -> impl Iterator<Item = Range<PhysAddr>> + '_ {
        self.memory.difference(&self.reserved)
    }

    /// Allocates `size` bytes of free memory, aligned to `align`, by reserving it.
    ///
    /// `size` is rounded up to whole pages and `align` to at least a page. The block comes from
    /// the lowest free region it fits in. It's reserved like any other region, so it can't be
    /// freed.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`] if no free region fits the block, or [`Error::MemoryMapFull`] if
    /// there's no slot left to reserve it.
    ///
    /// # Panics
    ///
    /// If `align` isn't a power of two.
    pub fn alloc(&mut self, size: usize, align: usize) -> Result<PhysAddr> {
        assert!(align.is_power_of_two());

        let size = size.next_multiple_of(PAGE_SIZE);
        let align = align.max(PAGE_SIZE);

        let addr = self
            .free_regions()
            .find_map(|r| {
                let start = r.start.align_up(align);
                let end = start.checked_add(size)?;
                (end <= r.end).then_some(start)
            })
            .ok_or(Error::OutOfMemory)?;

        self.reserve(addr, size)?;

        Ok(addr)
    }
}

#[cfg(ktest)]
mod tests {
    use core::ops::Range;

    use super::MemoryMap;
    use crate::kern::ktest::ktest;
    use crate::vm::{Error, PAGE_SIZE as P, PhysAddr};

    /// A made-up base address: the maps here are never used for real memory.
    const BASE: usize = 0x8000_0000;

    fn pa(offset: usize) -> PhysAddr {
        PhysAddr::new(BASE + offset)
    }

    /// Checks the free regions, as offsets from [`BASE`].
    fn assert_free(map: &MemoryMap, expected: &[Range<usize>]) {
        let mut free = map.free_regions();
        for want in expected {
            assert_eq!(free.next(), Some(pa(want.start)..pa(want.end)));
        }
        assert_eq!(free.next(), None);
    }

    ktest! {
        fn add_rounds_in() {
            let mut map = MemoryMap::new();
            map.add(pa(1), 3 * P).unwrap();
            assert_free(&map, &[P..3 * P]);

            // Less than a page, and only partial pages: nothing to add.
            map.add(pa(10 * P + 5), 100).unwrap();
            map.add(pa(20 * P + 1), P).unwrap();
            assert_free(&map, &[P..3 * P]);
        }

        fn reserve_rounds_out() {
            let mut map = MemoryMap::new();
            map.add(pa(0), 10 * P).unwrap();
            // Inside one page, and straddling two.
            map.reserve(pa(2 * P + 0x10), 0x20).unwrap();
            map.reserve(pa(5 * P - 1), 2).unwrap();
            assert_free(&map, &[0..2 * P, 3 * P..4 * P, 6 * P..10 * P]);
        }

        fn reserve_before_add() {
            let mut map = MemoryMap::new();
            map.reserve(pa(2 * P), P).unwrap();
            map.add(pa(0), 4 * P).unwrap();
            assert_free(&map, &[0..2 * P, 3 * P..4 * P]);
        }

        fn reserve_outside_memory() {
            let mut map = MemoryMap::new();
            map.add(pa(4 * P), 4 * P).unwrap();
            map.reserve(pa(0), 2 * P).unwrap();
            map.reserve(pa(20 * P), P).unwrap();
            map.reserve(pa(2 * P), 3 * P).unwrap();
            assert_free(&map, &[5 * P..8 * P]);
        }

        fn alloc_takes_lowest_fit() {
            let mut map = MemoryMap::new();
            map.add(pa(0), 2 * P).unwrap();
            map.add(pa(10 * P), 10 * P).unwrap();

            // Too big for the first region.
            assert_eq!(map.alloc(3 * P, P).unwrap(), pa(10 * P));
            // Fits the first region again.
            assert_eq!(map.alloc(P, P).unwrap(), pa(0));
            assert_free(&map, &[P..2 * P, 13 * P..20 * P]);
        }

        fn alloc_aligns() {
            let mut map = MemoryMap::new();
            // Four pages, but not four aligned ones.
            map.add(pa(P), 4 * P).unwrap();
            map.add(pa(8 * P), 8 * P).unwrap();

            assert_eq!(map.alloc(4 * P, 4 * P).unwrap(), pa(8 * P));
            // Within a region, the start moves up to the alignment.
            assert_eq!(map.alloc(P, 2 * P).unwrap(), pa(2 * P));
            assert_free(&map, &[P..2 * P, 3 * P..5 * P, 12 * P..16 * P]);
        }

        fn alloc_rounds_to_pages() {
            let mut map = MemoryMap::new();
            map.add(pa(0), 8 * P).unwrap();

            // One byte takes a page, and the next allocation doesn't overlap it.
            assert_eq!(map.alloc(1, 1).unwrap(), pa(0));
            assert_eq!(map.alloc(1, 1).unwrap(), pa(P));
            // A page and a byte takes two pages.
            assert_eq!(map.alloc(P + 1, 8).unwrap(), pa(2 * P));
            assert_free(&map, &[4 * P..8 * P]);
        }

        fn alloc_out_of_memory() {
            let mut map = MemoryMap::new();
            assert!(matches!(map.alloc(P, P), Err(Error::OutOfMemory)));

            map.add(pa(0), 2 * P).unwrap();
            assert!(matches!(map.alloc(3 * P, P), Err(Error::OutOfMemory)));
            assert_free(&map, &[0..2 * P]);

            assert_eq!(map.alloc(2 * P, P).unwrap(), pa(0));
            assert!(matches!(map.alloc(P, P), Err(Error::OutOfMemory)));
            assert_free(&map, &[]);
        }
    }
}
