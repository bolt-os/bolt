// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2023-2026 xvanc <xvanc@trpn.cc>

use crate::{Cell, CellCounts, Error, Node, Parse, PropParser, Result};
use core::{fmt, mem::size_of, ptr::NonNull};

/// Node Property
#[derive(Clone, Copy)]
pub struct Prop<'dtb> {
    pub name: &'dtb str,
    /// The property's bytes, in the blob. The pointer can reach the padding
    /// to the next cell too, for [`as_cell_slice`](Prop::as_cell_slice).
    pub(crate) data: NonNull<[u8]>,
}

// SAFETY: `data` is a read-only view of the blob, borrowed for 'dtb, so a
// Prop is as Send and Sync as a `&'dtb [u8]`.
unsafe impl Send for Prop<'_> {}
// SAFETY: As for Send.
unsafe impl Sync for Prop<'_> {}

impl fmt::Debug for Prop<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Prop({}, {} bytes)", self.name, self.len())
    }
}

impl<'f, 'dtb: 'f> Prop<'dtb> {
    pub(crate) fn parser(self, node: &Node<'f, 'dtb>) -> PropParser<'f, 'dtb> {
        PropParser::new(node, self.as_cell_slice())
    }

    pub fn parse<T>(
        self,
        node: &Node<'f, 'dtb>,
        mut parse: impl FnMut(&mut PropParser<'f, 'dtb>) -> Result<T>,
    ) -> Result<T> {
        let mut parser = PropParser::new(node, self.as_cell_slice());
        parse(&mut parser)
    }
}

impl<'dtb> Prop<'dtb> {
    pub fn len(self) -> usize {
        self.data.len()
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    pub fn as_slice(self) -> &'dtb [u8] {
        // SAFETY: `data` points into the blob, borrowed for 'dtb.
        unsafe { self.data.as_ref() }
    }

    pub fn as_cell_slice(self) -> &'dtb [Cell] {
        let ptr = NonNull::slice_from_raw_parts(self.data.cast::<Cell>(), self.len().div_ceil(4));
        // SAFETY: A property's bytes start on a cell and are padded to the
        // next one, and `data` was made from those cells, so it can reach
        // them all. A Cell is any 4 bytes.
        unsafe { ptr.as_ref() }
    }

    pub fn cell(self) -> Result<Cell> {
        if self.data.len() == 4 {
            Ok(*bytemuck::try_from_bytes::<Cell>(self.as_slice())?)
        } else {
            Err(Error::InvalidPropType)
        }
    }

    pub fn cells(self) -> Result<impl Iterator<Item = Cell> + 'dtb> {
        if self.data.len() % 4 == 0 {
            let cells = bytemuck::cast_slice::<_, Cell>(self.as_slice())
                .iter()
                .copied();
            Ok(cells)
        } else {
            Err(Error::InvalidPropType)
        }
    }

    pub fn u32(self) -> Result<u32> {
        self.cell().map(Cell::get)
    }

    pub fn u64(self) -> Result<u64> {
        // A property is aligned only to a cell, so the value is read as two.
        match (self.data.len(), self.as_cell_slice()) {
            (8, [hi, lo]) => Ok(((hi.get() as u64) << 32) | lo.get() as u64),
            _ => Err(Error::InvalidPropType),
        }
    }

    pub fn usize(self) -> Result<usize> {
        match size_of::<usize>() {
            4 => self.u32().map(|x| x as usize),
            8 => self.u64().map(|x| x as usize),
            _ => Err(Error::InvalidPropType),
        }
    }

    pub fn string(self) -> Result<&'dtb str> {
        Ok(core::str::from_utf8(self.as_slice())
            .map_err(|_| Error::InvalidPropType)?
            .trim_end_matches('\0'))
    }

    pub fn string_list(self) -> Result<impl Iterator<Item = &'dtb str>> {
        self.string().map(|s| s.split('\0'))
    }

    pub fn name_index(self, name: &str) -> Result<usize> {
        self.string_list()?
            .position(|n| n == name)
            .ok_or(Error::NotFound)
    }
}

