#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
"""Join the crates' entries into rust-project.json, for rust-analyzer.

Usage: rust-project.py entrydir output

The tree builds without Cargo, so rust-analyzer learns the crate graph from
rust-project.json instead. Each crate's `rust-crates` target (bolt.rust.mk)
writes an entry to entrydir, one `key value` line each:

    name     crate name
    target   target triple; crates depend only on crates of the same one
    root     root source file
    srcdir   the directory its modules are in (for the sysroot's crates,
             the toolchain's rust-src library directory)
    edition  Rust edition
    sysroot  yes for the sysroot's crates (lib/sysroot), no for the rest
    member   yes for crates of the tree's own, no for the sysroot's and
             vendored crates (under external/), which rust-analyzer then
             treats as libraries
    cfgfile  `rustc --print cfg` for its target and codegen flags
    dep      an in-tree crate it uses, by name (repeated)
    feature  an enabled feature (repeated)
    bsargs   its build script's rustc argument file, for the --cfg flags
    bsenv    its build script's file of `export` lines, for env!()
    outdir   its build script's OUT_DIR

The sysroot's crates (lib/sysroot: core, compiler_builtins) become
rust-analyzer's sysroot, as `sysroot_project`, and the tree's crates the
workspace. rust-analyzer then gives every crate the sysroot, as --sysroot
does, and treats its core as the language's own (lang items, methods on
primitive types), which it does only for a sysroot. Without it,
rust-analyzer would load the host's std from rust-src, which the kernel
can't use.

There is one sysroot, so host crates, which link against the host's std, get
the kernel's instead; rust-analyzer can't follow their use of std yet.
"""

import json
import shlex
import sys
from pathlib import Path

REPEATED = ("dep", "feature")


def fail(msg):
    sys.exit(f"rust-project.py: {msg}")


def read_entry(path):
    entry = {k: [] for k in REPEATED}
    for line in path.read_text().splitlines():
        key, _, value = line.partition(" ")
        if key in REPEATED:
            entry[key].append(value)
        else:
            entry[key] = value
    for key in ("name", "target", "root", "srcdir", "edition", "sysroot",
                "member", "cfgfile"):
        if key not in entry:
            fail(f"{path}: no {key}")
    return entry


def cfgs(entry):
    out = Path(entry["cfgfile"]).read_text().splitlines()
    out += [f'feature="{f}"' for f in entry["feature"]]
    if "bsargs" in entry:
        args = Path(entry["bsargs"]).read_text().splitlines()
        out += [args[i + 1] for i, a in enumerate(args[:-1]) if a == "--cfg"]
    return out


def env(entry):
    out = {}
    if "bsenv" in entry:
        for line in Path(entry["bsenv"]).read_text().splitlines():
            words = shlex.split(line)
            if words[:1] == ["export"] and "=" in words[1]:
                key, _, value = words[1].partition("=")
                out[key] = value
    if "outdir" in entry:
        out["OUT_DIR"] = entry["outdir"]
    return out


def main():
    if len(sys.argv) != 3:
        fail("usage: rust-project.py entrydir output")
    entrydir, output = Path(sys.argv[1]), Path(sys.argv[2])
    if not entrydir.is_dir():
        fail(f"no crate entries in {entrydir}")

    # Sorted, so the file doesn't change between runs.
    entries = sorted((read_entry(p) for p in entrydir.iterdir()
                      if not p.name.endswith(".tmp")),
                     key=lambda e: (e["target"], e["name"]))
    sysroot = [e for e in entries if e["sysroot"] == "yes"]
    tree = [e for e in entries if e["sysroot"] == "no"]

    libdirs = {e["srcdir"] for e in sysroot}
    if len(libdirs) != 1:
        fail(f"sysroot crates from {len(libdirs)} rust-src directories, "
             "not 1")

    project = {
        "sysroot_src": libdirs.pop(),
        "sysroot_project": {"crates": crates(sysroot)},
        "crates": crates(tree),
    }
    tmp = output.with_name(output.name + ".tmp")
    tmp.write_text(json.dumps(project, indent="\t") + "\n")
    tmp.replace(output)


def crates(entries):
    """Return entries as rust-project.json crates, each depending on others
    in the same list."""
    index = {(e["target"], e["name"]): i for i, e in enumerate(entries)}
    out = []
    for e in entries:
        deps = []
        for name in e["dep"]:
            if (e["target"], name) not in index:
                fail(f"{e['name']}: no crate {name} for {e['target']}")
            deps.append({"crate": index[(e["target"], name)], "name": name})
        out.append({
            "display_name": e["name"],
            "root_module": e["root"],
            "edition": e["edition"],
            "deps": deps,
            "cfg": cfgs(e),
            "env": env(e),
            "target": e["target"],
            "is_workspace_member": e["member"] == "yes",
            "source": {"include_dirs": [e["srcdir"]], "exclude_dirs": []},
            "is_proc_macro": False,
        })
    return out


if __name__ == "__main__":
    main()
