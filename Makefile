# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# Top of the tree.
#
#	./make.py [-jN]				build everything
#	./make.py all-<dir>			build one top-level directory (all-lib)
#	./make.py clean, cleandir	remove what was built
#	./make.py rust-project		write rust-project.json, the crate graph rust-analyzer reads;
#								rerun it when a crate, dependency or feature changes
#	./make.py doc				document every crate, into ${DOC_DIR}; open its index.html

.include <bolt.env.mk>

SUBDIR=	lib sys
SUBDIR_DEPEND_sys= lib

#
# Each crate writes its own entry (`rust-crates`, in bolt.rust.mk), then rust-project.py
# joins them. The old entries go first, so a crate that was removed doesn't stay behind.
#
rust-project: .PHONY .MAKE
	${_Q}rm -rf ${RUST_PROJECT_DIR}
	${_Q}cd ${SRCDIR} && ${MAKE} rust-crates
	@echo "GEN     rust-project.json"
	${_Q}python3 ${SRCTOP}/share/mk/rust-project.py ${RUST_PROJECT_DIR} ${SRCTOP}/rust-project.json

#
# Each crate documents itself (`doc`, in bolt.rust.mk), then the files the crates share, and
# the index page listing them, are written from the metadata they leave. A crate that was
# removed stays listed until `clean`.
#
.include <bolt.toolchain.mk>

doc: .PHONY
	@echo "RUSTDOC (index)"
	${_Q}RUSTC_BOOTSTRAP=1 ${RUSTDOC} -Zunstable-options --edition 2024 \
	    --read-doc-meta-dir ${DOC_META_DIR} --enable-index-page -o ${DOC_DIR} \
	    --color=${_BOLT_COLOR}

CLEANDIRS+= ${DOC_DIR} ${DOC_META_DIR}

.include <bolt.subdir.mk>
