# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# Synchronization primitives (see README.md). Cargo.toml describes the same
# crate for building outside the tree, and for its host tests:
#
#	../../make.py test	run the host tests: as plain tests, under Miri,
#				then the unit tests under loom (--cfg loom; doc
#				tests can't use loom, so they'd only repeat),
#				each with its own Cargo target directory. Needs
#				rustup's cargo, which picks the toolchain pinned
#				for the tree.

.include <bolt.env.mk>
.include <bolt.rust.mk>

CARGO?=		cargo
_CARGO_DIR=	${.OBJDIR}/cargo

test: .PHONY
	${_Q}cd ${.CURDIR} && CARGO_TARGET_DIR=${_CARGO_DIR}/test ${CARGO} test
	${_Q}cd ${.CURDIR} && CARGO_TARGET_DIR=${_CARGO_DIR}/miri ${CARGO} miri test
	${_Q}cd ${.CURDIR} && CARGO_TARGET_DIR=${_CARGO_DIR}/loom \
	    RUSTFLAGS="--cfg loom" ${CARGO} test --release --lib
