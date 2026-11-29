// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2022-2026 xvanc <xvanc@trpn.cc>

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Version {
    None,
    Current,
    Unknown(u32),
}

impl Version {
    pub const fn from_u32(x: u32) -> Version {
        match x {
            0 => Version::None,
            1 => Version::Current,
            _ => Version::Unknown(x),
        }
    }

    #[inline]
    pub const fn from_u8(x: u8) -> Version {
        Self::from_u32(x as u32)
    }
}

/// ELF File Type
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ElfType {
    /// No file type
    None,
    /// Relocatable object file
    Rel,
    /// Executable file
    Exec,
    /// Shared object file
    Dyn,
    /// Core file
    Core,
    /// Environment-specific
    EnvSpecific(u16),
    /// Processor-specific
    CpuSpecific(u16),
    Unknown(u16),
}

impl ElfType {
    pub const fn from_u16(x: u16) -> ElfType {
        match x {
            0 => ElfType::None,
            1 => ElfType::Rel,
            2 => ElfType::Exec,
            3 => ElfType::Dyn,
            4 => ElfType::Core,
            0xfe00..=0xfeff => ElfType::EnvSpecific(x),
            0xff00..=0xffff => ElfType::CpuSpecific(x),
            _ => ElfType::Unknown(x),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Machine {
    None,
    X86_64,
    Aarch64,
    Riscv,
    Unknown(u16),
}

impl Machine {
    pub const fn from_u16(x: u16) -> Machine {
        match x {
            0 => Machine::None,
            62 => Machine::X86_64,
            183 => Machine::Aarch64,
            243 => Machine::Riscv,
            _ => Machine::Unknown(x),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Class {
    None,
    Bits32,
    Bits64,
    Unknown(u8),
}

impl Class {
    pub const fn from_u8(x: u8) -> Class {
        match x {
            0 => Self::None,
            1 => Self::Bits32,
            2 => Self::Bits64,
            _ => Self::Unknown(x),
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Bits32 => 1,
            Self::Bits64 => 2,
            Self::Unknown(x) => x,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Data {
    None,
    TwosCompLittle,
    TwosCompBig,
    Unknown(u8),
}

impl Data {
    pub const fn from_u8(x: u8) -> Data {
        match x {
            0 => Self::None,
            1 => Self::TwosCompLittle,
            2 => Self::TwosCompBig,
            _ => Self::Unknown(x),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OsAbi {
    SysV,
    NetBSD,
    Linux,
    FreeBSD,
    OpenBSD,
    Standalone,
    Unknown(u8),
}

impl OsAbi {
    pub const fn from_u8(x: u8) -> OsAbi {
        match x {
            0 => Self::SysV,
            2 => Self::NetBSD,
            3 => Self::Linux,
            9 => Self::FreeBSD,
            12 => Self::OpenBSD,
            255 => Self::Standalone,
            _ => Self::Unknown(x),
        }
    }
}
