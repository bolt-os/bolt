// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Physical Memory

use core::ops::Range;

use collections::FixedVec;

use crate::{
    kern::{
        console::println,
        sync::{SpinLevel, SpinMutex},
    },
    vm::{Error, PAGE_SIZE, PhysAddr, Result},
};

const INIT_MAP_LEN: usize = 16;

static INIT_MAP: SpinMutex<FixedVec<Range<PhysAddr>, INIT_MAP_LEN>> =
    SpinMutex::new(FixedVec::new(), SpinLevel::High);

/// Adds a region of memory to the initial free memory map.
///
/// The region is shrunk to a whole number of pages, then merged with any region in the map
/// which overlaps or touches it.
pub fn add_region(addr: PhysAddr, size: usize) -> Result<()> {
    let end = (addr + size).align_down(PAGE_SIZE);
    let addr = addr.align_up(PAGE_SIZE);

    if addr >= end {
        return Ok(());
    }

    let mut map = INIT_MAP.lock();

    let first = map.partition_point(|r| r.end < addr);
    let last = map.partition_point(|r| r.start <= end);
    if first == last {
        map.insert(first, addr..end)
            .map_err(|_| Error::InitMapFull)?;
        return Ok(());
    }

    let start = addr.min(map[first].start);
    let end = end.max(map[last - 1].end);
    map[first] = start..end;

    for _ in first + 1..last {
        map.remove(first + 1);
    }

    Ok(())
}

/// Removes a region of memory from the initial free memory map.
///
/// The region is expanded to a whole number of pages. Each region in the map which overlaps
/// the removed region is trimmed, split, or dropped. Any part of the region which is not present
/// in the map is ignored.
pub fn remove_region(addr: PhysAddr, size: usize) -> Result<()> {
    if size == 0 {
        return Ok(());
    }

    let end = (addr + size).align_up(PAGE_SIZE);
    let addr = addr.align_down(PAGE_SIZE);

    let mut map = INIT_MAP.lock();

    let mut index = map.partition_point(|r| r.end <= addr);

    while index < map.len() && map[index].start < end {
        let r = &mut map[index];
        match (r.start < addr, end < r.end) {
            (false, false) => {
                map.remove(index);
            }
            (false, true) => {
                r.start = end;
                break;
            }
            (true, false) => {
                r.end = addr;
                index += 1;
            }
            (true, true) => {
                let tail = end..r.end;
                map.insert(index + 1, tail)
                    .map_err(|_| Error::InitMapFull)?;
                map[index].end = addr;
                break;
            }
        }
    }

    Ok(())
}

pub(super) fn bootstrap() {
    let map = INIT_MAP.lock();

    for range in &*map {
        println!("vm::phys: {range:?}");
    }
}
