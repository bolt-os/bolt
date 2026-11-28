#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# rust-analyzer.sh - run the pinned toolchain's rust-analyzer, for editors
# (rust-analyzer.server.path in .vscode/settings.json).
#
# rustup picks a toolchain by the directory it runs in, and an editor may start
# the server anywhere, so rust-analyzer is asked of rustup from the top of the
# tree, as bolt.toolchain.mk does for rustc. rust-analyzer itself runs rustc
# from the workspace, so rustup's proxy finds the pinned one there.

set -eu

top=$(cd "$(dirname "$0")/../.." && pwd)
ra=$(cd "$top" && rustup which rust-analyzer)

exec "$ra" "$@"
