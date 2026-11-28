# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# The compiler's runtime intrinsics. Its features are the ones std enables,
# plus mem, since nothing else provides memcpy and friends yet.

.include <bolt.env.mk>

SYSROOT_CRATE=
SYSROOT_DEPS=	core
CRATE=			compiler_builtins
_CB_DIR=		${RUST_LIBRARY}/compiler-builtins/compiler-builtins
CRATE_ROOT=		${_CB_DIR}/src/lib.rs
BUILD_SCRIPT=	${_CB_DIR}/build.rs
FEATURES=		arch compiler-builtins unmangled-names mem

# As in the standard library's Cargo profile: one codegen unit per
# intrinsic, so the linker takes only the ones it needs.
RUSTFLAGS+=	-C codegen-units=10000

.include <bolt.rust.mk>
