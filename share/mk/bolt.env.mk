# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# bolt.env.mk - where things are.
#
# Every Makefile in the tree starts with
#
#	.include <bolt.env.mk>
#
# which defines the variables below, so the Makefile can use them right away,
# for instance in `.PATH: ${SYSDIR}/dev/foo`. The tree's own bmake (built by
# make.py) finds share/mk from any directory in the tree, so `.include
# <bolt.*.mk>` needs no -m flag.
#
#	SRCTOP		top of the source tree
#	SYSDIR		kernel sources (${SRCTOP}/sys)
#	SRCDIR		this directory
#	RELDIR		this directory relative to SRCTOP ("" at the top)
#	TARGET_ARCH	architecture to build for (default: riscv64)
#	TARGET_CPUARCH	its family, which names architecture-specific source
#			directories: riscv64 is riscv, x86_64 is x86
#	OBJROOT		root of all build output (default: ${SRCTOP}/build)
#	RUST_PROJECT_DIR
#			where `rust-crates` puts each crate's entry for
#			rust-project.json (see the top-level Makefile)
#	DOC_DIR		where `doc` puts the crates' HTML documentation, one tree
#			for each TARGET_ARCH (see bolt.rust.mk)
#	DOC_META_DIR	where `doc` puts each crate's metadata, from which the
#			top-level `doc` writes the files the crates share
#
# Paths are canonicalized with `:tA`: a tree reached through a symlink builds
# into the same object directories, with the same commands, as the real path.

.if !defined(_BOLT_ENV_MK_)
_BOLT_ENV_MK_=	1

SRCTOP:=	${.PARSEDIR:tA:H:H}
SYSDIR:=	${SRCTOP}/sys
SRCDIR:=	${.CURDIR:tA}
RELDIR:=	${SRCDIR:S,^${SRCTOP},,:S,^/,,}

# bmake's own MACHINE and MACHINE_ARCH describe the host and are left alone.
TARGET_ARCH?=	riscv64
TARGET_CPUARCH=	${TARGET_ARCH:C/_?(32|64|128)$//}

OBJROOT?=	${SRCTOP}/build
RUST_PROJECT_DIR= ${OBJROOT}/rust-project
DOC_DIR=	${OBJROOT}/${TARGET_ARCH}/doc
DOC_META_DIR=	${OBJROOT}/${TARGET_ARCH}/doc-meta

.endif # !_BOLT_ENV_MK_
