// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// SPDX-FileCopyrightText:  2022-2026 xvanc <xvanc@trpn.cc>
// SPDX-FileCopyrightText:  2006-2009 YAMAMOTO Takashi

//! The intrusive lists boundary tags are kept on: the arena's ordered segment list, and the
//! queues (free lists and hash buckets).
//!
//! Every function taking a `*mut Bt` needs a live tag of the list's arena, reached under the
//! arena's lock.

use core::ptr;

use super::Bt;

#[derive(Debug)]
pub struct LinkedListLink {
    pub(super) prev: *mut Bt,
    pub(super) next: *mut Bt,
}

impl Default for LinkedListLink {
    fn default() -> Self {
        Self::new()
    }
}

impl LinkedListLink {
    pub(super) const fn new() -> LinkedListLink {
        Self {
            prev: ptr::null_mut(),
            next: ptr::null_mut(),
        }
    }
}

/// Segment list
///
/// Manages a collection of [`Bt`]s using `segment_list_link`.
#[derive(Debug)]
pub struct SegmentList {
    pub(super) head: *mut Bt,
    pub(super) tail: *mut Bt,
}

impl Default for SegmentList {
    fn default() -> Self {
        Self::new()
    }
}

impl SegmentList {
    pub(super) const fn new() -> Self {
        Self {
            head: ptr::null_mut(),
            tail: ptr::null_mut(),
        }
    }

    fn insertion_point(&self, base: usize) -> (*mut Bt, *mut Bt) {
        let mut prev = ptr::null_mut();
        let mut next = self.head;
        while !next.is_null() {
            // SAFETY: Every tag on the list is live (see the module documentation).
            unsafe {
                if (*next).base > base {
                    break;
                }
                prev = next;
                next = (*next).segment_list_link.next;
            }
        }
        (prev, next)
    }

    pub(super) unsafe fn insert_ordered(&mut self, bt: *mut Bt) {
        // SAFETY: `bt` is live and on no segment list, and so are its new neighbors (see the
        // module documentation).
        unsafe {
            let (prev, next) = self.insertion_point((*bt).base);

            (*bt).segment_list_link.prev = prev;
            (*bt).segment_list_link.next = next;

            if prev.is_null() {
                self.head = bt;
            } else {
                (*prev).segment_list_link.next = bt;
            }
            if next.is_null() {
                self.tail = bt;
            } else {
                (*next).segment_list_link.prev = bt;
            }
        }
    }

    pub(super) unsafe fn insert_ordered_span(&mut self, span: *mut Bt, free: *mut Bt) {
        // SAFETY: Both tags are live and on no segment list, and so are their new neighbors.
        unsafe {
            debug_assert_eq!((*span).base, (*free).base);
            debug_assert_eq!((*span).size, (*free).size);

            let (prev, next) = self.insertion_point((*span).base);

            (*span).segment_list_link.prev = prev;
            (*span).segment_list_link.next = free;
            (*free).segment_list_link.prev = span;
            (*free).segment_list_link.next = next;

            if prev.is_null() {
                self.head = span;
            } else {
                (*prev).segment_list_link.next = span;
            }
            if next.is_null() {
                self.tail = free;
            } else {
                (*next).segment_list_link.prev = free;
            }
        }
    }

    pub(super) unsafe fn remove(&mut self, bt: *mut Bt) {
        // SAFETY: `bt` is live and on this list, and so are its neighbors.
        unsafe {
            let prev = (*bt).segment_list_link.prev;
            let next = (*bt).segment_list_link.next;

            if prev.is_null() {
                self.head = next;
            } else {
                (*prev).segment_list_link.next = next;
            }
            if next.is_null() {
                self.tail = prev;
            } else {
                (*next).segment_list_link.prev = prev;
            }
        }
    }
}

/// Segment queue
///
/// Manages a collection of [`Bt`]s using `segment_queue_link`.
#[derive(Debug)]
pub struct SegmentQueue {
    pub(super) head: *mut Bt,
    pub(super) tail: *mut Bt,
}

impl SegmentQueue {
    pub const EMPTY: Self = Self::new();

    pub(super) const fn new() -> Self {
        Self {
            head: ptr::null_mut(),
            tail: ptr::null_mut(),
        }
    }

    pub(super) unsafe fn insert_head(&mut self, bt: *mut Bt) {
        let prev = ptr::null_mut();
        let next = self.head;
        // SAFETY: `bt` is live and in no queue, and the old head is live.
        unsafe {
            (*bt).segment_queue_link.prev = prev;
            (*bt).segment_queue_link.next = next;
            self.head = bt;
            if next.is_null() {
                self.tail = bt;
            } else {
                (*next).segment_queue_link.prev = bt;
            }
        }
    }

    pub(super) unsafe fn remove(&mut self, bt: *mut Bt) {
        // SAFETY: `bt` is live and in this queue, and so are its neighbors.
        unsafe {
            let prev = (*bt).segment_queue_link.prev;
            let next = (*bt).segment_queue_link.next;
            if prev.is_null() {
                self.head = next;
            } else {
                (*prev).segment_queue_link.next = next;
            }
            if next.is_null() {
                self.tail = prev;
            } else {
                (*next).segment_queue_link.prev = prev;
            }
        }
    }
}
