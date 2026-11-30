// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2023-2026 xvanc <xvanc@trpn.cc>

#![doc = include_str!("../README.md")]
#![cfg_attr(not(test), no_std)]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod node;
pub mod parser;
pub mod prop;
#[cfg(test)]
mod test_blob;

pub use node::{CellCounts, Node};
pub use parser::{Parse, PropParser};
pub use prop::Prop;

use core::{fmt, mem::size_of};
use endian::{u32_be, u64_be};
use parser::{FDT_BEGIN_NODE, Parser};

pub type Result<T, E = Error> = core::result::Result<T, E>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidData(bytemuck::PodCastError),
    InvalidHeader,
    InvalidSlice,
    InvalidPropType,
    InvalidUtf8,
    MalformedDtb,
    /// The blob isn't at an 8-byte boundary, which its memory reservations
    /// need to be read in place
    Misaligned,
    NoData,
    /// A requested node or property was not found
    NotFound,
    /// The parser unexpectedly encountered the end of a stream
    UnexpectedEndOfStream,
    UnexpectedCell {
        expected: Cell,
        found: Cell,
    },
    UnsupportedVersion,
}

impl From<bytemuck::PodCastError> for Error {
    fn from(error: bytemuck::PodCastError) -> Error {
        Error::InvalidData(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidData(error) => write!(f, "invalid data: {error}"),
            Error::InvalidHeader => f.write_str("not a device tree: bad magic number"),
            Error::InvalidSlice => f.write_str("the slice isn't the size the header gives"),
            Error::InvalidPropType => f.write_str("property isn't of the type asked for"),
            Error::InvalidUtf8 => f.write_str("string isn't valid UTF-8"),
            Error::MalformedDtb => f.write_str("malformed device tree"),
            Error::Misaligned => f.write_str("device tree isn't 8-byte aligned"),
            Error::NoData => f.write_str("no data left"),
            Error::NotFound => f.write_str("node or property not found"),
            Error::UnexpectedEndOfStream => f.write_str("unexpected end of the structure block"),
            Error::UnexpectedCell { expected, found } => {
                write!(f, "expected token {expected:#x}, found {found:#x}")
            }
            Error::UnsupportedVersion => f.write_str("unsupported device tree version"),
        }
    }
}

impl core::error::Error for Error {}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FdtHeader {
    pub magic: u32_be,
    pub total_size: u32_be,
    pub struct_offset: u32_be,
    pub string_offset: u32_be,
    pub rsvmap_offset: u32_be,
    pub version: u32_be,
    pub last_compatible_version: u32_be,
    pub boot_cpuid: u32_be,
    pub string_size: u32_be,
    pub struct_size: u32_be,
}

// SAFETY: FdtHeader is #[repr(C)] and made only of u32_be, which is Pod, so
// it has no padding, and any bytes and all zeros are valid.
unsafe impl bytemuck::Zeroable for FdtHeader {}
// SAFETY: As for Zeroable.
unsafe impl bytemuck::Pod for FdtHeader {}

impl FdtHeader {
    /// The header at the start of `bytes`, if it's a device tree's, and of a
    /// version this crate reads: 17, or a later one that a version 17 reader
    /// can read. Version 17 is the first with the structure block's size.
    pub fn new(bytes: &[u8]) -> Result<&FdtHeader, Error> {
        let bytes = bytes
            .get(..size_of::<FdtHeader>())
            .ok_or(Error::InvalidSlice)?;
        let header = bytemuck::try_from_bytes::<FdtHeader>(bytes)?;
        if header.magic.get() != 0xd00dfeed {
            return Err(Error::InvalidHeader);
        }
        if header.version.get() < 17 || header.last_compatible_version.get() > 17 {
            return Err(Error::UnsupportedVersion);
        }
        Ok(header)
    }
}

pub type Cell = u32_be;

/// Checks that a blob starts at an 8-byte boundary. The spec aligns the
/// memory reservation block to 8 bytes within the blob, for its 64-bit
/// fields, so the blob must be aligned for them to be read in place.
fn check_alignment(dtb: *const u8) -> Result<()> {
    if dtb.addr().is_multiple_of(8) {
        Ok(())
    } else {
        Err(Error::Misaligned)
    }
}

/// The `size` bytes at `offset` in the blob, as the header places a block.
fn block(dtb: &[u8], offset: u32_be, size: usize) -> Result<&[u8]> {
    dtb.get(offset.get() as usize..)
        .and_then(|rest| rest.get(..size))
        .ok_or(Error::MalformedDtb)
}

