# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# bolt.init.mk - common setup, included first by every other bolt.*.mk.
#
# Moves bmake into this directory's object directory and turns on meta mode.
# Paths come from bolt.env.mk.
#
# Variables a user may set on the command line, besides those in bolt.env.mk:
#
#	DESTDIR		install staging root (default: ${OBJROOT}/${TARGET_ARCH}/root)
#	V		1 to echo full commands instead of summaries

.if !defined(_BOLT_INIT_MK_)
_BOLT_INIT_MK_=	1

.include "bolt.env.mk"

#
# Object tree.
#
# Each source directory builds in ${OBJTOP}/${RELDIR}. Host tools build in a
# separate tree, since their objects can't be shared with the target's.
#
.if defined(HOSTDIR)
OBJTOP:=	${OBJROOT}/host
.else
OBJTOP:=	${OBJROOT}/${TARGET_ARCH}
.endif
HOST_OBJTOP:=	${OBJROOT}/host

# Root of the tree `install` targets stage into. Never the host's root.
DESTDIR?=	${OBJROOT}/${TARGET_ARCH}/root
.if empty(DESTDIR) || ${DESTDIR:tA} == "/"
.error DESTDIR must not be the host's root directory
.endif

.if empty(RELDIR)
_OBJDIR:=	${OBJTOP}
.else
_OBJDIR:=	${OBJTOP}/${RELDIR}
.endif
# A directory that builds several variants (kernel configurations) gives each
# its own object directory beneath its usual one.
.if !empty(OBJDIR_SUFFIX)
_OBJDIR:=	${_OBJDIR}/${OBJDIR_SUFFIX}
.endif

# The object directory relative to OBJTOP, for progress messages.
_OBJREL:=	${_OBJDIR:S,^${OBJTOP}/,,:S,^${OBJTOP}$,.,}

.if ${.OBJDIR:tA} != ${_OBJDIR}
_mkobjdir!=	mkdir -p ${_OBJDIR}; echo
.OBJDIR:	${_OBJDIR}
.endif

#
# Meta mode records each target's command line in a `.meta` file and rebuilds
# the target when it changes, so a changed flag or define is picked up without
# a clean build. Without filemon it can't discover dependencies itself; those
# come from the compilers' depfiles.
#
.MAKE.MODE=	meta nofilemon missing-meta=yes curdirOk=no

#
# Output.
#
# No `--- target ---` banners between jobs under -j.
.MAKE.JOB.PREFIX=

#
# Compilers color their diagnostics only when writing to a terminal, and meta
# mode captures every command's output to copy it out afterwards, so they
# never see one. The make that starts the build asks instead, of its own
# stderr, and exports the answer to sub-makes, whose stderr is already
# captured. NO_COLOR turns color off, as https://no-color.org asks.
#
.if empty(_BOLT_COLOR)
_BOLT_COLOR!=	[ -z "$${NO_COLOR}" ] && [ -t 2 ] && echo always || echo never
.export _BOLT_COLOR
.endif

#
# Commands are prefixed with ${_Q} and preceded by a one-line ${_ECHO} summary.
# V=1 shows the commands themselves. Meta mode must not see that as a change
# to the command, so `@` is filtered out before comparing; so is --color
# (above), which depends only on where the output goes.
#
.if ${V:U0} != 0
_Q=
.else
_Q=		@
.endif
_ECHO=		@echo
.MAKE.META.CMP_FILTER=	S,^@,,:S,--color=always,--color=never,

.MAIN:		all
all:		.PHONY
# Directories without a crate have no entry for rust-project.json, and no
# documentation.
rust-crates:	.PHONY
doc:		.PHONY

.endif # !_BOLT_INIT_MK_
