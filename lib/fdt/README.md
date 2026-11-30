<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
-->

# fdt

A flattened device tree, the devicetree blob (DTB) that firmware hands the
kernel, read in place: [`Fdt`] wraps the blob's bytes, and its nodes,
properties and strings borrow from them, with no copying and no allocation.

[`Fdt::root`] and [`Fdt::find_node`] reach a [`Node`], whose properties are
read as raw [`Prop`]s or parsed into any type that implements [`Parse`]:
integers, strings, `reg` entries ([`prop::Reg`]) and `ranges` entries
([`prop::Range`]). The memory reservation block is
[`Fdt::memory_reservations`].

The format is the one in the [Devicetree Specification], chapter 5.

[Devicetree Specification]: https://www.devicetree.org/specifications/

It depends on `core`, `bytemuck`, and bolt's `endian`. With the `alloc`
feature, on by default in Cargo builds, a property can also be parsed into a
`Vec`; the bolt tree builds the crate without it.

This crate is developed in the bolt tree, in `lib/fdt`. A mirror of that
directory is published for use outside the tree; changes go to bolt, not the
mirror.
