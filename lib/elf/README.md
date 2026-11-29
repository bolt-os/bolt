<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2022-2026 xvanc <xvanc@trpn.cc>
-->

# elf

Executable and Linkable Format (ELF)

This crate is implemented based on [this draft] of the System V ABI specification.

[this draft]: https://refspecs.linuxfoundation.org/elf/gabi4+/contents.html

It depends on nothing but `core`.

This crate is developed in the bolt tree, in `lib/elf`. A mirror of that directory is published for
use outside the tree; changes go to bolt, not the mirror.
