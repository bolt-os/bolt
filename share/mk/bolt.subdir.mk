# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# bolt.subdir.mk - recurse into subdirectories.
#
#	SUBDIR		subdirectories, built in parallel under -j. Insert .WAIT
#			where later directories depend on earlier ones:
#
#				SUBDIR= lib .WAIT bin sbin
#
#	SUBDIR_TARGETS	targets passed down (default: all install clean cleandir rust-crates)
#
# Each subdirectory also gets an individual target, <target>-<dir>
# (all-sys, clean-dts), for building one part of the tree.
#
# This can be combined with another bolt.*.mk in the same Makefile, so a
# directory can both build something and have subdirectories; include this
# one last.

.include "bolt.init.mk"

SUBDIR_TARGETS?= all install clean cleandir rust-crates

.if empty(RELDIR)
_SUBDIR_PREFIX=
.else
_SUBDIR_PREFIX=	${RELDIR}/
.endif

.for _t in ${SUBDIR_TARGETS}
_SUBDIR.${_t}=
.for _d in ${SUBDIR}
.if ${_d} == ".WAIT"
_SUBDIR.${_t}+=	.WAIT
.else
_SUBDIR.${_t}+=	${_t}-${_d}

${_t}-${_d}:	.PHONY .MAKE
	@echo "===> ${_SUBDIR_PREFIX}${_d} (${_t})"
	${_Q}cd ${SRCDIR}/${_d} && ${MAKE} ${_t}
.endif
.endfor

${_t}:		.PHONY ${_SUBDIR.${_t}}
.endfor

.include "bolt.clean.mk"
