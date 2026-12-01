// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Physical Memory

mod memory_map;
mod page;
mod page_array;

pub(super) use page::Page;

use crate::{
    Result,
    kern::{
        console::println,
        sync::{SpinLevel, SpinMutex},
    },
    vm::{PhysAddr, phys::memory_map::MemoryMap},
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

pub(super) fn bootstrap() {
    let mut map = MEMORY_MAP.lock();

    page_array::init(&mut map);

    for range in map.free_regions() {
        println!("vm::phys: free {range:?}");
    }
}
