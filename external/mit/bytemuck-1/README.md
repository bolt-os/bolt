<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
-->

# bytemuck

bytemuck, a crate for casting between plain-old-data types and bytes, by Daniel "Lokathor" Gee.

|           |                                                                         |
| --------- | ----------------------------------------------------------------------- |
| Version   | 1.25.2                                                                  |
| Source    | <https://static.crates.io/crates/bytemuck/bytemuck-1.25.2.crate>        |
| SHA-1     | `01d0337d53c4d5572e20e557bfe99074a3b6651d`                              |
| SHA-256   | `95832e849adfb21180ccb6826a99da14e5d266ae5c2e668e1602cf234f153797`      |
| Commit    | `f363643e951a7ac9e4b9921de982f2b0918902e3`, tag `v1.25.2`               |
| Signed by | Nobody: crates.io releases aren't signed, and the tag isn't either      |

`dist/` is the `.crate` extracted, unmodified. Its SHA-256 is the `cksum` that the crates.io index
gives for this version (<https://index.crates.io/by/te/bytemuck>), the same check Cargo makes. The
commit is the one `dist/.cargo_vcs_info.json` records, and the upstream repository's `v1.25.2` tag
(<https://github.com/Lokathor/bytemuck>) points at it.

## License

bytemuck is under any of Zlib, Apache-2.0 or MIT, at the user's choice ([`dist/LICENSE-MIT`],
[`dist/LICENSE-APACHE`], [`dist/LICENSE-ZLIB`]). bolt uses it under MIT.
Since `dist/` is unmodified, [`REUSE.toml`](../../../REUSE.toml) at the top of the
tree records the license of its files.

[`dist/LICENSE-MIT`]: dist/LICENSE-MIT
[`dist/LICENSE-APACHE`]: dist/LICENSE-APACHE
[`dist/LICENSE-ZLIB`]: dist/LICENSE-ZLIB

## Building

[`lib/bytemuck`](../../../lib/bytemuck/Makefile) builds it, with no features. Its dependencies
(`bytemuck_derive`, for `derive`, and `rustversion`) are all optional, so it then has none. `derive`
is a procedural macro, which the build doesn't support: implement `Zeroable` and `Pod` by hand, and
check next to each implementation that the type has no padding.

## Updating

1. Find the new version's `cksum` in the index above, and download its `.crate`:

   ```sh
   curl -fLO https://static.crates.io/crates/bytemuck/bytemuck-<version>.crate
   ```

2. Check the download against the `cksum`:

   ```sh
   shasum -a 256 bytemuck-<version>.crate
   ```

3. Check that the commit in its `.cargo_vcs_info.json` is the one the upstream `v<version>` tag
   points at.
4. Replace `dist/` with the `.crate`'s `bytemuck-<version>/` directory, read the diff, and update
   this file. Check that the dependencies used without features are still none, in its
   `Cargo.toml`.

This directory holds bytemuck's 1.x series, the versions Cargo treats as compatible. A 1.x update
replaces `dist/` in place; a 2.x would go in a new `bytemuck-2/` beside it.
