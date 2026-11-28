<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
-->

# bitfield

Types for values made of bit fields: control registers, page table entries,
device registers. A type is a newtype over an integer, defined by its layout:

```rust,ignore
bitfield! {
    /// The supervisor status register.
    pub struct Sstatus: usize {
        /// Supervisor interrupts are enabled.
        SIE: 1,
        SPP: 8,
        fs: 13..15 as ExtStatus,
        uxl: 32..34 as Option<Xlen>,
        SD: 63,
    }
}

bitenum! {
    pub enum ExtStatus: u8 {
        Off = 0,
        Initial = 1,
        Clean = 2,
        Dirty = 3,
    }
}
```

Each entry is one of:

| Entry               | Generates                                         |
|---------------------|---------------------------------------------------|
| `NAME: bit`         | a flag, `const NAME: Self`, tested with `contains` |
| `name: lo..hi`      | `name() -> repr`, `with_name(repr)`               |
| `name: lo..hi as T` | `name() -> T`, `with_name(T)`                     |
| `name: lo..hi as Option<T>` | `name() -> Option<T>`, `with_name(T)`     |

Every field also gets `name_mask() -> Self`, the field's bits, for clearing or
testing it as a whole. Ranges are half-open, as in Rust: `13..15` is bits 13
and 14.

`T` is a [`bitenum!`] enum. `as T` requires every value of the field to be one
of its variants, so the getter can't fail; `as Option<T>` gives `None` for the
values that aren't.

Everything that doesn't touch hardware is a `const fn`, so values can be
built in constants, and given to assembly as `const` operands:

```rust,ignore
sstatus_clear = const Sstatus::SIE.union(Sstatus::fs_mask()).bits(),
```

Layouts are checked when the crate using them compiles: entries must fit in
the type and not overlap, and a field's enum must fit in the field.

The macros are `macro_rules!`, not procedural macros, so building them needs
nothing but the compiler. They use `${concat(...)}` (the unstable
`macro_metavar_expr_concat`) to name `with_` and `_mask` functions, so a crate
that invokes them enables that feature too.
