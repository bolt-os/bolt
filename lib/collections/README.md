<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
-->

# collections

Collections that report running out of room instead of panicking, for code
that can't allocate or mustn't panic: a kernel, firmware, a boot loader.

Collections that allocate, generic over the allocator, will join it.

It depends on nothing but `core`.

This crate is developed in the bolt tree, in `lib/collections`. A mirror of
that directory is published for use outside the tree; changes go to bolt, not
the mirror.
