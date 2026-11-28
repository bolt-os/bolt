# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# Top of the tree.
#
#	./make.py [-jN]			build everything
#	./make.py all-<dir>		build one top-level directory (all-lib)
#	./make.py clean, cleandir	remove what was built

.include <bolt.env.mk>

SUBDIR=	lib

.include <bolt.subdir.mk>
