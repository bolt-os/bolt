// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Physical Memory

mod memory_map;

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

/// Allocates `size` bytes of free physical memory, aligned to `align`, for good.
///
/// The memory comes from the lowest free region that fits, rounded to whole pages, and is
/// reserved so nothing else gets it. It's meant for allocations made before the page
/// allocator exists, which are never freed.
///
/// # Errors
///
/// [`Error::OutOfMemory`](crate::Error::OutOfMemory) if no free region fits, or
/// [`Error::NoSpace`](crate::Error::NoSpace) if the map has no room to record the reservation.
///
/// # Panics
///
/// If `align` isn't a power of two.
pub fn alloc_region(size: usize, align: usize) -> Result<PhysAddr> {
    MEMORY_MAP.lock().alloc(size, align)
}

pub(super) fn bootstrap() {
    let map = MEMORY_MAP.lock();

    for range in map.free_regions() {
        println!("vm::phys: {range:?}");
    }
}
