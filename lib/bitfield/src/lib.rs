// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

#![doc = include_str!("../README.md")]
#![no_std]
#![feature(macro_metavar_expr_concat)]

/// Defines a bit-field type. See the [crate documentation](crate).
#[macro_export]
macro_rules! bitfield {
    (
        $(#[$attr:meta])*
        $vis:vis struct $name:ident: $repr:ty {
            $($body:tt)*
        }
    ) => {
        $crate::bitfield!(@parse [$(#[$attr])* $vis $name $repr] [] $($body)*);
    };

    //
    // Parse the entries one at a time into a list of
    // `(kind name [attrs] (lo) (hi) type)`, where kind is flag, raw, enum or
    // option, then emit the type from that list.
    //
    (@parse $head:tt [$($acc:tt)*]) => {
        $crate::bitfield!(@emit $head $($acc)*);
    };
    (@parse $head:tt [$($acc:tt)*]
        $(#[$m:meta])* $f:ident: $lo:literal..$hi:literal as Option<$ty:ty>
        $(, $($rest:tt)*)?
    ) => {
        $crate::bitfield!(@parse $head
            [$($acc)* (option $f [$(#[$m])*] ($lo) ($hi) $ty)] $($($rest)*)?);
    };
    (@parse $head:tt [$($acc:tt)*]
        $(#[$m:meta])* $f:ident: $lo:literal..$hi:literal as $ty:ty
        $(, $($rest:tt)*)?
    ) => {
        $crate::bitfield!(@parse $head
            [$($acc)* (enum $f [$(#[$m])*] ($lo) ($hi) $ty)] $($($rest)*)?);
    };
    (@parse $head:tt [$($acc:tt)*]
        $(#[$m:meta])* $f:ident: $lo:literal..$hi:literal
        $(, $($rest:tt)*)?
    ) => {
        $crate::bitfield!(@parse $head
            [$($acc)* (raw $f [$(#[$m])*] ($lo) ($hi))] $($($rest)*)?);
    };
    (@parse $head:tt [$($acc:tt)*]
        $(#[$m:meta])* $f:ident: $bit:literal
        $(, $($rest:tt)*)?
    ) => {
        $crate::bitfield!(@parse $head
            [$($acc)* (flag $f [$(#[$m])*] ($bit) ($bit + 1))] $($($rest)*)?);
    };

    (@emit [$(#[$attr:meta])* $vis:vis $name:ident $repr:ty]
        $(($kind:ident $f:ident [$(#[$m:meta])*] $lo:tt $hi:tt $($ty:ty)?))*
    ) => {
        $(#[$attr])*
        #[repr(transparent)]
        #[derive(Clone, Copy, Eq, PartialEq)]
        $vis struct $name($repr);

        impl $name {
            $($crate::bitfield!(@item $kind $repr; $(#[$m])* $f $lo $hi $($ty)?);)*

            /// No bits set.
            pub const fn empty() -> Self {
                Self(0)
            }

            /// The value with exactly these bits, including any that no
            /// entry names.
            pub const fn from_bits(bits: $repr) -> Self {
                Self(bits)
            }

            pub const fn bits(self) -> $repr {
                self.0
            }

            pub const fn union(self, rhs: Self) -> Self {
                Self(self.0 | rhs.0)
            }

            pub const fn intersection(self, rhs: Self) -> Self {
                Self(self.0 & rhs.0)
            }

            /// `self` without the bits of `rhs`.
            pub const fn difference(self, rhs: Self) -> Self {
                Self(self.0 & !rhs.0)
            }

            /// Whether every bit of `rhs` is set.
            pub const fn contains(self, rhs: Self) -> bool {
                self.0 & rhs.0 == rhs.0
            }

            /// Whether any bit of `rhs` is set.
            pub const fn intersects(self, rhs: Self) -> bool {
                self.0 & rhs.0 != 0
            }
        }

        // The layout's checks, which fail the build.
        const _: () = {
            let mut used: $repr = 0;
            $(
                assert!($lo < $hi && $hi <= <$repr>::BITS,
                    concat!(stringify!($name), "::", stringify!($f),
                        " doesn't fit in ", stringify!($repr)));
                let mask = $crate::bitfield!(@mask $repr; $lo $hi);
                assert!(used & mask == 0,
                    concat!(stringify!($name), "::", stringify!($f),
                        " overlaps an earlier entry"));
                used |= mask;
                $crate::bitfield!(@check $kind $name $f $lo $hi $($ty)?);
            )*
            let _ = used;
        };

        impl ::core::ops::BitOr for $name {
            type Output = Self;

            fn bitor(self, rhs: Self) -> Self {
                self.union(rhs)
            }
        }

        impl ::core::ops::BitOrAssign for $name {
            fn bitor_assign(&mut self, rhs: Self) {
                *self = self.union(rhs);
            }
        }

        impl ::core::ops::BitAnd for $name {
            type Output = Self;

            fn bitand(self, rhs: Self) -> Self {
                self.intersection(rhs)
            }
        }

        impl ::core::ops::BitAndAssign for $name {
            fn bitand_assign(&mut self, rhs: Self) {
                *self = self.intersection(rhs);
            }
        }

        impl ::core::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                ::core::write!(f, concat!(stringify!($name), "({:#x}:"), self.0)?;
                $($crate::bitfield!(@debug $kind self f $f);)*
                f.write_str(")")
            }
        }
    };

    // The entry's bits, as a $repr.
    (@mask $repr:ty; $lo:tt $hi:tt) => {
        (<$repr>::MAX >> (<$repr>::BITS - ($hi - $lo))) << $lo
    };

    (@item flag $repr:ty; $(#[$m:meta])* $f:ident $lo:tt $hi:tt) => {
        $(#[$m])*
        pub const $f: Self = Self(1 << $lo);
    };
    (@item raw $repr:ty; $(#[$m:meta])* $f:ident $lo:tt $hi:tt) => {
        $(#[$m])*
        pub const fn $f(self) -> $repr {
            (self.0 & $crate::bitfield!(@mask $repr; $lo $hi)) >> $lo
        }

        #[doc = concat!("`self` with [`", stringify!($f), "`](Self::",
            stringify!($f), ") set to `value`, which must fit in the field.")]
        pub const fn ${concat(with_, $f)}(self, value: $repr) -> Self {
            let mask = $crate::bitfield!(@mask $repr; $lo $hi);
            assert!(value <= mask >> $lo, "value doesn't fit in the field");
            Self((self.0 & !mask) | (value << $lo))
        }

        $crate::bitfield!(@mask_fn $repr; $f $lo $hi);
    };
    (@item enum $repr:ty; $(#[$m:meta])* $f:ident $lo:tt $hi:tt $ty:ty) => {
        $(#[$m])*
        pub const fn $f(self) -> $ty {
            let mask = $crate::bitfield!(@mask $repr; $lo $hi);
            // Every value of the field is a variant (see @check).
            match <$ty>::from_bits(((self.0 & mask) >> $lo) as _) {
                Some(value) => value,
                None => unreachable!(),
            }
        }

        $crate::bitfield!(@enum_setter $repr; $f $lo $hi $ty);
        $crate::bitfield!(@mask_fn $repr; $f $lo $hi);
    };
    (@item option $repr:ty; $(#[$m:meta])* $f:ident $lo:tt $hi:tt $ty:ty) => {
        $(#[$m])*
        pub const fn $f(self) -> Option<$ty> {
            let mask = $crate::bitfield!(@mask $repr; $lo $hi);
            <$ty>::from_bits(((self.0 & mask) >> $lo) as _)
        }

        $crate::bitfield!(@enum_setter $repr; $f $lo $hi $ty);
        $crate::bitfield!(@mask_fn $repr; $f $lo $hi);
    };

    (@enum_setter $repr:ty; $f:ident $lo:tt $hi:tt $ty:ty) => {
        #[doc = concat!("`self` with [`", stringify!($f), "`](Self::",
            stringify!($f), ") set to `value`.")]
        pub const fn ${concat(with_, $f)}(self, value: $ty) -> Self {
            let mask = $crate::bitfield!(@mask $repr; $lo $hi);
            Self((self.0 & !mask) | ((value.bits() as $repr) << $lo))
        }
    };
    (@mask_fn $repr:ty; $f:ident $lo:tt $hi:tt) => {
        #[doc = concat!("The bits of [`", stringify!($f), "`](Self::",
            stringify!($f), ").")]
        pub const fn ${concat($f, _mask)}() -> Self {
            Self($crate::bitfield!(@mask $repr; $lo $hi))
        }
    };

    // Checks of an enum field, beyond those every entry gets. The enum must
    // fit in the field, and its representation hold the field's values, so
    // that converting to it can't drop bits; for `as T`, every value of the
    // field must be a variant.
    (@check enum $name:ident $f:ident $lo:tt $hi:tt $ty:ty) => {
        $crate::bitfield!(@check option $name $f $lo $hi $ty);
        assert!(<$ty>::__BITFIELD_VARIANTS == 1 << ($hi - $lo),
            concat!(stringify!($name), "::", stringify!($f), ": not every value is a variant of ",
                stringify!($ty), "; use Option<", stringify!($ty), ">"));
    };
    (@check option $name:ident $f:ident $lo:tt $hi:tt $ty:ty) => {
        assert!($hi - $lo <= <$ty>::__BITFIELD_BITS,
            concat!(stringify!($name), "::", stringify!($f), " is wider than ",
                stringify!($ty), "'s representation"));
        assert!(<$ty>::__BITFIELD_MAX >> ($hi - $lo) == 0,
            concat!(stringify!($name), "::", stringify!($f), " is too narrow for ",
                stringify!($ty)));
    };
    (@check $kind:ident $name:ident $f:ident $lo:tt $hi:tt) => {};

    (@debug flag $self:ident $fmt:ident $f:ident) => {
        if $self.contains(Self::$f) {
            $fmt.write_str(concat!(" ", stringify!($f)))?;
        }
    };
    (@debug raw $self:ident $fmt:ident $f:ident) => {
        ::core::write!($fmt, concat!(" ", stringify!($f), "={:#x}"), $self.$f())?;
    };
    (@debug $kind:ident $self:ident $fmt:ident $f:ident) => {
        ::core::write!($fmt, concat!(" ", stringify!($f), "={:?}"), $self.$f())?;
    };
}

/// Defines an enum for a [`bitfield!`] field: a fieldless enum with the given
/// representation, and conversions to and from it. Values are literals.
///
/// ```ignore
/// bitenum! {
///     pub enum Mode: u8 {
///         Bare = 0,
///         Sv39 = 8,
///     }
/// }
/// ```
#[macro_export]
macro_rules! bitenum {
    (
        $(#[$attr:meta])*
        $vis:vis enum $name:ident: $repr:ident {
            $($(#[$m:meta])* $var:ident = $val:literal),* $(,)?
        }
    ) => {
        $(#[$attr])*
        #[repr($repr)]
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        $vis enum $name {
            $($(#[$m])* $var = $val,)*
        }

        impl $name {
            /// The variant with this value, if there is one.
            pub const fn from_bits(bits: $repr) -> Option<Self> {
                match bits {
                    $($val => Some(Self::$var),)*
                    _ => None,
                }
            }

            pub const fn bits(self) -> $repr {
                self as $repr
            }

            // For bitfield!'s checks.
            #[doc(hidden)]
            pub const __BITFIELD_VARIANTS: u128 = <[&str]>::len(&[$(stringify!($var)),*]) as u128;
            #[doc(hidden)]
            pub const __BITFIELD_MAX: u128 = {
                let mut max = 0;
                $(
                    if $val as u128 > max {
                        max = $val as u128;
                    }
                )*
                max
            };
            #[doc(hidden)]
            pub const __BITFIELD_BITS: u32 = <$repr>::BITS;
        }
    };
}
