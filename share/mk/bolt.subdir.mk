# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# bolt.subdir.mk - recurse into subdirectories.
#
#	SUBDIR		subdirectories, built in parallel under -j
#
#	SUBDIR_DEPEND_<dir>
#			the other subdirectories <dir> depends on, which are
#			built before it:
#
#				SUBDIR= sysroot bytemuck endian
#				SUBDIR_DEPEND_bytemuck= sysroot
#				SUBDIR_DEPEND_endian= bytemuck
#
#			Under -k, a directory that fails stops only those that
#			depend on it. A .WAIT in SUBDIR still works, but stops
#			everything after it.
#
#	SUBDIR_TARGETS	targets passed down (default: all install clean cleandir
#			rust-crates doc)
#
# Each subdirectory also gets an individual target, <target>-<dir>
# (all-sys, clean-dts), for building one part of the tree.
#
# This can be combined with another bolt.*.mk in the same Makefile, so a
# directory can both build something and have subdirectories; include this
# one last.

.include "bolt.init.mk"

SUBDIR_TARGETS?= all install clean cleandir rust-crates doc

.if empty(RELDIR)
_SUBDIR_PREFIX=
.else
_SUBDIR_PREFIX=	${RELDIR}/
.endif

.for _d in ${SUBDIR:N.WAIT}
.for _p in ${SUBDIR_DEPEND_${_d}}
.if empty(SUBDIR:M${_p})
.error SUBDIR_DEPEND_${_d}: ${_p} isn't in SUBDIR
.endif
.endfor
.endfor

.for _t in ${SUBDIR_TARGETS}
_SUBDIR.${_t}=
.for _d in ${SUBDIR}
.if ${_d} == ".WAIT"
_SUBDIR.${_t}+=	.WAIT
.else
_SUBDIR.${_t}+=	${_t}-${_d}

${_t}-${_d}:	.PHONY .MAKE ${SUBDIR_DEPEND_${_d}:@_p@${_t}-${_p}@}
	@echo "===> ${_SUBDIR_PREFIX}${_d} (${_t})"
	${_Q}cd ${SRCDIR}/${_d} && ${MAKE} ${_t}
.endif
.endfor

${_t}:		.PHONY ${_SUBDIR.${_t}}
.endfor

.include "bolt.clean.mk"
