<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
-->

# collections

Collections that report running out of room instead of panicking, for code
that can't allocate or mustn't panic: a kernel, firmware, a boot loader.

- [`FixedVec<T, N>`](FixedVec) is a vector whose capacity, `N`, is part of
  its type, stored inline, so it needs no allocator at all. Adding to a full
  one gives the element back as an error.

Collections that allocate, generic over the allocator, will join it.

It depends on nothing but `core`.

This crate is developed in the bolt tree, in `lib/collections`. A mirror of
that directory is published for use outside the tree; changes go to bolt, not
the mirror.
