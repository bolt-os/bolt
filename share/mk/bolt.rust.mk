# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# bolt.rust.mk - build a Rust crate with rustc, without Cargo.
#
# One crate per directory:
#
#	CRATE		crate name (default: the directory's name, - becoming _)
#	CRATE_TYPE	rlib (default) or bin
#	CRATE_ROOT	root source file (default: src/lib.rs, or src/main.rs for
#			a bin)
#	CRATE_DEPS	in-tree rlib crates this one uses, by crate name. Their
#			directories must be built first (SUBDIR_DEPEND_<dir>, in
#			bolt.subdir.mk).
#	EDITION		Rust edition (default: 2024)
#	RUST_TARGET	what to build for: kernel (default) or host. Other names
#			come from RUST_TARGET_SPEC.<name> (bolt.toolchain.mk).
#	FEATURES	Cargo-style features, passed as --cfg feature="<name>" and
#			to a build script as CARGO_FEATURE_<NAME>
#	BUILD_SCRIPT	a Cargo build script (build.rs), compiled for the host and
#			run before the crate (see rust-build-script.sh)
#	LDSCRIPT	linker script for a bin
#	LDFLAGS		extra linker arguments for a bin
#	RUSTFLAGS	extra rustc flags
#	RUST_OPT	optimization level (default: 2)
#	RUST_DEBUG	debug info level (default: limited, which has line tables)
#	RUST_ASSERTIONS	yes (default) or no: debug_assert!s, overflow checks, and
#			the standard library's checks of unsafe preconditions
#			(ub_checks) in what the crate inlines from it. Not for
#			the sysroot's own crates, which keep rust-lang's settings
#	RUST_ERROR_FORMAT
#			rustc's --error-format, usually given on the command
#			line: human (default) or json, which rust-analyzer's
#			check reads (see .vscode/settings.json)
#	RUST_CLIPPY	yes or no (default): compile with clippy-driver, which
#			also runs clippy's lints, as cargo clippy does. Not for
#			the sysroot or vendored code under external/. Changing
#			it doesn't rebuild what's already built, so give it its
#			own OBJROOT
#	RUST_CLIPPY_LINTS
#			lint flags for clippy-driver on top of clippy's defaults
#			(default: -W clippy::undocumented_unsafe_blocks)
#	DOC_PRIVATE	yes or no: document private items too (default: yes for
#			a bin, whose API is its internals, no for an rlib)
#
# It sets RUST_OUT to the crate's output, for rules that use it.
#
# `doc` documents the crate with rustdoc, into ${DOC_DIR}. The top-level `doc`
# then writes the search index and index page that join every crate's pages.
#
# `rust-crates` writes the crate's entry for rust-project.json, which the
# top-level `rust-project` target puts together for rust-analyzer.
#
# Crates for a target link against the sysroot lib/sysroot builds for it
# (core and compiler_builtins, from the pinned toolchain's rust-src), so that
# directory must be built first. Host crates use the toolchain's own sysroot.
#
# An rlib goes in ${RUST_DEPDIR}, which all crates for the same target share,
# so rustc finds the dependencies of dependencies with one -L. Crate names must
# therefore be unique in the tree. A bin goes in the object directory.
#
# lib/sysroot's crates set SYSROOT_CRATE, and SYSROOT_DEPS for the sysroot
# crates they use: they go in the sysroot, are built as rust-lang builds them
# (unstable unless marked, lints capped), and don't depend on the sysroot as a
# whole.

.if !defined(_BOLT_RUST_MK_)
_BOLT_RUST_MK_=	1

RUST_TARGET?=	kernel
.if ${RUST_TARGET} == "host"
HOSTDIR=	1
.endif

.include "bolt.init.mk"
.include "bolt.toolchain.mk"

