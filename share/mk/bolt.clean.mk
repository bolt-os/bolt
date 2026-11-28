# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# bolt.clean.mk - clean targets.
#
#	CLEANFILES	files to remove, relative to the object directory
#	CLEANDIRS	directories to remove, relative to the object directory
#
# `clean` removes what this directory built, along with bmake's .meta files.
# `cleandir` also removes the whole object directory, including the output of
# any directories nested beneath it. It runs `clean` first, for files built
# outside the object directory (such as rlibs in ${RUST_DEPDIR}).

.if !defined(_BOLT_CLEAN_MK_)
_BOLT_CLEAN_MK_=	1

install:	.PHONY

clean:		.PHONY
.if !empty(CLEANFILES) || !empty(CLEANDIRS)
	${_Q}rm -f ${CLEANFILES}
	${_Q}rm -rf ${CLEANDIRS}
.endif
	${_Q}rm -f ${.OBJDIR}/*.meta

cleandir:	.PHONY clean
.if ${.OBJDIR:tA} != ${SRCDIR} && !empty(.OBJDIR:M${OBJROOT}/*)
	${_Q}rm -rf ${.OBJDIR}
.endif

.endif # !_BOLT_CLEAN_MK_
