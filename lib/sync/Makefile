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
# Meta mode captures the output, so neither cargo nor the test harness sees a
# terminal: both are told whether to color, as rustc is (bolt.init.mk). Miri
# compiles the tests again itself, so it's told through MIRIFLAGS. Under Miri
# the harness's own output stays plain anyway: it reads the terminal's
# terminfo for its colors, which Miri's isolation doesn't let it open.
_CARGO_COLOR=	--color=${_BOLT_COLOR}
_TEST_COLOR=	-- --color=${_BOLT_COLOR}
_MIRI_COLOR=	MIRIFLAGS="--color=${_BOLT_COLOR} $${MIRIFLAGS}"

test: .PHONY
	${_Q}cd ${.CURDIR} && CARGO_TARGET_DIR=${_CARGO_DIR}/test \
	    ${CARGO} test ${_CARGO_COLOR} ${_TEST_COLOR}
	${_Q}cd ${.CURDIR} && CARGO_TARGET_DIR=${_CARGO_DIR}/miri ${_MIRI_COLOR} \
	    ${CARGO} miri test ${_CARGO_COLOR} ${_TEST_COLOR}
	${_Q}cd ${.CURDIR} && CARGO_TARGET_DIR=${_CARGO_DIR}/loom \
	    RUSTFLAGS="--cfg loom" ${CARGO} test --release --lib ${_CARGO_COLOR} \
	    ${_TEST_COLOR}