CRATE?=		${SRCDIR:T:S/-/_/g}
CRATE_TYPE?=	rlib
.if ${CRATE_TYPE} == "bin"
CRATE_ROOT?=	${SRCDIR}/src/main.rs
.elif ${CRATE_TYPE} == "rlib"
CRATE_ROOT?=	${SRCDIR}/src/lib.rs
.else
.error unsupported CRATE_TYPE "${CRATE_TYPE}"
.endif
EDITION?=	2024
RUST_OPT?=	2
RUST_DEBUG?=	limited
RUST_ASSERTIONS?= yes
.if ${RUST_ASSERTIONS} != "yes" && ${RUST_ASSERTIONS} != "no"
.error RUST_ASSERTIONS must be yes or no, not "${RUST_ASSERTIONS}"
.endif
RUST_CLIPPY?=	no
.if ${RUST_CLIPPY} != "yes" && ${RUST_CLIPPY} != "no"
.error RUST_CLIPPY must be yes or no, not "${RUST_CLIPPY}"
.endif
RUST_CLIPPY_LINTS?= -W clippy::undocumented_unsafe_blocks
.if ${CRATE_TYPE} == "bin"
DOC_PRIVATE?=	yes
.else
DOC_PRIVATE?=	no
.endif
.if ${DOC_PRIVATE} != "yes" && ${DOC_PRIVATE} != "no"
.error DOC_PRIVATE must be yes or no, not "${DOC_PRIVATE}"
.endif

#
# The target: its name, flags and where its crates go.
#
.if ${RUST_TARGET} == "host"
_RUST_TRIPLE=	${RUST_HOST}
_RUST_TARGETFLAGS=
_RUST_SPEC=
.else
_RUST_SPEC=	${RUST_TARGET_SPEC.${RUST_TARGET}}
.if empty(_RUST_SPEC)
.error unknown RUST_TARGET "${RUST_TARGET}"
.endif
_RUST_TRIPLE=	${_RUST_SPEC:T:R}
RUST_SYSROOT=	${OBJTOP}/rust/${_RUST_TRIPLE}/sysroot
_RUST_SYSROOT_LIBDIR= ${RUST_SYSROOT}/lib/rustlib/${_RUST_TRIPLE}/lib
_RUST_TARGETFLAGS= --target ${_RUST_SPEC} -Zunstable-options
.endif
RUST_DEPDIR=	${OBJTOP}/rust/${_RUST_TRIPLE}/deps

# Every crate in lib/sysroot, in the order they're built.
RUST_SYSROOT_CRATES?=	core compiler_builtins

#
# Output, and what it depends on besides its sources.
#
.if defined(SYSROOT_CRATE)
_RUST_OUT=	${_RUST_SYSROOT_LIBDIR}/lib${CRATE}.rlib
_RUST_PREREQS=	${SYSROOT_DEPS:@_c@${_RUST_SYSROOT_LIBDIR}/lib${_c}.rlib@}
_RUST_CRATEFLAGS= -Zforce-unstable-if-unmarked --cap-lints allow
.else
.if ${CRATE_TYPE} == "bin"
_RUST_OUT=	${.OBJDIR}/${CRATE}
.else
_RUST_OUT=	${RUST_DEPDIR}/lib${CRATE}.rlib
.endif
.if defined(RUST_SYSROOT)
_RUST_PREREQS=	${RUST_SYSROOT_CRATES:@_c@${_RUST_SYSROOT_LIBDIR}/lib${_c}.rlib@}
.endif
_RUST_PREREQS+=	${CRATE_DEPS:@_c@${RUST_DEPDIR}/lib${_c}.rlib@}
_RUST_CRATEFLAGS= -L dependency=${RUST_DEPDIR}
_RUST_CRATEFLAGS+= ${CRATE_DEPS:@_c@--extern ${_c}=${RUST_DEPDIR}/lib${_c}.rlib@}
_RUST_CRATEFLAGS+= -D unsafe_op_in_unsafe_fn
.endif
.if defined(RUST_SYSROOT)
_RUST_SYSROOTFLAGS= --sysroot ${RUST_SYSROOT}
.endif
_RUST_PREREQS+=	${_RUST_SPEC}

.if ${CRATE_TYPE} == "bin"
.if !empty(LDSCRIPT)
_RUST_PREREQS+=	${LDSCRIPT}
_RUST_CRATEFLAGS+= -C link-arg=-T${LDSCRIPT:tA}
.endif
_RUST_CRATEFLAGS+= ${LDFLAGS:@_f@-C link-arg=${_f}@}
.endif

