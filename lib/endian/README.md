<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
-->

# endian

Integers stored in a fixed byte order, whatever the host's: device trees are big-endian, virtio is
little-endian, and on-disk formats are one or the other. Each type wraps an integer kept in its byte
order, converted by `new` and `get`, with the integer's operators and formatting.

| Little-endian | Big-endian | Wraps   |
| ------------- | ---------- | ------- |
| `u16_le`      | `u16_be`   | `u16`   |
| `u32_le`      | `u32_be`   | `u32`   |
| `u64_le`      | `u64_be`   | `u64`   |
| `usize_le`    | `usize_be` | `usize` |

and the signed `i16`, `i32`, `i64` and `isize` the same way. The short names are aliases of the
long ones (`u32_be` is `BigEndianU32`).

The types are `#[repr(transparent)]`. With the `bytemuck` feature they implement `bytemuck`'s `Pod`
and `Zeroable`, so a structure made of them can be cast from bytes in place. Without it, the crate
depends on nothing but `core`.

This crate is developed in the bolt tree, in `lib/endian`. A mirror of that directory is published
for use outside the tree; changes go to bolt, not the mirror.
