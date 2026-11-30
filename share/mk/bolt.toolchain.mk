# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# bolt.toolchain.mk - compilers, tools and target specifications.
#
# Tools are assigned with `=` rather than `?=` so that variables in the
# environment, such as a RUSTC set in the user's shell, don't leak into the
# build. Any of them can still be overridden on the command line.
#
#	RUSTC		rustc of the toolchain pinned in rust-toolchain.toml
#	CLIPPY_DRIVER	the same toolchain's clippy-driver, a rustc that also
#			runs clippy's lints (RUST_CLIPPY in bolt.rust.mk)
#	RUSTDOC		the same toolchain's rustdoc
#	RUST_HOST	the host's target triple
#	RUST_LIBRARY	the toolchain's rust-src library directory, which the
#			sysroots in lib/sysroot are built from
#	RUST_TARGET_SPEC.<name>
#			the target specification for RUST_TARGET=<name>
#	OBJCOPY, NM, READOBJ
#			LLVM tools shipped with the toolchain (llvm-tools)

.if !defined(_BOLT_TOOLCHAIN_MK_)
_BOLT_TOOLCHAIN_MK_=	1

#
# rustup picks a toolchain by the directory it runs in, and an object
# directory may be outside the tree, so rustc is looked up once, from SRCTOP,
# and used by its full path. The answers are exported, so sub-makes don't ask
# again. A host without rustup can pass RUSTC=... on the command line.
#
.if empty(_BOLT_RUSTC)
_BOLT_RUSTC!=	cd ${SRCTOP} && rustup which rustc 2>/dev/null || echo rustc
.export _BOLT_RUSTC
.endif
RUSTC=		${_BOLT_RUSTC}

.if empty(_BOLT_RUSTINFO)
_BOLT_RUSTINFO!= ${RUSTC} --print sysroot && ${RUSTC} -vV | sed -n 's/^host: //p'
.export _BOLT_RUSTINFO
.endif
.if ${_BOLT_RUSTINFO:[#]} != 2
.error can't run ${RUSTC}; install rustup, or pass RUSTC=/path/to/rustc
.endif
_RUST_TOOLCHAIN:=	${_BOLT_RUSTINFO:[1]}
RUST_HOST:=		${_BOLT_RUSTINFO:[2]}
RUST_LIBRARY=		${_RUST_TOOLCHAIN}/lib/rustlib/src/rust/library
CLIPPY_DRIVER=		${_RUST_TOOLCHAIN}/bin/clippy-driver
RUSTDOC=		${_RUST_TOOLCHAIN}/bin/rustdoc

_LLVM_BINDIR=	${_RUST_TOOLCHAIN}/lib/rustlib/${RUST_HOST}/bin
OBJCOPY=	${_LLVM_BINDIR}/llvm-objcopy
NM=		${_LLVM_BINDIR}/llvm-nm
READOBJ=	${_LLVM_BINDIR}/llvm-readobj

AWK=		awk
SED=		sed

#
# Target specifications, by the names Makefiles give RUST_TARGET. A spec's
# file name is the target's name, so it also names its sysroot. rustc stamps
# every crate with a hash of the spec, so changing one rebuilds everything
# built for it.
#
.if ${TARGET_ARCH} == "riscv64"
RUST_TARGET_SPEC.kernel=	${SRCTOP}/share/targets/riscv64imac-unknown-bolt-kernel.json
.else
.error unsupported TARGET_ARCH "${TARGET_ARCH}"
.endif

.endif # !_BOLT_TOOLCHAIN_MK_