# Codegen flags, which also decide some cfgs (debug_assertions). Overflow
# checks and ub_checks follow -C debug-assertions unless set themselves.
_RUST_CODEGEN=	-C opt-level=${RUST_OPT} -C debuginfo=${RUST_DEBUG}
.if !defined(SYSROOT_CRATE)
_RUST_CODEGEN+=	-C debug-assertions=${RUST_ASSERTIONS}
.endif

_RUST_DIAGFLAGS= --color=${_BOLT_COLOR}
.if !empty(RUST_ERROR_FORMAT)
_RUST_DIAGFLAGS+= --error-format=${RUST_ERROR_FORMAT}
.endif

#
# Keep build paths out of file!() and panic messages: sources become
# "sys/kern/sched.rs", the standard library "/rust/library/core/...". Debug
# info keeps the real paths, so the symbolizer can find the sources.
#
_RUST_REMAP=	--remap-path-prefix=${SRCTOP}=
_RUST_REMAP+=	--remap-path-prefix=${_RUST_TOOLCHAIN}/lib/rustlib/src/rust=/rust
_RUST_REMAP+=	--remap-path-scope=macro

_RUST_FEATUREFLAGS= ${FEATURES:@_f@--cfg 'feature="${_f}"'@}

# RUSTC_BOOTSTRAP lets the pinned nightly build the standard library and use
# the unstable options above, as Cargo's -Zbuild-std does.
_RUSTC=		RUSTC_BOOTSTRAP=1 ${RUSTC}

# The compiler for the crate itself: clippy-driver under RUST_CLIPPY, except
# for code that isn't the tree's own.
.if ${RUST_CLIPPY} == "yes" && !defined(SYSROOT_CRATE) && \
    empty(CRATE_ROOT:M${SRCTOP}/external/*)
_RUSTC_CRATE=	RUSTC_BOOTSTRAP=1 ${CLIPPY_DRIVER} ${RUST_CLIPPY_LINTS}
.else
_RUSTC_CRATE=	${_RUSTC}
.endif

#
# The cfgs rustc sets for the target and codegen flags, which a build script
# and rust-analyzer are given.
#
_RUST_CFG=	${.OBJDIR}/${CRATE}.cfg

${_RUST_CFG}:	${_RUST_SPEC}
	${_Q}${_RUSTC} ${_RUST_TARGETFLAGS} ${_RUST_CODEGEN} \
	    --print cfg >${.TARGET}.tmp
	${_Q}mv ${.TARGET}.tmp ${.TARGET}

CLEANFILES+=	${_RUST_CFG}

#
# Build script.
#
.if !empty(BUILD_SCRIPT)
_BS_DIR=	${.OBJDIR}/build-script
_BS_BIN=	${_BS_DIR}/build-script-build
_BS_CFG=	${_RUST_CFG}
_BS_ARGS=	${_BS_DIR}/rustc.args
_BS_ENV=	${_BS_DIR}/rustc.env

_mkbsdir!=	mkdir -p ${_BS_DIR}; echo

${_BS_BIN}:	${BUILD_SCRIPT}
	${_ECHO} "RUSTC   ${CRATE} (build script)"
	${_Q}rm -f ${.TARGET}
	${_Q}${_RUSTC} --edition ${EDITION} --crate-name build_script_build \
	    --crate-type bin -C debuginfo=0 \
	    --emit=link=${.TARGET},dep-info=${.TARGET}.d ${BUILD_SCRIPT:tA}

${_BS_ARGS}:	${_BS_BIN} ${_BS_CFG} ${.PARSEDIR:tA}/rust-build-script.sh
	${_ECHO} "RUN     ${CRATE} (build script)"
	${_Q}AWK=${AWK:Q} FEATURES=${FEATURES:Q} TARGET=${_RUST_TRIPLE} \
	    HOST=${RUST_HOST} RUSTC=${RUSTC} OPT_LEVEL=${RUST_OPT} \
	    PROFILE=release DEBUG=true OUT_DIR=${_BS_DIR}/out \
	    CARGO_MANIFEST_DIR=${BUILD_SCRIPT:tA:H} CARGO_PKG_NAME=${CRATE} \
	    sh ${.ALLSRC:M*/rust-build-script.sh} ${_BS_BIN} ${_BS_CFG} \
	    ${.TARGET} ${_BS_ENV}

