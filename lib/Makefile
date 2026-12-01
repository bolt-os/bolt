# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

.include <bolt.env.mk>

SUBDIR=	sysroot bitfield bytemuck collections elf endian fdt sync vmem

# A crate depends on the sysroot, and on the crates in its CRATE_DEPS.
SUBDIR_DEPEND_bitfield=	sysroot
SUBDIR_DEPEND_bytemuck=	sysroot
SUBDIR_DEPEND_collections=	sysroot
SUBDIR_DEPEND_elf=		sysroot
SUBDIR_DEPEND_endian=	bytemuck
SUBDIR_DEPEND_fdt=		bytemuck endian
SUBDIR_DEPEND_sync=		sysroot
SUBDIR_DEPEND_vmem=		sync

.include <bolt.subdir.mk>