/// Flattened Device Tree
#[derive(Clone, Copy, Debug)]
pub struct Fdt<'dtb> {
    dtb: &'dtb [u8],
    header: &'dtb FdtHeader,
    /// Memory Reservation Block
    pub memory_reservations: &'dtb [MemoryReservation],
    tree: &'dtb [Cell],
    strs: &'dtb str,
}

impl<'dtb> Fdt<'dtb> {
    /// Create an `Fdt` from a buffer
    ///
    /// The whole blob is checked once, here, so walking the tree afterwards
    /// can't fail on a malformed blob.
    ///
    /// # Errors
    ///
    /// - [`Error::Misaligned`]: `dtb` isn't at an 8-byte boundary, where
    ///   firmware must place it.
    /// - [`Error::InvalidSlice`]: `dtb` is shorter than the header, or isn't
    ///   the size the header gives.
    /// - [`Error::InvalidHeader`]: it isn't a device tree.
    /// - [`Error::UnsupportedVersion`]: its version isn't one this crate reads.
    /// - [`Error::MalformedDtb`]: a block lies outside the blob, the memory
    ///   reservations don't end, or the structure block is malformed.
    /// - [`Error::UnexpectedEndOfStream`]: the structure block stops short.
    /// - [`Error::InvalidUtf8`]: the strings block, or a node's name, isn't
    ///   UTF-8.
    /// - [`Error::InvalidData`]: the header puts a block at an offset that
    ///   isn't aligned for its contents.
    pub fn new(dtb: &'dtb [u8]) -> Result<Fdt<'dtb>, Error> {
        check_alignment(dtb.as_ptr())?;
        let header = FdtHeader::new(dtb)?;
        if header.total_size.get() as usize != dtb.len() {
            return Err(Error::InvalidSlice);
        }
        Self::new_(header, dtb)
    }

    /// Create an `Fdt` from a raw pointer
    ///
    /// # Safety
    ///
    /// The pointer must point to a device tree blob, readable for the size its
    /// header gives, for `'dtb`.
    ///
    /// # Errors
    ///
    /// This function errors for the same reasons as [`Fdt::new()`].
    pub unsafe fn from_ptr(ptr: *const u8) -> Result<Fdt<'dtb>, Error> {
        check_alignment(ptr)?;
        // SAFETY: The caller's obligation: the blob is readable, which
        // includes its header.
        let header_bytes = unsafe { core::slice::from_raw_parts(ptr, size_of::<FdtHeader>()) };
        let header = FdtHeader::new(header_bytes)?;
        // SAFETY: The caller's obligation: the blob is readable for the size
        // its header gives.
        let dtb = unsafe { core::slice::from_raw_parts(ptr, header.total_size.get() as usize) };
        Self::new_(header, dtb)
    }

    fn new_(header: &'dtb FdtHeader, dtb: &'dtb [u8]) -> Result<Fdt<'dtb>> {
        let tree = bytemuck::try_cast_slice::<_, Cell>(block(
            dtb,
            header.struct_offset,
            header.struct_size.get() as usize,
        )?)?;
        let strs = core::str::from_utf8(block(
            dtb,
            header.string_offset,
            header.string_size.get() as usize,
        )?)
        .map_err(|_| Error::InvalidUtf8)?;

        // The reservations end with an entry of zeros, which must be in the
        // blob.
        let memory_reservations = {
            let rsvmap = dtb
                .get(header.rsvmap_offset.get() as usize..)
                .ok_or(Error::MalformedDtb)?;
            let entry_size = size_of::<MemoryReservation>();
            let mut len = 0;
            loop {
                let entry = rsvmap
                    .get(len * entry_size..)
                    .and_then(|rest| rest.get(..entry_size))
                    .ok_or(Error::MalformedDtb)?;
                let entry = bytemuck::try_from_bytes::<MemoryReservation>(entry)?;
                if entry.addr == 0 && entry.size == 0 {
                    break;
                }
                len += 1;
            }
            bytemuck::try_cast_slice::<_, MemoryReservation>(&rsvmap[..entry_size * len])?
        };