_RUST_PREREQS+=	${_BS_ARGS}
_RUST_BSENV=	. ${_BS_ENV} && OUT_DIR=${_BS_DIR}/out
_RUST_BSARGS=	@${_BS_ARGS}
CLEANDIRS+=	${_BS_DIR}
.dinclude "${_BS_BIN}.d"
.endif

#
# The crate. The old output is removed first, so a failed build can't leave
# one behind that looks up to date.
#
# rustc names an rlib in its dep-info by file name alone (libfoo.rlib:), even
# when --emit gives it a path, so bmake would never match that rule to the
# target, and only CRATE_ROOT would rebuild the crate. The rule is renamed to
# the whole path. A binary is already named by its path.
#
_RUST_DEPFILE=	${.OBJDIR}/${CRATE}.d
RUST_OUT=	${_RUST_OUT}

all:		${_RUST_OUT}

${_RUST_OUT}:	${CRATE_ROOT} ${_RUST_PREREQS}
	${_ECHO} "RUSTC   ${CRATE}"
	${_Q}mkdir -p ${.TARGET:H}
	${_Q}rm -f ${.TARGET}
	${_Q}${_RUST_BSENV} ${_RUSTC_CRATE} ${_RUST_TARGETFLAGS} ${_RUST_SYSROOTFLAGS} \
	    --edition ${EDITION} \
	    --crate-name ${CRATE} --crate-type ${CRATE_TYPE} ${_RUST_CODEGEN} \
	    ${_RUST_REMAP} ${_RUST_FEATUREFLAGS} ${_RUST_CRATEFLAGS} \
	    ${_RUST_BSARGS} ${RUSTFLAGS} ${_RUST_DIAGFLAGS} \
	    --emit=link=${.TARGET},dep-info=${_RUST_DEPFILE} ${CRATE_ROOT:tA}
	${_Q}${SED} -e 's|^${.TARGET:T}:|${.TARGET}:|' ${_RUST_DEPFILE} > ${_RUST_DEPFILE}.tmp
	${_Q}mv ${_RUST_DEPFILE}.tmp ${_RUST_DEPFILE}

CLEANFILES+=	${_RUST_OUT} ${_RUST_DEPFILE} ${_RUST_DEPFILE}.tmp
# Debug info for host programs on macOS.
CLEANDIRS+=	${_RUST_OUT}.dSYM

.dinclude "${_RUST_DEPFILE}"

#
# Documentation. Each crate's pages go in ${DOC_DIR}, beside the other crates'
# for the target, so they link to each other. The files the crates share (the
# search index, the list of crates, the static files) are written once, by the
# top-level `doc`, from the metadata each crate leaves in ${DOC_META_DIR}, so
# crates documented in parallel don't race to write them. The metadata is the
# target here, and the old pages are removed first, so none stay behind for
# items that are gone.
#
# rustdoc takes the crate's own flags, so it sees the code rustc builds; it
# ignores the ones only codegen uses. It needs the dependencies' rlibs, so an
# rlib's `doc` builds the rlib too, for the crates that depend on it. A bin is
# documented without being built.
#
# The sysroot's crates aren't documented here: what uses them links to
# rust-lang's documentation for the nightly, which may be a little ahead of
# the pinned one. compiler_builtins has none there, and nothing names it.
#
.if defined(SYSROOT_CRATE)
doc:		.PHONY ${_RUST_OUT}
.else
_DOC_OUT=	${DOC_META_DIR}/${CRATE}.json
_DOC_DEPFILE=	${.OBJDIR}/${CRATE}.doc.d
_DOC_PAGES=	${DOC_DIR}/${CRATE} ${DOC_DIR}/src/${CRATE}

_DOC_FLAGS=	-Zunstable-options -o ${DOC_DIR} --write-doc-meta-dir ${DOC_META_DIR}
_DOC_FLAGS+=	--emit=html-non-static-files,dep-info=${_DOC_DEPFILE}
_DOC_FLAGS+=	--extern-html-root-url core=https://doc.rust-lang.org/nightly/
_DOC_FLAGS+=	-D rustdoc::broken_intra_doc_links
.if ${DOC_PRIVATE} == "yes"
_DOC_FLAGS+=	--document-private-items
.endif

.if ${CRATE_TYPE} == "rlib"
doc:		.PHONY ${_RUST_OUT} ${_DOC_OUT}
.else
doc:		.PHONY ${_DOC_OUT}
.endif

