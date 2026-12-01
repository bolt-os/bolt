<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2022-2026 xvanc <xvanc@trpn.cc>
-->

# Vmem Resource Allocator

Vmem is a general-purpose resource allocator which provides constant-time performance
with low fragmentation.

For a proper explanation of the allocator, see the paper
[Magazines and Vmem: Extending the Slab Allocator to Many CPUs and Arbitrary Resources](https://www.usenix.org/legacy/event/usenix01/full_papers/bonwick/bonwick.pdf).

## Allocation Strategies

Each allocation request can specify an allocation strategy.

See the documentation for [`AllocStrategy`] for information on the individual allocation
strategies available.

## In the bolt tree

The lock around an arena's state is a type parameter of [`Vmem`], any `sync`
`RawLock`, so an arena uses whatever lock its user has. Each arena keeps its
own reserve of boundary tags, filled a chunk at a time from the [`TagMemory`] it
was given: any `Allocator`, such as `Global` in userspace, or something that can
wait for memory, such as a kernel's page allocator. Calls that may need more
resources take a [`Wait`], passed on to the tag memory and the arena's
[`Source`]. The implementation also follows NetBSD's `subr_vmem.c`, by YAMAMOTO
Takashi.

It depends on `core` and bolt's `sync`.

This crate is developed in the bolt tree, in `lib/vmem`. A mirror of that
directory is published for use outside the tree; changes go to bolt, not the
mirror.
