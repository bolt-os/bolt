# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# bytemuck, from external/mit/bytemuck-1 (see its README.md). No features are enabled
# to keep it dependency-free. This means the proc macros are not available.

.include <bolt.env.mk>

CRATE_ROOT=	${SRCTOP}/external/mit/bytemuck-1/dist/src/lib.rs
EDITION=	2018

# Vendored code is used as released, so its lints aren't ours to fix.
RUSTFLAGS+=	--cap-lints allow

.include <bolt.rust.mk>