${_DOC_OUT}:	${CRATE_ROOT} ${_RUST_PREREQS}
	${_ECHO} "RUSTDOC ${CRATE}"
	${_Q}mkdir -p ${DOC_DIR} ${DOC_META_DIR}
	${_Q}rm -rf ${.TARGET} ${_DOC_PAGES}
	${_Q}${_RUST_BSENV} RUSTC_BOOTSTRAP=1 ${RUSTDOC} ${_RUST_TARGETFLAGS} \
	    ${_RUST_SYSROOTFLAGS} --edition ${EDITION} \
	    --crate-name ${CRATE} --crate-type ${CRATE_TYPE} ${_RUST_CODEGEN} \
	    ${_RUST_FEATUREFLAGS} ${_RUST_CRATEFLAGS} ${_RUST_BSARGS} \
	    ${RUSTFLAGS} ${_DOC_FLAGS} ${_RUST_DIAGFLAGS} ${CRATE_ROOT:tA}
	${_Q}${SED} -e 's|^${_DOC_DEPFILE}:|${.TARGET}:|' ${_DOC_DEPFILE} > ${_DOC_DEPFILE}.tmp
	${_Q}mv ${_DOC_DEPFILE}.tmp ${_DOC_DEPFILE}

CLEANFILES+=	${_DOC_OUT} ${_DOC_DEPFILE} ${_DOC_DEPFILE}.tmp
CLEANDIRS+=	${_DOC_PAGES}

.dinclude "${_DOC_DEPFILE}"
.endif

#
# The crate's entry for rust-project.json, in the form share/mk/rust-project.py
# reads. It needs the cfgs and the build script's output, since they change
# the code rust-analyzer sees.
#
_RP_OUT=	${RUST_PROJECT_DIR}/${_RUST_TRIPLE}.${CRATE}
.if defined(SYSROOT_CRATE)
_RP_DEPS=	${SYSROOT_DEPS}
# Their modules reach outside the crate's own directory (#[path]).
_RP_SRCDIR=	${RUST_LIBRARY}
_RP_SYSROOT=	yes
_RP_MEMBER=	no
.else
# rust-analyzer gives every crate the sysroot, as --sysroot does.
_RP_DEPS=	${CRATE_DEPS}
# The crate's own directory, which holds src/: not this one, for a crate
# whose sources are elsewhere, such as under external/.
_RP_SRCDIR=	${CRATE_ROOT:tA:H:H}
_RP_SYSROOT=	no
# Vendored crates are dependencies to rust-analyzer, not code we edit.
.if !empty(_RP_SRCDIR:M${SRCTOP}/external/*)
_RP_MEMBER=	no
.else
_RP_MEMBER=	yes
.endif
.endif
_RP_LINES=	echo "name ${CRATE}";
_RP_LINES+=	echo "sysroot ${_RP_SYSROOT}";
_RP_LINES+=	echo "target ${_RUST_TRIPLE}";
_RP_LINES+=	echo "root ${CRATE_ROOT:tA}";
_RP_LINES+=	echo "srcdir ${_RP_SRCDIR}";
_RP_LINES+=	echo "edition ${EDITION}";
_RP_LINES+=	echo "member ${_RP_MEMBER}";
_RP_LINES+=	echo "cfgfile ${_RUST_CFG}";
_RP_LINES+=	${_RP_DEPS:@_c@echo "dep ${_c}";@}
_RP_LINES+=	${FEATURES:@_f@echo "feature ${_f}";@}
.if !empty(BUILD_SCRIPT)
_RP_LINES+=	echo "bsargs ${_BS_ARGS}";
_RP_LINES+=	echo "bsenv ${_BS_ENV}";
_RP_LINES+=	echo "outdir ${_BS_DIR}/out";
.endif

rust-crates:	.PHONY ${_RUST_CFG} ${_BS_ARGS}
	${_Q}mkdir -p ${RUST_PROJECT_DIR}
	${_Q}{ ${_RP_LINES} } >${_RP_OUT}.tmp
	${_Q}mv ${_RP_OUT}.tmp ${_RP_OUT}

.include "bolt.clean.mk"

.endif # !_BOLT_RUST_MK_
