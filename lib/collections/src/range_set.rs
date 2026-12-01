// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Fixed-size set of half-open ranges.

use core::{iter::FusedIterator, ops::Range, slice};

use crate::FixedVec;

/// A fixed-size set of half-open ranges.
///
/// The ranges in the set are kept sorted and disjoint, with touching ranges merged.
#[derive(Clone, Debug)]
pub struct FixedRangeSet<T, const N: usize>(FixedVec<Range<T>, N>);

impl<T: Ord + Copy, const N: usize> FixedRangeSet<T, N> {
    /// Creates a new, empty set.
    pub const fn new() -> FixedRangeSet<T, N> {
        Self(FixedVec::new())
    }

    /// Returns the number of ranges in the set.
    ///
    /// Touching ranges are merged, so this counts disjoint ranges, not inserted ones.
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` if the set contains no ranges.
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Inserts `range` into the set.
    ///
    /// The range is merged with any ranges in the set which overlap or touch it. An empty
    /// range is ignored.
    ///
    /// # Errors
    ///
    /// Fails if the set is full and insertion would require a new slot, returning `range`.
    /// The set is left unchanged.
    pub fn insert(&mut self, range: Range<T>) -> Result<(), Range<T>> {
        if range.is_empty() {
            return Ok(());
        }

        let first = self.0.partition_point(|r| r.end < range.start);
        let last = self.0.partition_point(|r| r.start <= range.end);

        if first == last {
            self.0.insert(first, range.clone()).map_err(|_| range)?;
            return Ok(());
        }

        let start = range.start.min(self.0[first].start);
        let end = range.end.max(self.0[last - 1].end);
        self.0[first] = start..end;

        for _ in first + 1..last {
            self.0.remove(first + 1);
        }

        Ok(())
    }

    /// Removes `range` from the set.
    ///
    /// Each range in the set which overlaps `range` is either trimmed, split, or dropped.
    /// An empty range is ignored.
    ///
    /// # Errors
    ///
    /// Fails if the set is full and removal would require a new slot, returning `range`.
    /// The set is left unchanged.
    pub fn remove(&mut self, range: Range<T>) -> Result<(), Range<T>> {
        if range.is_empty() {
            return Ok(());
        }

        let mut index = self.0.partition_point(|r| r.end <= range.start);

        while index < self.0.len() && self.0[index].start < range.end {
            let r = &mut self.0[index];

            match (r.start < range.start, range.end < r.end) {
                (false, false) => {
                    self.0.remove(index);
                }
                (false, true) => {
                    r.start = range.end;
                    break;
                }
                (true, false) => {
                    r.end = range.start;
                    index += 1;
                }
                (true, true) => {
                    let tail = range.end..r.end;
                    self.0.insert(index + 1, tail).map_err(|_| range.clone())?;
                    self.0[index].end = range.start;
                    break;
                }
            }
        }

        Ok(())
    }

    /// Returns an iterator over the ranges in the set, in ascending order.
    pub fn iter(&self) -> slice::Iter<'_, Range<T>> {
        self.0.iter()
    }

    /// Returns the ranges in the set as a slice.
    ///
    /// The ranges are in ascending order, none of them are empty, and no two overlap or touch.
    pub fn as_slice(&self) -> &[Range<T>] {
        self.0.as_slice()
    }

    /// Returns an iterator over the parts of this set's ranges which aren't covered by `other`.
    ///
    /// The ranges are yielded in ascending order, and none of them are empty.
    pub fn difference<'a, const M: usize>(
        &'a self,
        other: &'a FixedRangeSet<T, M>,
    ) -> Difference<'a, T> {
        Difference {
            ranges: self.0.iter(),
            excluded: other.0.as_slice(),
            current: None,
        }
    }
}

// Implemented without `derive` because we don't need `T: Default`.
impl<T: Ord + Copy, const N: usize> Default for FixedRangeSet<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, T, const N: usize> IntoIterator for &'a FixedRangeSet<T, N> {
    type IntoIter = slice::Iter<'a, Range<T>>;

    type Item = &'a Range<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// An iterator over the ranges in one set which aren't covered by another.
///
/// Returned by [`FixedRangeSet::difference()`].
#[derive(Clone, Debug)]
pub struct Difference<'a, T> {
    ranges: slice::Iter<'a, Range<T>>,
    excluded: &'a [Range<T>],
    current: Option<Range<T>>,
}

impl<T: Ord + Copy> Iterator for Difference<'_, T> {
    type Item = Range<T>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let current = match self.current.take() {
                Some(current) => current,
                None => self.ranges.next()?.clone(),
            };

            // Skip exclusions that end before `current` starts.
            while let Some((exclude, rest)) = self.excluded.split_first()
                && exclude.end <= current.start
            {
                self.excluded = rest;
            }

            let Some(excluded) = self.excluded.first() else {
                return Some(current);
            };

            // `current` is entirely before `excluded`.
            if excluded.start >= current.end {
                return Some(current);
            }

            // `excluded` overlaps `current`, keep what's past it.
            if excluded.end < current.end {
                self.current = Some(excluded.end..current.end);
            }
            if current.start < excluded.start {
                return Some(current.start..excluded.start);
            }

            // `excluded` covers the start of `current`, go on with the rest.
        }
    }
}

impl<T: Ord + Copy> FusedIterator for Difference<'_, T> {}

#[cfg(test)]
// The tests write sets as slices of ranges, so one-element slices like `[0..10]` are intended,
// and so are the inverted ranges.
#[allow(clippy::single_range_in_vec_init, clippy::reversed_empty_ranges)]
mod tests {
    use core::ops::Range;

    use super::FixedRangeSet;

    type Set = FixedRangeSet<u32, 4>;

    /// Builds a set by inserting `ranges` in order.
    fn set(ranges: &[Range<u32>]) -> Set {
        let mut set = Set::new();
        for range in ranges {
            set.insert(range.clone()).unwrap();
        }
        set
    }

    fn ranges(set: &Set) -> &[Range<u32>] {
        set.as_slice()
    }

    #[test]
    fn insert_keeps_order() {
        let mut s = set(&[20..30]);
        s.insert(0..10).unwrap();
        s.insert(40..50).unwrap();
        s.insert(32..35).unwrap();
        assert_eq!(ranges(&s), [0..10, 20..30, 32..35, 40..50]);
    }

    #[test]
    fn insert_merges_with_previous() {
        let mut s = set(&[0..10, 20..30]);
        s.insert(10..15).unwrap();
        assert_eq!(ranges(&s), [0..15, 20..30]);
        s.insert(5..18).unwrap();
        assert_eq!(ranges(&s), [0..18, 20..30]);
    }

    #[test]
    fn insert_merges_with_next() {
        let mut s = set(&[0..10, 20..30]);
        s.insert(15..20).unwrap();
        assert_eq!(ranges(&s), [0..10, 15..30]);
        s.insert(12..25).unwrap();
        assert_eq!(ranges(&s), [0..10, 12..30]);
    }

    #[test]
    fn insert_joins_neighbors() {
        let mut s = set(&[0..10, 20..30]);
        s.insert(10..20).unwrap();
        assert_eq!(ranges(&s), [0..30]);
    }

    #[test]
    fn insert_covers_several() {
        let mut s = set(&[0..10, 20..30, 40..50, 60..70]);
        s.insert(5..45).unwrap();
        assert_eq!(ranges(&s), [0..50, 60..70]);
        s.insert(0..100).unwrap();
        assert_eq!(ranges(&s), [0..100]);
    }

    #[test]
    fn insert_inside_existing() {
        let mut s = set(&[0..10]);
        s.insert(3..6).unwrap();
        assert_eq!(ranges(&s), [0..10]);
        s.insert(0..10).unwrap();
        assert_eq!(ranges(&s), [0..10]);
    }

    #[test]
    fn insert_empty_or_inverted() {
        let mut s = set(&[0..10]);
        s.insert(20..20).unwrap();
        s.insert(10..10).unwrap();
        s.insert(30..25).unwrap();
        assert_eq!(ranges(&s), [0..10]);
    }

    #[test]
    fn insert_into_full() {
        let mut s = set(&[0..10, 20..30, 40..50, 60..70]);
        assert_eq!(s.insert(80..90), Err(80..90));
        assert_eq!(ranges(&s), [0..10, 20..30, 40..50, 60..70]);

        // Merging needs no new slot, so it works even when the set is full.
        s.insert(70..75).unwrap();
        assert_eq!(ranges(&s), [0..10, 20..30, 40..50, 60..75]);
    }

    #[test]
    fn remove_whole_range() {
        let mut s = set(&[0..10, 20..30]);
        s.remove(0..10).unwrap();
        assert_eq!(ranges(&s), [20..30]);
        s.remove(15..35).unwrap();
        assert!(s.is_empty());
    }

    #[test]
    fn remove_start() {
        let mut s = set(&[10..20]);
        s.remove(5..15).unwrap();
        assert_eq!(ranges(&s), [15..20]);
        s.remove(15..16).unwrap();
        assert_eq!(ranges(&s), [16..20]);
    }

    #[test]
    fn remove_end() {
        let mut s = set(&[10..20]);
        s.remove(15..25).unwrap();
        assert_eq!(ranges(&s), [10..15]);
        s.remove(14..15).unwrap();
        assert_eq!(ranges(&s), [10..14]);
    }

    #[test]
    fn remove_splits() {
        let mut s = set(&[0..30]);
        s.remove(10..20).unwrap();
        assert_eq!(ranges(&s), [0..10, 20..30]);
    }

    #[test]
    fn remove_spans_several() {
        let mut s = set(&[0..10, 20..30, 40..50, 60..70]);
        s.remove(5..65).unwrap();
        assert_eq!(ranges(&s), [0..5, 65..70]);
    }

    #[test]
    fn remove_misses() {
        let mut s = set(&[10..20, 30..40]);
        s.remove(0..10).unwrap();
        s.remove(20..30).unwrap();
        s.remove(40..50).unwrap();
        assert_eq!(ranges(&s), [10..20, 30..40]);

        let mut empty = Set::new();
        empty.remove(0..10).unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn remove_empty_or_inverted() {
        let mut s = set(&[0..10]);
        s.remove(5..5).unwrap();
        s.remove(8..2).unwrap();
        assert_eq!(ranges(&s), [0..10]);
    }

    #[test]
    fn remove_split_in_full() {
        let mut s = set(&[0..10, 20..30, 40..50, 60..70]);
        assert_eq!(s.remove(42..45), Err(42..45));
        assert_eq!(ranges(&s), [0..10, 20..30, 40..50, 60..70]);

        // Removals that don't split need no new slot.
        s.remove(0..5).unwrap();
        s.remove(25..30).unwrap();
        s.remove(60..70).unwrap();
        assert_eq!(ranges(&s), [5..10, 20..25, 40..50]);
    }

    /// The ranges of `a` not covered by `b`.
    fn difference(a: &[Range<u32>], b: &[Range<u32>]) -> Vec<Range<u32>> {
        set(a).difference(&set(b)).collect()
    }

    #[test]
    fn difference_without_exclusions() {
        assert_eq!(difference(&[0..10, 20..30], &[]), [0..10, 20..30]);
        assert_eq!(difference(&[], &[0..10]), []);
    }

    #[test]
    fn difference_covers_everything() {
        assert_eq!(difference(&[0..10, 20..30], &[0..30]), []);
        assert_eq!(difference(&[10..20], &[10..20]), []);
    }

    #[test]
    fn difference_several_in_one_range() {
        assert_eq!(
            difference(&[0..100], &[10..20, 30..40, 50..60]),
            [0..10, 20..30, 40..50, 60..100]
        );
    }

    #[test]
    fn difference_exclusion_spans_ranges() {
        // The exclusion reaches past the first range and must still apply to the second.
        assert_eq!(difference(&[0..10, 20..30], &[5..25]), [0..5, 25..30]);
        assert_eq!(
            difference(&[0..10, 20..30, 40..50], &[5..45]),
            [0..5, 45..50]
        );
    }

    #[test]
    fn difference_exclusions_elsewhere() {
        // Only before, only after, and only in the gaps.
        assert_eq!(difference(&[10..20], &[0..5]), [10..20]);
        assert_eq!(difference(&[10..20], &[30..40]), [10..20]);
        assert_eq!(difference(&[0..10, 20..30], &[12..18]), [0..10, 20..30]);
    }

    #[test]
    fn difference_exclusions_touch_edges() {
        assert_eq!(difference(&[10..20], &[0..10, 20..30]), [10..20]);
        assert_eq!(difference(&[10..20], &[5..10, 10..12]), [12..20]);
        assert_eq!(difference(&[10..20], &[18..20]), [10..18]);
        assert_eq!(difference(&[10..20], &[10..11, 19..20]), [11..19]);
    }

    /// Checks over generated inputs that a failed `insert` or `remove` leaves the set unchanged.
    #[test]
    fn failure_leaves_set_unchanged() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move |bound: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % u64::from(bound)) as u32
        };

        let mut failures = 0;
        let rounds = if cfg!(miri) { 200 } else { 20_000 };
        // The small capacity keeps the set full most of the time, so both operations fail often.
        let mut s = Set::new();
        for _ in 0..rounds {
            let a = next(41);
            let b = next(41);
            let r = a.min(b)..a.max(b);
            let before = ranges(&s).to_vec();
            let result = if next(2) == 0 {
                s.insert(r.clone())
            } else {
                s.remove(r.clone())
            };
            if let Err(returned) = result {
                failures += 1;
                assert_eq!(returned, r);
                assert_eq!(ranges(&s), before, "changed by a failed operation on {r:?}");
            }
        }
        assert!(failures > 0, "no operation failed, so nothing was checked");
    }

    /// Compares every operation against a bitmap of `0..64`, over generated inputs.
    #[test]
    fn matches_bitmap() {
        type Big = FixedRangeSet<u32, 32>;

        fn bits(r: &Range<u32>) -> u64 {
            (r.start..r.end).fold(0, |acc, i| acc | 1 << i)
        }
        fn set_bits(s: &Big) -> u64 {
            s.0.iter().fold(0, |acc, r| acc | bits(r))
        }
        fn iter_bits(ranges: impl Iterator<Item = Range<u32>>) -> u64 {
            ranges.fold(0, |acc, r| {
                assert!(!r.is_empty(), "empty range {r:?}");
                acc | bits(&r)
            })
        }
        fn assert_canonical(s: &Big) {
            for pair in s.0.windows(2) {
                assert!(
                    pair[0].end < pair[1].start,
                    "not sorted and merged: {pair:?}"
                );
            }
            for r in &s.0 {
                assert!(!r.is_empty(), "empty range {r:?}");
            }
        }

        // A small fixed-seed generator, so failures reproduce.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move |bound: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % u64::from(bound)) as u32
        };
        let mut range = move || {
            let a = next(65);
            let b = next(65);
            a.min(b)..a.max(b)
        };

        // Miri is far slower, and a few rounds cover the unsafe code it checks.
        let rounds = if cfg!(miri) { 50 } else { 2000 };
        for _ in 0..rounds {
            let (mut a, mut b) = (Big::new(), Big::new());
            let (mut a_bits, mut b_bits) = (0, 0);
            for _ in 0..6 {
                let r = range();
                if r.start % 3 == 0 {
                    a.remove(r.clone()).unwrap();
                    a_bits &= !bits(&r);
                } else {
                    a.insert(r.clone()).unwrap();
                    a_bits |= bits(&r);
                }
                assert_canonical(&a);
                assert_eq!(set_bits(&a), a_bits);

                let r = range();
                b.insert(r.clone()).unwrap();
                b_bits |= bits(&r);
                assert_canonical(&b);
                assert_eq!(set_bits(&b), b_bits);
            }

            let diff: Vec<_> = a.difference(&b).collect();
            for pair in diff.windows(2) {
                assert!(
                    pair[0].end < pair[1].start,
                    "difference not in order: {pair:?}"
                );
            }
            assert_eq!(iter_bits(diff.into_iter()), a_bits & !b_bits);
        }
    }
}