        let fdt = Fdt {
            dtb,
            header,
            memory_reservations,
            tree,
            strs,
        };
        parser::check(&fdt)?;
        Ok(fdt)
    }

    /// Returns a pointer to the underlying device tree blob
    pub const fn as_ptr(&self) -> *const u8 {
        self.dtb.as_ptr()
    }

    /// Returns the total size of the device tree blob, in bytes
    pub fn total_size(&self) -> usize {
        self.header.total_size.get() as usize
    }

    /// Returns the string at the specified `offset` in the string table
    pub fn get_string(&self, offset: u32) -> Option<&'dtb str> {
        let s = self.strs.get(offset as usize..)?;
        let len = s.bytes().position(|x| x == 0)?;
        Some(&s[..len])
    }

    pub fn root(&self) -> Node<'_, 'dtb> {
        // `new` checked the structure block, which starts with the root.
        let mut parser = Parser::new(self.tree);
        assert!(parser.bump() == Ok(FDT_BEGIN_NODE));
        // The root has no parent to give it cell counts.
        parser.parse_node(self, CellCounts::DEFAULT).unwrap()
    }

    pub fn try_find_node(&self, path: &str) -> Result<Option<Node<'_, 'dtb>>> {
        self.root().try_find_node(path)
    }

    pub fn find_node(&self, path: &str) -> Option<Node<'_, 'dtb>> {
        self.root().find_node(path)
    }

    pub fn cpus(&self) -> impl Iterator<Item = Node<'_, 'dtb>> {
        self.find_node("/cpus")
            .into_iter()
            .flat_map(|node| node.children())
            .filter(|node| matches!(node.try_property_as("device_type"), Ok(Some("cpu"))))
    }

    pub fn try_property_as<'f, T: Parse<'f, 'dtb>>(&'f self, path: &str) -> Result<Option<T>>
    where
        'dtb: 'f,
    {
        let prop_name = path.rsplit('/').next().ok_or(Error::NotFound)?;
        let path_len = prop_name.as_ptr() as usize - path.as_ptr() as usize;
        let path = &path[..path_len];

        self.try_find_node(path)?
            .and_then(|node| node.try_property_as::<T>(prop_name).transpose())
            .transpose()
    }

    pub fn property_as<'f, T: Parse<'f, 'dtb>>(&'f self, path: &str) -> Option<T>
    where
        'dtb: 'f,
    {
        let prop_name = path.rsplit('/').next()?;
        let path_len = prop_name.as_ptr() as usize - path.as_ptr() as usize;
        let path = &path[..path_len];

        let node = self.find_node(path)?;
        node.property_as::<T>(prop_name)
    }
}

/// Memory Reservation Block Entry
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MemoryReservation {
    pub addr: u64_be,
    pub size: u64_be,
}

// SAFETY: MemoryReservation is #[repr(C)] and made only of u64_be, which is
// Pod, so it has no padding, and any bytes and all zeros are valid.
unsafe impl bytemuck::Zeroable for MemoryReservation {}
// SAFETY: As for Zeroable.
unsafe impl bytemuck::Pod for MemoryReservation {}

#[cfg(test)]
mod tests {
    use crate::prop::Reg;
    use crate::test_blob::{Blob, Builder, header};
    use crate::{Error, Fdt};

    /// A small tree laid out like QEMU's virt board.
    fn virt() -> Blob {
        let mut b = Builder::new();
        b.reserve(0x8000_0000, 0x20_0000);
        b.begin("")
            .cells("#address-cells", &[2])
            .cells("#size-cells", &[2])
            .string_prop("compatible", "riscv-virtio");
        b.begin("chosen")
            .string_prop("stdout-path", "/soc/serial@10000000")
            .end();
        b.begin("memory@80000000")
            .string_prop("device_type", "memory")
            .cells("reg", &[0, 0x8000_0000, 0, 0x4000_0000])
            .end();
        b.begin("cpus")
            .cells("#address-cells", &[1])
            .cells("#size-cells", &[0])
            .cells("timebase-frequency", &[10_000_000]);
        for hart in 0..2 {
            b.begin(&std::format!("cpu@{hart}"))
                .string_prop("device_type", "cpu")
                .cells("reg", &[hart])
                .end();
        }
        b.end();
        b.end();
        b.finish()
    }

    #[test]
    fn reads_a_tree() {
        let blob = virt();
        let fdt = blob.fdt();

        let rsv = fdt.memory_reservations;
        assert_eq!(rsv.len(), 1);
        assert_eq!(
            (rsv[0].addr.get(), rsv[0].size.get()),
            (0x8000_0000, 0x20_0000)
        );

        let memory = fdt.find_node("/memory@80000000").unwrap();
        let regs: std::vec::Vec<Reg> = memory.reg().unwrap().map(Result::unwrap).collect();
        assert_eq!(regs.len(), 1);
        assert_eq!((regs[0].addr, regs[0].size), (0x8000_0000, 0x4000_0000));

        let harts: std::vec::Vec<u32> = fdt
            .cpus()
            .map(|cpu| cpu.property("reg").unwrap().u32().unwrap())
            .collect();
        assert_eq!(harts, [0, 1]);

        assert_eq!(
            fdt.property_as::<&str>("/chosen/stdout-path"),
            Some("/soc/serial@10000000")
        );
        assert!(fdt.find_node("/soc").is_none());
    }

