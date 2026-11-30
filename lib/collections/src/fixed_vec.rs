// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! A vector with its capacity fixed in its type.

use core::{
    fmt,
    mem::MaybeUninit,
    ops::{Deref, DerefMut},
    ptr, slice,
};

/// A vector of up to `N` elements of type `T`, stored inline, so it needs no
/// allocator.
///
/// Adding to a full one gives the element back as the error. An index past
/// the elements is a bug, and panics, as it does for a slice.
///
/// It dereferences to a slice of its elements, for everything that doesn't
/// change how many there are.
pub struct FixedVec<T, const N: usize> {
    /// The first `len` are initialized; the rest aren't.
    elems: [MaybeUninit<T>; N],
    len: usize,
}

impl<T, const N: usize> FixedVec<T, N> {
    pub const fn new() -> Self {
        Self {
            elems: [const { MaybeUninit::uninit() }; N],
            len: 0,
        }
    }

    pub const fn capacity(&self) -> usize {
        N
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn is_full(&self) -> bool {
        self.len == N
    }

    /// Appends `value`, or gives it back if the vector is full.
    pub fn push(&mut self, value: T) -> Result<(), T> {
        if self.is_full() {
            return Err(value);
        }
        self.elems[self.len].write(value);
        self.len += 1;
        Ok(())
    }

    /// Inserts `value` at `index`, moving the elements from there up by one,
    /// or gives it back if the vector is full.
    ///
    /// # Panics
    ///
    /// If `index` is past the length.
    pub fn insert(&mut self, index: usize, value: T) -> Result<(), T> {
        assert!(
            index <= self.len,
            "insertion index {index} is past the length {}",
            self.len
        );
        if self.is_full() {
            return Err(value);
        }
        // SAFETY: `index <= len < N`, so `index` and the elements from it,
        // moved up by one, are all in the array. The `len - index` elements
        // moved are initialized; `copy` allows the ranges to overlap. The
        // slot at `index` is then written, so the first `len + 1` are all
        // initialized.
        unsafe {
            let at = self.elems.as_mut_ptr().cast::<T>().add(index);
            ptr::copy(at, at.add(1), self.len - index);
            at.write(value);
        }
        self.len += 1;
        Ok(())
    }

    /// Removes and returns the last element, if any.
    pub fn pop(&mut self) -> Option<T> {
        if self.is_empty() {
            return None;
        }
        self.len -= 1;
        // SAFETY: The old last element is initialized, and it's no longer
        // counted, so it's read out only this once.
        Some(unsafe { self.elems[self.len].assume_init_read() })
    }

    /// Removes and returns the element at `index`, moving the ones after it
    /// down by one.
    ///
    /// # Panics
    ///
    /// If `index` isn't an element's.
    pub fn remove(&mut self, index: usize) -> T {
        assert!(
            index < self.len,
            "removal index {index} is past the length {}",
            self.len
        );
        // SAFETY: `index < len`, so the element is initialized, and it's read
        // out once. The `len - index - 1` initialized elements after it then
        // move down over it, and `len` stops counting the old last slot.
        unsafe {
            let at = self.elems.as_mut_ptr().cast::<T>().add(index);
            let value = at.read();
            ptr::copy(at.add(1), at, self.len - index - 1);
            self.len -= 1;
            value
        }
    }

    /// Drops the elements from `len` on, if there are any.
    pub fn truncate(&mut self, len: usize) {
        if len >= self.len {
            return;
        }
        let tail: *mut [T] = &mut self.as_mut_slice()[len..];
        // The length shrinks first, so if dropping an element panics, the
        // rest leak rather than being dropped twice.
        self.len = len;
        // SAFETY: The tail's elements are initialized, and no longer
        // counted, so they're dropped only here.
        unsafe { ptr::drop_in_place(tail) };
    }

    /// Drops every element.
    pub fn clear(&mut self) {
        self.truncate(0);
    }

    pub fn as_slice(&self) -> &[T] {
        // SAFETY: The first `len` elements are initialized.
        unsafe { slice::from_raw_parts(self.elems.as_ptr().cast::<T>(), self.len) }
    }

    pub fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: The first `len` elements are initialized.
        unsafe { slice::from_raw_parts_mut(self.elems.as_mut_ptr().cast::<T>(), self.len) }
    }
}