/// `ranges` Property
///
/// The `ranges` property defines a mapping between the address space of a node and
/// the address space of the node's parent.
///
/// A node may contain multiple ranges, so this property should be parsed as `Vec<Range>`.
/// An empty property indicates a one-to-one mapping between parent and child addresses.
pub struct Range {
    /// Child Bus Address
    ///
    /// Physical address within the parent address space.
    ///
    /// The number of cells making up this value is determined by the `#address-cells`
    /// property of this node.
    pub child_addr: u64,
    /// Child Bus Address High Bits
    ///
    /// Certain nodes (PCI(e)) have an `#address-cells` value of 3. The high 32 bits of these
    /// addresses are stored here.
    pub child_addr_hi: u64,
    /// Parent Bus Address
    ///
    /// Physical address within the parent address space.
    ///
    /// The number of cells making up this value is determined by the `#address-cells`
    /// property of the node which defines the parent address space.
    pub parent_addr: u64,
    /// Range Size
    ///
    /// The size of of the range within the child address space.
    ///
    /// The number of cells making up this value is determined by the `#address-cells`
    /// property of this node.
    pub size: u64,
}

impl<'f, 'dtb: 'f> Parse<'f, 'dtb> for Range {
    fn parse(parser: &mut PropParser<'f, 'dtb>) -> Result<Self> {
        let CellCounts {
            address: child_addr_cells,
            size: size_cells,
        } = parser.node().cell_counts();
        let parent_addr_cells = parser.node().parent_cell_counts().address;

        if child_addr_cells > 3 || parent_addr_cells > 2 || size_cells > 2 {
            return Err(Error::InvalidPropType);
        }
        // An entry of no cells would never move the parser on.
        if child_addr_cells + parent_addr_cells + size_cells == 0 {
            return Err(Error::InvalidPropType);
        }

        let child_addr_hi = match child_addr_cells {
            3 => parser.parse::<u32>()? as u64,
            _ => 0,
        };
        let child_addr = parser.parse_value(child_addr_cells.min(2))?;
        let parent_addr = parser.parse_value(parent_addr_cells)?;
        let size = parser.parse_value(size_cells)?;

        Ok(Self {
            child_addr,
            child_addr_hi,
            parent_addr,
            size,
        })
    }
}

/// `reg` Property
#[derive(Debug)]
pub struct Reg {
    pub addr: u64,
    pub size: u64,
}

impl<'f, 'dtb: 'f> Parse<'f, 'dtb> for Reg {
    fn parse(parser: &mut PropParser<'f, 'dtb>) -> Result<Self> {
        let CellCounts {
            address: addr_cells,
            size: size_cells,
        } = parser.node().parent_cell_counts();

        // An entry of no cells would never move the parser on.
        if addr_cells > 2 || size_cells > 2 || addr_cells + size_cells == 0 {
            return Err(Error::InvalidPropType);
        }

        let addr = parser.parse_value(addr_cells)?;
        let size = parser.parse_value(size_cells)?;

        Ok(Reg { addr, size })
    }
}

#[cfg(test)]
mod tests {
    use super::Range;
    use crate::Error;
    use crate::test_blob::Builder;

    /// A property is aligned only to a cell: two 8-byte properties in a row
    /// sit 20 bytes apart, so one of them isn't 8-byte aligned.
    #[test]
    fn u64_at_any_cell() {
        let mut b = Builder::new();
        b.begin("")
            .cells("a", &[0x0123_4567, 0x89ab_cdef])
            .cells("b", &[0xfedc_ba98, 0x7654_3210])
            .end();
        let blob = b.finish();
        let fdt = blob.fdt();
        let root = fdt.root();

        let (a, b) = (root.property("a").unwrap(), root.property("b").unwrap());
        let misaligned = [a, b]
            .iter()
            .filter(|prop| prop.as_slice().as_ptr() as usize % 8 != 0)
            .count();
        assert_eq!(misaligned, 1);
        assert_eq!(a.u64(), Ok(0x0123_4567_89ab_cdef));
        assert_eq!(b.u64(), Ok(0xfedc_ba98_7654_3210));
    }

