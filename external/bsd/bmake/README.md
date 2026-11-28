<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
-->

# bmake

bmake, the portable distribution of NetBSD's make(1), by Simon J. Gerraty.

|           |                                                                    |
| --------- | ------------------------------------------------------------------ |
| Version   | 20260912 (see [`dist/VERSION`](dist/VERSION))                      |
| Source    | <https://www.crufty.net/ftp/pub/sjg/bmake-20260912.tar.gz>         |
| SHA-1     | `1a6488959dd79644ff19470a55aebf6c14143128`                         |
| SHA-256   | `b6bd32964cbe451be2838822c9d200b7c7e76a2a5947c03feb71dc6bd72988bd` |
| Signed by | sigs (OpenPGP) <sigs@crufty.net>                                   |
| Key       | `7E22 8507 C26D 8DC1 64F5  31BF BA54 C8AF 755A 2A99`               |

`dist/` is the release tarball extracted, unmodified. The key's fingerprint is the same on
keyserver.ubuntu.com and at <https://www.crufty.net/ftp/pub/sjg/Crufty.pub.asc>, and the
author's [bmake page](https://www.crufty.net/help/sjg/bmake.html) names it as the release
signing key. Older releases move to <https://www.crufty.net/ftp/pub/sjg/old/>.

## License

bmake is BSD-3-Clause ([`dist/LICENSE`](dist/LICENSE)). Some of its files say BSD-2-Clause, and
`dist/configure` is under the FSF's unlimited permission (FSFUL). Since `dist/` is unmodified,
[`REUSE.toml`](../../../REUSE.toml) at the top of the tree records this.

## Building

[`make.py`](../../../make.py) at the top of the tree builds it for the host, configured with
`--with-default-sys-path=.../share/mk` so it finds `share/mk` from any directory in the tree. It
rebuilds bmake when `dist/VERSION` changes. See `make.py` for details.

## Updating

1. Download `bmake-<version>.tar.gz` and its `.asc` from the source directory above.
2. Check the signature, and that it was made by the key above:

   ```sh
   gpg --verify bmake-<version>.tar.gz.asc bmake-<version>.tar.gz
   ```

3. Replace `dist/` with the tarball's `bmake/` directory, and update this file.
