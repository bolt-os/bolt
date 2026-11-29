# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# Integers in a fixed byte order (see README.md). Cargo.toml describes the
# same crate for building outside the tree, from its mirror.

.include <bolt.env.mk>

# Pod and Zeroable, which fdt casts with. One endian serves every crate for a
# target, so this is on for all of them.
FEATURES=	bytemuck
CRATE_DEPS=	bytemuck

.include <bolt.rust.mk>
