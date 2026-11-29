# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# The kernel's crates, and conf/<family>/, the build files for each
# architecture.
#
#	../make.py			build the kernel
#	../make.py run		boot it under QEMU (see kernel/Makefile)
#	../make.py test		build and run the kernel's tests

.include <bolt.env.mk>

SUBDIR=	kernel

run: .PHONY .MAKE
	${_Q}cd ${SRCDIR}/kernel && ${MAKE} run

test: .PHONY .MAKE
	${_Q}cd ${SRCDIR}/kernel && ${MAKE} test

.include <bolt.subdir.mk>