    /// `#address-cells` and `#size-cells` come from the immediate parent,
    /// never a grandparent: a parent without them gives the defaults, 2 and 1.
    #[test]
    fn reg_cells_from_parent_only() {
        let mut b = Builder::new();
        b.begin("")
            .cells("#address-cells", &[1])
            .cells("#size-cells", &[1]);
        b.begin("bus");
        b.begin("dev@0")
            .cells("reg", &[0x1, 0x2000_0000, 0x1000])
            .end();
        b.end();
        b.end();
        let blob = b.finish();
        let fdt = blob.fdt();

        let dev = fdt.find_node("/bus/dev@0").unwrap();
        let reg = dev.reg_by_index(0).unwrap();
        assert_eq!((reg.addr, reg.size), (0x1_2000_0000, 0x1000));
    }

    /// `ranges` maps the node's own address space, by its own cell counts,
    /// into its parent's, by the parent's.
    #[test]
    fn ranges_cells() {
        let mut b = Builder::new();
        b.begin("")
            .cells("#address-cells", &[2])
            .cells("#size-cells", &[2]);
        b.begin("soc")
            .cells("#address-cells", &[1])
            .cells("#size-cells", &[1])
            .cells("ranges", &[0x1000, 0x0, 0x8000_0000, 0x100])
            .end();
        b.end();
        let blob = b.finish();
        let fdt = blob.fdt();

        let soc = fdt.find_node("/soc").unwrap();
        let range = soc.property_as::<Range>("ranges").unwrap();
        assert_eq!(
            (range.child_addr, range.parent_addr, range.size),
            (0x1000, 0x8000_0000, 0x100)
        );
    }

    /// A count of 0 cells reads as 0, but an entry of no cells at all is an
    /// error: reading such entries would never move on.
    #[test]
    fn ranges_zero_cells() {
        let mut b = Builder::new();
        b.begin("").cells("#address-cells", &[1]);
        b.begin("bus")
            .cells("#address-cells", &[1])
            .cells("#size-cells", &[0])
            .cells("ranges", &[0x1000, 0x2000])
            .end();
        b.end();
        let blob = b.finish();
        let fdt = blob.fdt();

        let bus = fdt.find_node("/bus").unwrap();
        let range = bus.try_property_as::<Range>("ranges").unwrap().unwrap();
        assert_eq!(
            (range.child_addr, range.parent_addr, range.size),
            (0x1000, 0x2000, 0)
        );

        let mut b = Builder::new();
        b.begin("")
            .cells("#address-cells", &[0])
            .cells("#size-cells", &[0]);
        b.begin("nothing")
            .cells("#address-cells", &[0])
            .cells("#size-cells", &[0])
            .cells("ranges", &[0x1000])
            .end();
        b.end();
        let blob = b.finish();
        let fdt = blob.fdt();
        let nothing = fdt.find_node("/nothing").unwrap();
        assert_eq!(
            nothing.try_property_as::<Range>("ranges").map(|_| ()),
            Err(Error::InvalidPropType)
        );
    }

    /// A `reg` that stops partway into an entry is an error, not a shorter
    /// list.
    #[test]
    fn reg_truncated() {
        let mut b = Builder::new();
        b.begin("")
            .cells("#address-cells", &[2])
            .cells("#size-cells", &[2]);
        b.begin("dev").cells("reg", &[0x0, 0x1000_0000, 0x0]).end();
        b.end();
        let blob = b.finish();
        let fdt = blob.fdt();

        let dev = fdt.find_node("/dev").unwrap();
        assert_eq!(dev.reg().map(|_| ()), Err(Error::InvalidPropType));
    }

    /// With no address or size cells, a `reg` entry takes no cells: reading
    /// entries would yield the same one forever.
    #[test]
    fn reg_zero_cells() {
        let mut b = Builder::new();
        b.begin("")
            .cells("#address-cells", &[0])
            .cells("#size-cells", &[0]);
        b.begin("dev").cells("reg", &[0x1]).end();
        b.end();
        let blob = b.finish();
        let fdt = blob.fdt();

        let dev = fdt.find_node("/dev").unwrap();
        assert_eq!(dev.reg().map(|_| ()), Err(Error::InvalidPropType));
    }
}
