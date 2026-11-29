# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# RISC-V settings for sys/kernel/Makefile.
#
#	KERNEL_RELOCS	the relocation types the entry point applies; the
#			build fails if the kernel has any other
#	QEMU_*		the machine `run` boots: QEMU's virt board, with its
#			built-in OpenSBI loading the flat image

KERNEL_RELOCS=	R_RISCV_RELATIVE

QEMU=		qemu-system-riscv64
QEMU_MACHINE?=	virt
QEMU_CPU?=	rv64
QEMU_SMP?=	2
QEMU_MEM?=	1G

QEMU_ARCHFLAGS=	-machine ${QEMU_MACHINE} -cpu ${QEMU_CPU}
QEMU_ARCHFLAGS+=	-smp ${QEMU_SMP} -m ${QEMU_MEM}
QEMU_ARCHFLAGS+=	-bios default
