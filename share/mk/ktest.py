#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
"""Boot a test kernel under QEMU and check its results.

    ktest.py TIMEOUT QEMU [ARG...]

Runs QEMU, echoing its output, for at most TIMEOUT seconds. The kernel prints
KTAP (see sys/kernel/src/kern/ktest.rs): a plan line, then `ok N name` or
`not ok N name` for each test, each preceded by a `# name` line. The run
passes only if QEMU exits successfully and every planned test passed, so a
kernel that stops early fails even if it powers off cleanly. A timeout is
blamed on the test that had started without finishing.
"""

import re
import subprocess
import sys
import threading

PLAN = re.compile(r"^1\.\.(\d+)$")
RESULT = re.compile(r"^(ok|not ok) (\d+) (.*)$")
STARTED = re.compile(r"^# (\S+)$")


def main():
    if len(sys.argv) < 3:
        sys.exit("usage: ktest.py TIMEOUT QEMU [ARG...]")
    timeout = float(sys.argv[1])
    cmd = sys.argv[2:]

    proc = subprocess.Popen(
        cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT
    )
    lines = []

    def read():
        for raw in proc.stdout:
            line = raw.decode(errors="replace").rstrip("\r\n")
            print(line, flush=True)
            lines.append(line)

    reader = threading.Thread(target=read)
    reader.start()
    timed_out = False
    try:
        status = proc.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        timed_out = True
        proc.kill()
        status = proc.wait()
    reader.join()

    plan = None
    results = {}
    started = None
    for line in lines:
        if m := PLAN.match(line):
            plan = int(m[1])
        elif m := RESULT.match(line):
            results[int(m[2])] = (m[1] == "ok", m[3])
            started = None
        elif m := STARTED.match(line):
            started = m[1]

    problems = []
    if timed_out:
        if started is not None:
            problems.append(f"{started} timed out after {timeout:g} s")
        else:
            problems.append(f"QEMU timed out after {timeout:g} s")
    if plan is None:
        problems.append("no test plan: the kernel didn't reach the tests")
    else:
        failed = [name for ok, name in results.values() if not ok]
        problems += [f"{name} failed" for name in failed]
        if len(results) < plan and not timed_out:
            problems.append(f"only {len(results)} of {plan} tests reported a result")
    if status != 0 and not timed_out:
        problems.append(f"QEMU exited with status {status}")

    passed = sum(ok for ok, _ in results.values())
    total = plan if plan is not None else 0
    if problems:
        for problem in problems:
            print(f"ktest: {problem}", file=sys.stderr)
        print(f"ktest: FAILED, {passed} of {total} passed", file=sys.stderr)
        sys.exit(1)
    print(f"ktest: {passed} of {total} passed")


if __name__ == "__main__":
    main()
