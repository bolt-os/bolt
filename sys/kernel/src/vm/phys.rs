// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Physical Memory

mod buddy;
mod memory_map;
pub mod page;
mod page_array;

pub(super) use buddy::Link as PageListLink;
pub(super) use page::Page;
pub(super) use page_array::PageIndex;

use crate::{
    Error, Result,
    kern::{
        console::println,
        sync::{SpinLevel, SpinMutex},
    },
    vm::{
        PhysAddr,
        phys::{buddy::BuddyAllocator, memory_map::MemoryMap, page::PageState},
    },
};

static MEMORY_MAP: SpinMutex<MemoryMap> = SpinMutex::new(MemoryMap::new(), SpinLevel::High);

/// Adds a region of physical memory to the boot memory map.
///
/// Only the whole pages inside the region are added. Regions may overlap or touch.
///
/// # Errors
///
/// [`Error::NoSpace`](crate::Error::NoSpace) if the map has no room for another range.
pub fn add_region(addr: PhysAddr, size: usize) -> Result<()> {
    MEMORY_MAP.lock().add(addr, size)
}

/// Reserves a region of physical memory, so it's never handed out as free.
///
/// Every page the region touches is reserved. A reservation applies whether its memory is
/// added before or after it, and a region outside all memory is harmless.
///
/// # Errors
///
/// [`Error::NoSpace`](crate::Error::NoSpace) if the map has no room for another range.
pub fn reserve_region(addr: PhysAddr, size: usize) -> Result<()> {
    MEMORY_MAP.lock().reserve(addr, size)
}

/// Returns the [`Page`] for the page of memory containing `pa`, or `None` if `pa` isn't in
/// memory.
pub fn page_of(pa: PhysAddr) -> Option<&'static Page> {
    page_array::get().page_of(pa)
}

/// The page allocator.
// XXX: This becomes an adaptive `Mutex` later.
static PAGE_ALLOCATOR: SpinMutex<BuddyAllocator> =
    SpinMutex::new(BuddyAllocator::new(), SpinLevel::Device);

/// Allocates a single page of physical memory.
///
/// The contents of the page are not cleared.
///
/// # Errors
///
/// [`OutOfMemory`](Error::OutOfMemory) when there are no pages left.
pub fn alloc_page() -> Result<&'static Page> {
    let mut allocator = PAGE_ALLOCATOR.lock();
    let page = allocator.alloc_block(0).ok_or(Error::OutOfMemory)?;

    page.set_state(PageState::Allocated);

    Ok(page)
}

/// Frees a page of physical memory.
///
/// The page must have previously been allocated by a call to [`alloc_page()`].
///
/// # Panics
///
/// If the page is not currently allocated.
pub fn free_page(page: &'static Page) {
    assert_eq!(
        page.state(),
        PageState::Allocated,
        "cannot free page that isn't allocated"
    );

    let mut allocator = PAGE_ALLOCATOR.lock();

    page.set_state(PageState::Free);

    allocator.free_block(page, 0);
}

pub(super) fn bootstrap() {
    let mut map = MEMORY_MAP.lock();

    page_array::init(&mut map);

    let mut allocator = PAGE_ALLOCATOR.lock();
    for range in map.free_regions() {
        allocator.add_region(range);
    }

    for range in map.free_regions() {
        println!("vm::phys: free {range:?}");
    }
}