    /// A root with one property, `p = <1>`: its name offset is the fifth
    /// cell of the structure block.
    fn one_prop() -> Blob {
        let mut b = Builder::new();
        b.begin("").cells("p", &[1]).end();
        b.finish()
    }

    fn parse(blob: &Blob) -> Result<(), Error> {
        Fdt::new(blob.bytes()).map(|_| ())
    }

    #[test]
    fn rejects_short_buffer() {
        let blob = Blob::new(&virt().bytes()[..16]);
        assert_eq!(parse(&blob), Err(Error::InvalidSlice));
    }

    #[test]
    fn rejects_blocks_past_the_end() {
        let mut blob = virt();
        blob.set(header::STRUCT_SIZE, 0x10_0000);
        assert_eq!(parse(&blob), Err(Error::MalformedDtb));

        let mut blob = virt();
        blob.set(header::STRUCT_OFFSET, u32::MAX);
        assert_eq!(parse(&blob), Err(Error::MalformedDtb));
    }

    #[test]
    fn rejects_unterminated_reservations() {
        // Point the reservation map at the last 8 bytes: no whole entry,
        // and no terminating one.
        let mut blob = virt();
        let total_size = blob.get(header::TOTAL_SIZE);
        blob.set(header::RSVMAP_OFFSET, total_size - 8);
        assert_eq!(parse(&blob), Err(Error::MalformedDtb));
    }

    #[test]
    fn rejects_unsupported_versions() {
        // Version 16 has no structure block size.
        let mut b = Builder::new();
        b.begin("").end();
        b.version = 16;
        assert_eq!(parse(&b.finish()), Err(Error::UnsupportedVersion));

        // A version 18 that a version 17 reader can't read.
        b.version = 18;
        b.last_compatible_version = 18;
        assert_eq!(parse(&b.finish()), Err(Error::UnsupportedVersion));

        // A version 18 that a version 17 reader can.
        b.last_compatible_version = 17;
        assert_eq!(parse(&b.finish()), Ok(()));
    }

    #[test]
    fn rejects_bad_name_offset() {
        let mut blob = one_prop();
        let nameoff = blob.get(header::STRUCT_OFFSET) as usize + 4 * 4;
        assert_eq!(blob.get(nameoff), 0);
        blob.set(nameoff, 0x1000);
        assert_eq!(parse(&blob), Err(Error::MalformedDtb));
    }

    #[test]
    fn rejects_unbalanced_nodes() {
        // A node that never ends.
        let mut b = Builder::new();
        b.begin("").begin("open");
        assert_eq!(parse(&b.finish()), Err(Error::MalformedDtb));

        // A node ending twice.
        let mut b = Builder::new();
        b.begin("").end().end();
        assert_eq!(parse(&b.finish()), Err(Error::MalformedDtb));

        // A second root.
        let mut b = Builder::new();
        b.begin("").end().begin("").end();
        assert_eq!(parse(&b.finish()), Err(Error::MalformedDtb));
    }

    #[test]
    fn rejects_structure_without_end() {
        // Drop FDT_END, the structure block's last cell.
        let mut blob = virt();
        let size = blob.get(header::STRUCT_SIZE);
        blob.set(header::STRUCT_SIZE, size - 4);
        assert_eq!(parse(&blob), Err(Error::UnexpectedEndOfStream));
    }

    #[test]
    fn rejects_value_past_the_block() {
        // Make `p`'s length run past the structure block.
        let mut blob = one_prop();
        let len = blob.get(header::STRUCT_OFFSET) as usize + 3 * 4;
        assert_eq!(blob.get(len), 4);
        blob.set(len, 0x1000);
        assert_eq!(parse(&blob), Err(Error::UnexpectedEndOfStream));
    }

    /// The same blob, 4 bytes past an 8-byte boundary.
    #[test]
    fn rejects_misaligned_blob() {
        let blob = virt();
        let len = blob.bytes().len();
        let mut words = std::vec![0u64; len.div_ceil(8) + 1];
        let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut words);
        bytes[4..4 + len].copy_from_slice(blob.bytes());

        assert_eq!(
            Fdt::new(&bytes[4..4 + len]).map(|_| ()),
            Err(Error::Misaligned)
        );
        // SAFETY: The pointer is to a whole blob, readable for its size.
        let from_ptr = unsafe { Fdt::from_ptr(bytes[4..].as_ptr()) };
        assert_eq!(from_ptr.map(|_| ()), Err(Error::Misaligned));
    }
}
