# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# The sysroot for RUST_TARGET (default: kernel): the standard library crates
# its other crates link against, built from the pinned toolchain's rust-src as
# Cargo's -Zbuild-std would. The list is RUST_SYSROOT_CRATES in bolt.rust.mk;
# keep it in step with SUBDIR.

.include <bolt.env.mk>

SUBDIR=	core .WAIT compiler_builtins

.include <bolt.subdir.mk>