impl<T, const N: usize> Drop for FixedVec<T, N> {
    fn drop(&mut self) {
        self.clear();
    }
}

impl<T, const N: usize> Default for FixedVec<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone, const N: usize> Clone for FixedVec<T, N> {
    fn clone(&self) -> Self {
        let mut clone = Self::new();
        for elem in self {
            // The clone has the same capacity, so it can't fill up.
            let pushed = clone.push(elem.clone());
            debug_assert!(pushed.is_ok());
        }
        clone
    }
}

impl<T, const N: usize> Deref for FixedVec<T, N> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T, const N: usize> DerefMut for FixedVec<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.as_mut_slice()
    }
}

impl<'a, T, const N: usize> IntoIterator for &'a FixedVec<T, N> {
    type Item = &'a T;
    type IntoIter = slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T, const N: usize> IntoIterator for &'a mut FixedVec<T, N> {
    type Item = &'a mut T;
    type IntoIter = slice::IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<T: PartialEq, const N: usize> PartialEq for FixedVec<T, N> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<T: Eq, const N: usize> Eq for FixedVec<T, N> {}

impl<T: fmt::Debug, const N: usize> fmt::Debug for FixedVec<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::FixedVec;

    #[test]
    fn push_until_full() {
        let mut v = FixedVec::<u32, 3>::new();
        for i in 0..3 {
            assert_eq!(v.push(i), Ok(()));
        }
        assert!(v.is_full());
        assert_eq!(v.push(3), Err(3));
        assert_eq!(*v, [0, 1, 2]);
    }

    #[test]
    fn insert_anywhere() {
        let mut v = FixedVec::<u32, 4>::new();
        v.insert(0, 2).unwrap();
        v.insert(0, 0).unwrap();
        v.insert(1, 1).unwrap();
        v.insert(3, 3).unwrap();
        assert_eq!(*v, [0, 1, 2, 3]);
        assert_eq!(v.insert(2, 9), Err(9));
        assert_eq!(*v, [0, 1, 2, 3]);
    }

    #[test]
    #[should_panic(expected = "past the length")]
    fn insert_past_the_end() {
        let mut v = FixedVec::<u32, 4>::new();
        let _ = v.insert(1, 0);
    }

    #[test]
    fn remove_and_pop() {
        let mut v = FixedVec::<u32, 4>::new();
        for i in 0..4 {
            v.push(i).unwrap();
        }
        assert_eq!(v.remove(1), 1);
        assert_eq!(*v, [0, 2, 3]);
        assert_eq!(v.remove(2), 3);
        assert_eq!(v.pop(), Some(2));
        assert_eq!(v.remove(0), 0);
        assert!(v.is_empty());
        assert_eq!(v.pop(), None);
    }

    #[test]
    #[should_panic(expected = "past the length")]
    fn remove_past_the_end() {
        let mut v = FixedVec::<u32, 4>::new();
        v.push(0).unwrap();
        v.remove(1);
    }

    /// Every element is dropped exactly once, whichever way it leaves.
    #[test]
    fn drops_each_once() {
        let counted = Rc::new(());
        let mut v = FixedVec::<Rc<()>, 8>::new();
        for _ in 0..6 {
            v.push(Rc::clone(&counted)).unwrap();
        }
        assert_eq!(Rc::strong_count(&counted), 7);

        drop(v.remove(0));
        drop(v.pop());
        assert_eq!(Rc::strong_count(&counted), 5);

        v.truncate(2);
        assert_eq!(Rc::strong_count(&counted), 3);

        let clone = v.clone();
        assert_eq!(Rc::strong_count(&counted), 5);
        drop(clone);
        drop(v);
        assert_eq!(Rc::strong_count(&counted), 1);
    }

    #[test]
    fn zero_sized() {
        let mut v = FixedVec::<(), 2>::new();
        v.push(()).unwrap();
        v.insert(0, ()).unwrap();
        assert_eq!(v.push(()), Err(()));
        v.remove(1);
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn zero_capacity() {
        let mut v = FixedVec::<u32, 0>::new();
        assert!(v.is_full());
        assert_eq!(v.push(1), Err(1));
        assert_eq!(v.insert(0, 1), Err(1));
        assert_eq!(v.pop(), None);
    }
}
