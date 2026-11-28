# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# sys.mk - read by bmake at startup, before the Makefile.
#
# The tree's own bmake (built by make.py) looks for this file through its
# default system path, `.../share/mk`, which searches upward from the current
# directory. So does a bmake given `-m .../share/mk` or MAKESYSPATH, and bolt's
# installed make. Apart from the version check below it defines nothing:
# bolt.init.mk sets up everything the build needs.

# The oldest bmake these mk files work with. Raise it only when they start to
# use something newer; make.py keeps the tree's own bmake up to date, and an
# older installed make can still build the tree until then.
_BOLT_MIN_MAKE_VERSION=	20260912

.if ${MAKE_VERSION:U0} < ${_BOLT_MIN_MAKE_VERSION}
.error bmake ${MAKE_VERSION:U(unknown)} is older than ${_BOLT_MIN_MAKE_VERSION}, which share/mk needs; build with ./make.py
.endif
