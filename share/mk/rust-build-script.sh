#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# rust-build-script.sh - run a Cargo build script, for bolt.rust.mk.
#
# Usage: rust-build-script.sh script cfgfile argsfile envfile
#
# Runs the compiled build script the way Cargo would, in an environment
# holding only PATH and the variables Cargo sets, then turns what it prints
# into a rustc argument file (one argument per line, for `rustc @argsfile`)
# and a shell file of `export` lines for the crate's rustc-env variables.
#
# cfgfile is `rustc --print cfg` for the target, which becomes the
# CARGO_CFG_* variables. The rest comes from the environment:
#
#	TARGET HOST RUSTC OPT_LEVEL PROFILE DEBUG OUT_DIR CARGO_MANIFEST_DIR
#	CARGO_PKG_NAME	as Cargo sets them
#	FEATURES	the crate's enabled features, separated by spaces
#
# Directives that need more than cfgs and environment variables, such as
# linking native libraries, aren't supported yet and fail the build.

set -eu

script=$1
cfgfile=$2
argsfile=$3
envfile=$4

# CARGO_CFG_<NAME>: one variable per cfg name, its values joined by commas.
cfgenv=$(${AWK:-awk} -F= '
	{
		k = "CARGO_CFG_" toupper($1)
		if (!(k in seen)) { seen[k] = 1; order[n++] = k; val[k] = "" }
		if (NF > 1) {
			v = substr($0, length($1) + 2)
			gsub(/^"|"$/, "", v)
			val[k] = (val[k] == "") ? v : val[k] "," v
		}
	}
	END { for (i = 0; i < n; i++) print order[i] "=" val[order[i]] }
' "$cfgfile")

featenv=
for f in $FEATURES; do
	featenv="$featenv CARGO_FEATURE_$(echo "$f" | tr 'a-z-' 'A-Z_')=1"
done

mkdir -p "$OUT_DIR"
out=$OUT_DIR/../build-script.out

# Word splitting of $cfgenv and $featenv is intended: values hold no spaces.
# shellcheck disable=SC2086
(cd "$CARGO_MANIFEST_DIR" && env -i PATH="$PATH" $cfgenv $featenv \
	TARGET="$TARGET" HOST="$HOST" RUSTC="$RUSTC" \
	OPT_LEVEL="$OPT_LEVEL" PROFILE="$PROFILE" DEBUG="$DEBUG" \
	OUT_DIR="$OUT_DIR" CARGO_MANIFEST_DIR="$CARGO_MANIFEST_DIR" \
	CARGO_PKG_NAME="$CARGO_PKG_NAME" CARGO_ENCODED_RUSTFLAGS= \
	NUM_JOBS=1 "$script") >"$out"

${AWK:-awk} -v args="$argsfile.tmp" -v envf="$envfile.tmp" -v crate="$CARGO_PKG_NAME" '
	function fail(msg) { print crate ": build script: " msg > "/dev/stderr"; bad = 1 }
	BEGIN { printf "" > args; printf "" > envf }
	/^cargo:/ {
		line = $0
		new = sub(/^cargo::/, "", line)
		if (!new) sub(/^cargo:/, "", line)
		eq = index(line, "=")
		key = substr(line, 1, eq - 1)
		val = substr(line, eq + 1)
		if (key == "rustc-cfg") {
			print "--cfg" > args; print val > args
		} else if (key == "rustc-check-cfg") {
			print "--check-cfg" > args; print val > args; checkcfg = 1
		} else if (key == "rustc-env") {
			e = index(val, "=")
			v = substr(val, e + 1)
			gsub(/\047/, "\047\\\047\047", v)
			print "export " substr(val, 1, e - 1) "=\047" v "\047" > envf
		} else if (key == "warning") {
			print crate ": warning: " val > "/dev/stderr"
		} else if (key == "error") {
			fail(val)
		} else if (key ~ /^rerun-if-/ || key == "metadata") {
			# Meta mode and the depfiles decide when to rebuild.
		} else if (key ~ /^rustc-/ || new) {
			fail("unsupported directive: " $0)
		}
		# Anything else in the old single-colon form is metadata for
		# dependent build scripts (`links`), which nothing here uses.
	}
	END {
		# Once any check-cfg is given rustc checks every cfg, and
		# features are declared in Cargo.toml, which isn'\''t read here.
		if (checkcfg) {
			print "--check-cfg" > args; print "cfg(feature, values(any()))" > args
		}
		exit bad
	}
' "$out"

mv "$argsfile.tmp" "$argsfile"
mv "$envfile.tmp" "$envfile"
