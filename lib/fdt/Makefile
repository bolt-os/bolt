# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# Flattened device tree parsing (see README.md). Cargo.toml describes the same
# crate for building outside the tree, from its mirror, and for its host tests:
#
#	../../make.py test	run the host tests: with Cargo's default features,
#				without them (alloc off, as the tree builds the
#				crate), then under Miri, each with its own Cargo
#				target directory. Needs rustup's cargo, which picks
#				the toolchain pinned for the tree.

.include <bolt.env.mk>

EDITION=	2021
CRATE_DEPS=	bytemuck endian

.include <bolt.rust.mk>

CARGO?=		cargo
_CARGO_DIR=	${.OBJDIR}/cargo
# Color, as in lib/sync's Makefile.
_CARGO_COLOR=	--color=${_BOLT_COLOR}
_TEST_COLOR=	-- --color=${_BOLT_COLOR}
_MIRI_COLOR=	MIRIFLAGS="--color=${_BOLT_COLOR} $${MIRIFLAGS}"

test: .PHONY
	${_Q}cd ${.CURDIR} && CARGO_TARGET_DIR=${_CARGO_DIR}/test \
	    ${CARGO} test ${_CARGO_COLOR} ${_TEST_COLOR}
	${_Q}cd ${.CURDIR} && CARGO_TARGET_DIR=${_CARGO_DIR}/test \
	    ${CARGO} test --no-default-features ${_CARGO_COLOR} ${_TEST_COLOR}
	${_Q}cd ${.CURDIR} && CARGO_TARGET_DIR=${_CARGO_DIR}/miri ${_MIRI_COLOR} \
	    ${CARGO} miri test ${_CARGO_COLOR} ${_TEST_COLOR}
