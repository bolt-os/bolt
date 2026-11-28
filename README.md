<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
-->

# bolt

An operating system for RISC-V (riscv64), written in Rust: a kernel with its drivers in-kernel, a
capability-based userland built on handles rather than file descriptors or user IDs, and a
BSD-style base system built from this one tree. The goal is for bolt to build itself.

The tree holds the whole boot chain:

- **ion**, the RISC-V SBI firmware, which prepares the machine;
- **spark**, the bootloader, which starts the kernel;
- **bolt**, the operating system.

This tree is a fresh start. An earlier version, written in C under the name ion, is not part of
its history.

**Status:** nothing builds yet.

## Layout

Planned:

| Directory   | Contents                                                                     |
| ----------- | ---------------------------------------------------------------------------- |
| `sys/`      | the kernel                                                                   |
| `lib/`      | crates shared by the kernel, boot, firmware, userland and host tools         |
| `user/`     | userland: `bin/`, `sbin/`, and its libraries                                 |
| `boot/`     | spark, the bootloader                                                        |
| `firmware/` | ion, the RISC-V SBI firmware                                                 |
| `tools/`    | programs run on the build machine                                            |
| `dts/`      | device trees for the supported boards                                        |
| `external/` | code from other projects, each with a README saying where it came from       |
| `share/mk/` | the build system's makefiles                                                 |
| `release/`  | boot images and the release layout                                           |

## Building

The tree is built with bmake, through `./make.py` at the top, which builds bmake itself first.
The Rust toolchain is pinned in [`rust-toolchain.toml`](rust-toolchain.toml).

## Commit messages

```
vm: handle COW faults on shared amaps

Why the change was made, wrapped at 72 columns. The diff shows how.

Fixes: 3f2a9c1 ("vm: share amaps between forked vmspaces")
```

- The summary starts with the area, taken from the path (`kern`, `vm`, `riscv`, `lib/vmem`,
  `build`, `external/bmake`, or `tree` for tree-wide changes), followed by a lowercase,
  imperative summary of about 50 characters and no trailing period.
- The body explains why, wrapped at 72 columns.
- Trailers go at the end, in git's standard form: `Fixes:`, and `Assisted-By:` for work done
  with an AI assistant.
- Commits that import code from elsewhere record where it came from: the source, version, hash
  and signing key, and whether it's unmodified.

[`.gitmessage`](.gitmessage) has the same reminders as a commit template. Enable it once per
clone with `git config commit.template .gitmessage`.

## License

bolt's code is BSD-3-Clause. Its device tree sources and bindings under `dts/` are BSD-2-Clause.
Code from other projects keeps its own license.

The tree follows the [REUSE](https://reuse.software) specification:

- every file carries `SPDX-License-Identifier` and `SPDX-FileCopyrightText` lines;
- files that can't hold a comment, and vendored code that must stay unmodified, are covered by
  [`REUSE.toml`](REUSE.toml);
- the license texts are in [`LICENSES/`](LICENSES).

Check it with `reuse lint`.
