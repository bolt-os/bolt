#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
"""Build bolt with the tree's own bmake.

Usage: make.py [--rebuild-bmake] [--print-bmake] [bmake arguments ...]

The first run builds bmake from external/bsd/bmake/dist with the host's C
compiler, into ${OBJROOT}/host/bin/bmake. Later runs rebuild it only when the
sources' version or the configuration below changes. Then bmake runs in the
current directory with the remaining arguments, so

    ./make.py -j8
    cd sys && ../make.py run KERNCONF=VISIONFIVE2

work as `bmake` would. bmake takes no long options, so anything starting with
`--` is for this script:

    --rebuild-bmake   rebuild bmake even if it's up to date
    --print-bmake     print the path to bmake (building it if needed) and exit

The bmake built here finds share/mk on its own: its default system path is
`.../share/mk`, which searches upward from the current directory, as
FreeBSD's bmake does. It has no fallback, so outside the tree it fails with
"no system rules" rather than reading some other sys.mk.

Environment:

    OBJROOT   root of build output (default: <tree>/build); also taken from
              OBJROOT=... on the command line, as share/mk does
    HOSTCC    host C compiler used to build bmake (default: cc)
"""

import fcntl
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

SRCTOP = Path(__file__).resolve().parent
BMAKE_SRCDIR = SRCTOP / "external/bsd/bmake/dist"

# Changing these rebuilds bmake.
CONFIGURE_ARGS = [
    "--with-default-sys-path=.../share/mk",
    # Meta mode runs without filemon (see share/mk/bolt.init.mk).
    "--without-filemon",
]


def fail(msg):
    sys.exit(f"make.py: {msg}")


def objroot(args):
    """Return OBJROOT the way share/mk/bolt.env.mk sees it."""
    for arg in reversed(args):
        if arg.startswith("OBJROOT="):
            return Path(arg.split("=", 1)[1]).resolve()
    if os.environ.get("OBJROOT"):
        return Path(os.environ["OBJROOT"]).resolve()
    return SRCTOP / "build"


def source_version():
    for line in (BMAKE_SRCDIR / "VERSION").read_text().splitlines():
        if line.startswith("_MAKE_VERSION="):
            return line.split("=", 1)[1].strip()
    fail(f"no _MAKE_VERSION in {BMAKE_SRCDIR / 'VERSION'}")


def installed_version(bmake):
    if not bmake.exists():
        return None
    # -r skips sys.mk, so this works from any directory.
    result = subprocess.run(
        [bmake, "-r", "-f", "/dev/null", "-V", "MAKE_VERSION"],
        capture_output=True, text=True)
    return result.stdout.strip() if result.returncode == 0 else None


def bootstrap_bmake(objroot, force):
    """Build bmake if needed and return its path."""
    builddir = objroot / "host/external/bsd/bmake"
    bindir = objroot / "host/bin"
    bmake = bindir / "bmake"
    stamp = builddir / ".make-py-config"

    hostcc = os.environ.get("HOSTCC", "cc")
    config = shlex.join([f"CC={hostcc}", *CONFIGURE_ARGS])
    version = source_version()

    def up_to_date():
        return (installed_version(bmake) == version
                and stamp.exists() and stamp.read_text() == config)

    if not force and up_to_date():
        return bmake

    # Only one run builds at a time. The lock file lives outside builddir,
    # which the build deletes.
    lockfile = objroot / "host/bmake.lock"
    lockfile.parent.mkdir(parents=True, exist_ok=True)
    with lockfile.open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        # Another run may have built it while this one waited.
        if not force and up_to_date():
            return bmake
        build_bmake(builddir, bindir, bmake, stamp, hostcc, config, version)
    return bmake


def build_bmake(builddir, bindir, bmake, stamp, hostcc, config, version):
    print(f"make.py: bootstrapping bmake {version} into {bmake}", file=sys.stderr)
    if builddir.exists():
        shutil.rmtree(builddir)
    builddir.mkdir(parents=True)
    log = builddir / "bootstrap.log"

    env = dict(os.environ, CC=hostcc)
    # Don't let a make that runs this script pass its flags to the build.
    for var in ("MAKEFLAGS", "MAKELEVEL", "MFLAGS", "MAKE", "MAKESYSPATH"):
        env.pop(var, None)

    # Like NetBSD's tools/make/buildmake.sh: configure, then build with the
    # generated script. bmake's boot-strap would also run its unit tests and
    # install its own mk files, which bolt doesn't use.
    steps = [
        ["sh", str(BMAKE_SRCDIR / "configure"), *CONFIGURE_ARGS],
        ["sh", "./make-bootstrap.sh"],
    ]
    with log.open("w") as out:
        for step in steps:
            out.write(f"+ {shlex.join(step)}\n")
            out.flush()
            if subprocess.run(step, cwd=builddir, env=env,
                              stdout=out, stderr=subprocess.STDOUT).returncode:
                sys.stderr.write(log.read_text()[-4000:])
                fail(f"bootstrapping bmake failed; see {log}")

    bindir.mkdir(parents=True, exist_ok=True)
    tmp = bindir / "bmake.tmp"
    shutil.copy2(builddir / "bmake", tmp)
    tmp.replace(bmake)
    stamp.write_text(config)


def main():
    ours = [a for a in sys.argv[1:] if a.startswith("--")]
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    for opt in ours:
        if opt not in ("--rebuild-bmake", "--print-bmake", "--help"):
            fail(f"unknown option {opt} (see --help)")
    if "--help" in ours:
        print(__doc__.strip())
        return

    bmake = bootstrap_bmake(objroot(args), "--rebuild-bmake" in ours)
    if "--print-bmake" in ours:
        print(bmake)
        return

    cwd = Path.cwd().resolve()
    if cwd != SRCTOP and SRCTOP not in cwd.parents:
        fail(f"run this from a directory in {SRCTOP}")

    os.execv(bmake, [str(bmake), *args])


if __name__ == "__main__":
    main()
