// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2022-2026 xvanc <xvanc@trpn.cc>

use crate::{assert_struct_size, Elf};
use core::fmt;

pub struct Segment<'a, 'elf> {
    elf: &'a Elf<'elf>,
    hdr: &'elf ProgramHeader,
}

impl<'a, 'elf> Segment<'a, 'elf> {
    #[inline]
    pub(crate) fn new(elf: &'a Elf<'elf>, hdr: &'elf ProgramHeader) -> Segment<'a, 'elf> {
        Self { elf, hdr }
    }
}

impl<'elf> Segment<'_, 'elf> {
    #[inline]
    pub fn file_data(&self) -> &'elf [u8] {
        &self.elf.data[self.file_offset()..][..self.file_size()]
    }
}

impl fmt::Debug for Segment<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Segment")
            .field("kind", &self.kind())
            .field("flags", &self.flags())
            .field("virt_address", &format_args!("{:#018x}", self.vaddr))
            .field("phys_address", &format_args!("{:#018x}", self.paddr))
            .field("file_offset", &format_args!("{:#x}", self.file_offset))
            .field("file_size", &format_args!("{:#x}", self.file_size))
            .field("mem_size", &format_args!("{:#x}", self.mem_size))
            .field("alignment", &format_args!("{:#x}", self.alignment))
            .finish()
    }
}

impl core::ops::Deref for Segment<'_, '_> {
    type Target = ProgramHeader;

    fn deref(&self) -> &Self::Target {
        self.hdr
    }
}

/// A segment's permissions, in `p_flags`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SegmentFlags(u32);

impl SegmentFlags {
    pub const EXEC: Self = Self(0x1);
    pub const WRITE: Self = Self(0x2);
    pub const READ: Self = Self(0x4);

    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether every flag of `other` is set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl core::ops::BitOr for SegmentFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

#[repr(C)]
pub struct ProgramHeader {
    kind: u32,
    flags: SegmentFlags,
    file_offset: u64,
    vaddr: u64,
    paddr: u64,
    file_size: u64,
    mem_size: u64,
    pub alignment: u64,
}

assert_struct_size!(ProgramHeader, 56);

impl ProgramHeader {
    #[inline]
    pub const fn kind(&self) -> SegmentKind {
        SegmentKind::from_u32(self.kind)
    }

    #[inline]
    pub const fn flags(&self) -> SegmentFlags {
        self.flags
    }

    #[inline]
    pub const fn file_offset(&self) -> usize {
        self.file_offset as _
    }

    #[inline]
    pub const fn file_size(&self) -> usize {
        self.file_size as _
    }

    #[inline]
    pub const fn mem_size(&self) -> usize {
        self.mem_size as _
    }

    #[inline]
    pub const fn virtual_address(&self) -> u64 {
        self.vaddr
    }

    #[inline]
    pub const fn physical_address(&self) -> u64 {
        self.paddr
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SegmentKind {
    Null,
    Load,
    Dynamic,
    Interp,
    Note,
    Shlib,
    Phdr,
    Tls,
    Unwind,
    EhFrame,
    Stack,
    Relro,
    EnvSpecific(u32),
    CpuSpecific(u32),
    Unknown(u32),
}

impl SegmentKind {
    pub const fn from_u32(x: u32) -> SegmentKind {
        match x {
            0 => Self::Null,
            1 => Self::Load,
            2 => Self::Dynamic,
            3 => Self::Interp,
            4 => Self::Note,
            5 => Self::Shlib,
            6 => Self::Phdr,
            7 => Self::Tls,
            0x6464e550 => Self::Unwind,
            0x6474e550 => Self::EhFrame,
            0x6474e551 => Self::Stack,
            0x6474e552 => Self::Relro,
            0x60000000..=0x6fffffff => Self::EnvSpecific(x),
            0x70000000..=0x7fffffff => Self::CpuSpecific(x),
            _ => Self::Unknown(x),
        }
    }
}
