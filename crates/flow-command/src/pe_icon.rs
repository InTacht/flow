//! Pure-Rust PE32 and PE32+ icon resources.
//!
//! [`embed_ico_in_pe`] writes an `.ico` into an executable as `RT_ICON`
//! (type 3, ids `1..=N`) and `RT_GROUP_ICON` (type 14, id 1, language 0).
//! The same bytes are produced on every host. Existing resources other than
//! icons, including `RT_MANIFEST` (24) and `RT_VERSION` (16), stay in the
//! new `.rsrc` section. A truncated or corrupt executable or icon is an
//! error.

use std::cmp::Ordering;

use anyhow::{Context as _, bail, ensure};

/// `ceiling: 8192 resources in one image, revisit: a legitimate executable with more.`
const MAX_RESOURCES: usize = 8192;
/// `ceiling: 4096 entries in one resource directory, revisit: a directory with more.`
const MAX_DIR_ENTRIES: usize = 4096;
/// `ceiling: 64 MiB for one resource or icon image, revisit: a larger real resource.`
const MAX_RESOURCE_BYTES: usize = 64 * 1024 * 1024;

const DOS_MAGIC: u16 = 0x5A4D;
const PE32_MAGIC: u16 = 0x10B;
const PE32_PLUS_MAGIC: u16 = 0x20B;
const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;
const ICON_GROUP_ID: u32 = 1;
/// `LANG_NEUTRAL`: the language the loader falls back to, and the one the
/// old Windows resource update wrote.
const ICON_LANG: u32 = 0;
const RESOURCE_DIRECTORY: usize = 2;
const SECURITY_DIRECTORY: usize = 4;
const SCN_INITIALIZED: u32 = 0x0000_0040;
const SCN_MEM_READ: u32 = 0x4000_0000;

/// Writes `ico` into `pe` and returns the executable.
///
/// `pe` must be PE32 (`0x10B`) or PE32+ (`0x20B`). Icon frames become
/// `RT_ICON` resources in directory order. The group is `RT_GROUP_ICON` id
/// 1. The PE checksum is recomputed. The input slices are left unchanged.
pub(crate) fn embed_ico_in_pe(pe: &[u8], ico: &[u8]) -> anyhow::Result<Vec<u8>> {
    let frames = parse_ico(ico)?;
    let mut image = parse_pe(pe)?;
    let mut leaves = image.existing_leaves()?;
    leaves.retain(|leaf| !is_icon_type(&leaf.type_id));
    for (index, frame) in frames.iter().enumerate() {
        leaves.push(ResourceLeaf {
            type_id: Ident::Id(RT_ICON),
            name_id: Ident::Id(u32::try_from(index + 1).expect("icon index fits")),
            lang_id: Ident::Id(ICON_LANG),
            data: frame.bytes.clone(),
            code_page: 0,
            reserved: 0,
        });
    }
    leaves.push(ResourceLeaf {
        type_id: Ident::Id(RT_GROUP_ICON),
        name_id: Ident::Id(ICON_GROUP_ID),
        lang_id: Ident::Id(ICON_LANG),
        data: group_icon(&frames),
        code_page: 0,
        reserved: 0,
    });
    ensure!(
        leaves.len() <= MAX_RESOURCES,
        "PE resource tree has more than {MAX_RESOURCES} entries"
    );
    let built = build_section(&tree_from(leaves)?)?;
    let va = image.choose_rsrc_va(built.bytes.len())?;
    let bytes = relocate_data(&built, va)?;
    image.ensure_header_room(image.section_count_with_rsrc())?;
    image.commit_rsrc(va, &bytes)?;
    image.finish()?;
    Ok(image.file)
}

#[derive(Clone, PartialEq, Eq)]
enum Ident {
    Name(Vec<u16>),
    Id(u32),
}

struct IconFrame {
    width: u8,
    height: u8,
    color_count: u8,
    reserved: u8,
    planes: u16,
    bit_count: u16,
    bytes: Vec<u8>,
}

struct ResourceLeaf {
    type_id: Ident,
    name_id: Ident,
    lang_id: Ident,
    data: Vec<u8>,
    code_page: u32,
    reserved: u32,
}

struct LeafBody {
    data: Vec<u8>,
    code_page: u32,
    reserved: u32,
}

struct Dir {
    entries: Vec<(Ident, Node)>,
}

enum Node {
    Dir(Dir),
    Leaf(LeafBody),
}

struct Built {
    bytes: Vec<u8>,
    /// File offsets of each data entry's `OffsetToData` field. The field
    /// holds a section-relative offset until [`relocate_data`].
    data_offsets: Vec<usize>,
}

struct Section {
    header: [u8; 40],
    virtual_size: u32,
    virtual_address: u32,
    size_of_raw_data: u32,
    pointer_to_raw_data: u32,
}

#[derive(Clone, Copy)]
struct Security {
    offset: u32,
    size: u32,
}

struct PeInfo {
    file: Vec<u8>,
    optional_offset: usize,
    section_alignment: u32,
    file_alignment: u32,
    size_of_headers: u32,
    sections_off: usize,
    sections: Vec<Section>,
    data_dir_off: usize,
    checksum_off: usize,
    security: Option<Security>,
    old_rsrc_raw: u32,
}

fn is_icon_type(id: &Ident) -> bool {
    matches!(id, Ident::Id(RT_ICON) | Ident::Id(RT_GROUP_ICON))
}

fn is_rsrc_name(header: &[u8; 40]) -> bool {
    header.starts_with(b".rsrc") && header[5..8].iter().all(|byte| *byte == 0)
}

fn section_label(header: &[u8; 40]) -> String {
    let end = header.iter().position(|byte| *byte == 0).unwrap_or(8);
    String::from_utf8_lossy(&header[..end]).into_owned()
}

fn parse_ico(ico: &[u8]) -> anyhow::Result<Vec<IconFrame>> {
    ensure!(
        ico.len() >= 6,
        "truncated ICO: need a 6 byte header, have {} bytes",
        ico.len()
    );
    let reserved = read_u16(ico, 0, "ICO")?;
    let kind = read_u16(ico, 2, "ICO")?;
    let count = read_u16(ico, 4, "ICO")?;
    ensure!(
        reserved == 0,
        "ICO reserved field must be 0, found {reserved}"
    );
    ensure!(kind == 1, "ICO type {kind} is not an icon");
    ensure!(count > 0, "ICO file contains no images");
    let directory = 6usize
        .checked_add(usize::from(count) * 16)
        .context("ICO directory size overflows")?;
    ensure!(
        ico.len() >= directory,
        "truncated ICO: directory claims {count} images but the file has {} bytes",
        ico.len()
    );
    let mut frames = Vec::with_capacity(usize::from(count));
    for index in 0..usize::from(count) {
        let entry = 6 + index * 16;
        let width = ico[entry];
        let height = ico[entry + 1];
        let color_count = ico[entry + 2];
        let reserved = ico[entry + 3];
        let planes = read_u16(ico, entry + 4, "ICO")?;
        let bit_count = read_u16(ico, entry + 6, "ICO")?;
        let nbytes = read_u32(ico, entry + 8, "ICO")?;
        let offset = read_u32(ico, entry + 12, "ICO")?;
        ensure!(nbytes > 0, "ICO image {} is empty", index + 1);
        ensure!(
            nbytes as usize <= MAX_RESOURCE_BYTES,
            "ICO image {} is larger than 64 MiB",
            index + 1
        );
        let start = usize::try_from(offset).context("ICO image offset overflows")?;
        let end = start
            .checked_add(nbytes as usize)
            .context("ICO image size overflows")?;
        ensure!(
            end <= ico.len(),
            "ICO image {} extends outside the file (offset {offset}, {nbytes} bytes, file is {} bytes)",
            index + 1,
            ico.len()
        );
        frames.push(IconFrame {
            width,
            height,
            color_count,
            reserved,
            planes,
            bit_count,
            bytes: ico[start..end].to_vec(),
        });
    }
    Ok(frames)
}

fn group_icon(frames: &[IconFrame]) -> Vec<u8> {
    let mut group = Vec::with_capacity(6 + 14 * frames.len());
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    let count = u16::try_from(frames.len()).expect("icon count fits in u16");
    group.extend_from_slice(&count.to_le_bytes());
    for (index, frame) in frames.iter().enumerate() {
        group.extend_from_slice(&[frame.width, frame.height, frame.color_count, frame.reserved]);
        group.extend_from_slice(&frame.planes.to_le_bytes());
        group.extend_from_slice(&frame.bit_count.to_le_bytes());
        let nbytes = u32::try_from(frame.bytes.len()).expect("icon size fits in u32");
        group.extend_from_slice(&nbytes.to_le_bytes());
        let id = u16::try_from(index + 1).expect("icon id fits in u16");
        group.extend_from_slice(&id.to_le_bytes());
    }
    group
}

fn parse_pe(pe: &[u8]) -> anyhow::Result<PeInfo> {
    ensure!(
        pe.len() >= 0x40,
        "truncated PE: DOS header needs 64 bytes, have {}",
        pe.len()
    );
    let magic = read_u16(pe, 0, "PE")?;
    ensure!(
        magic == DOS_MAGIC,
        "PE file does not start with MZ (found {magic:#06x})"
    );
    let lfanew = read_u32(pe, 0x3C, "PE")?;
    ensure!(
        lfanew >= 0x40,
        "PE e_lfanew {lfanew:#x} does not point past the DOS header"
    );
    let pe_offset = usize::try_from(lfanew).context("PE e_lfanew overflows")?;
    ensure!(
        pe.get(pe_offset..pe_offset + 4) == Some(b"PE\0\0".as_slice()),
        "PE signature is missing at e_lfanew {lfanew:#x}"
    );
    let coff = pe_offset + 4;
    ensure!(
        pe.len() >= coff + 20,
        "truncated PE: COFF header at {coff:#x} does not fit in {} bytes",
        pe.len()
    );
    let section_count = usize::from(read_u16(pe, coff + 2, "PE")?);
    let optional_size = usize::from(read_u16(pe, coff + 16, "PE")?);
    let optional_offset = coff + 20;
    ensure!(
        pe.len() >= optional_offset + optional_size,
        "truncated PE: optional header ({optional_size} bytes) does not fit"
    );
    let optional_magic = read_u16(pe, optional_offset, "PE")?;
    let data_directories_at = match optional_magic {
        PE32_MAGIC => 96,
        PE32_PLUS_MAGIC => 112,
        other => bail!("PE optional header magic {other:#06x} is not PE32 or PE32+"),
    };
    ensure!(
        optional_size >= data_directories_at,
        "truncated PE: optional header has no data directories"
    );
    let number_of_rva = read_u32(pe, optional_offset + data_directories_at - 4, "PE")?;
    let directories_bytes = usize::try_from(number_of_rva)
        .ok()
        .and_then(|count| count.checked_mul(8))
        .context("PE data directory size overflows")?;
    ensure!(
        optional_size >= data_directories_at + directories_bytes,
        "truncated PE: optional header claims {number_of_rva} data directories"
    );
    ensure!(
        number_of_rva > u32::try_from(RESOURCE_DIRECTORY).expect("index fits"),
        "PE optional header has no resource data directory"
    );
    let section_alignment = read_u32(pe, optional_offset + 32, "PE")?;
    let file_alignment = read_u32(pe, optional_offset + 36, "PE")?;
    ensure!(
        section_alignment.is_power_of_two() && section_alignment > 0,
        "PE SectionAlignment {section_alignment:#x} is not a non-zero power of two"
    );
    ensure!(
        file_alignment.is_power_of_two() && file_alignment > 0,
        "PE FileAlignment {file_alignment:#x} is not a non-zero power of two"
    );
    let size_of_headers = read_u32(pe, optional_offset + 60, "PE")?;
    let headers = usize::try_from(size_of_headers).context("PE SizeOfHeaders overflows")?;
    ensure!(
        headers <= pe.len(),
        "truncated PE: SizeOfHeaders is {size_of_headers:#x} but the file has {} bytes",
        pe.len()
    );
    let sections_off = optional_offset + optional_size;
    let table_end = sections_off
        .checked_add(
            section_count
                .checked_mul(40)
                .context("PE section table overflows")?,
        )
        .context("PE section table overflows")?;
    ensure!(
        table_end <= headers,
        "truncated PE: section table does not fit in SizeOfHeaders {size_of_headers:#x}"
    );
    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let off = sections_off + index * 40;
        let mut header = [0u8; 40];
        header.copy_from_slice(&pe[off..off + 40]);
        let virtual_size = u32::from_le_bytes(header[8..12].try_into().expect("4 bytes"));
        let virtual_address = u32::from_le_bytes(header[12..16].try_into().expect("4 bytes"));
        let size_of_raw_data = u32::from_le_bytes(header[16..20].try_into().expect("4 bytes"));
        let pointer_to_raw_data = u32::from_le_bytes(header[20..24].try_into().expect("4 bytes"));
        if pointer_to_raw_data != 0 || size_of_raw_data != 0 {
            let start =
                usize::try_from(pointer_to_raw_data).context("section raw pointer overflows")?;
            let len = usize::try_from(size_of_raw_data).context("section raw size overflows")?;
            let end = start
                .checked_add(len)
                .context("section raw range overflows")?;
            ensure!(
                end <= pe.len(),
                "truncated PE: section {} extends outside the file",
                section_label(&header)
            );
            ensure!(
                pointer_to_raw_data >= size_of_headers,
                "PE section {} raw data overlaps the headers",
                section_label(&header)
            );
        }
        sections.push(Section {
            header,
            virtual_size,
            virtual_address,
            size_of_raw_data,
            pointer_to_raw_data,
        });
    }
    ensure!(
        sections.iter().filter(|s| is_rsrc_name(&s.header)).count() <= 1,
        "PE file has more than one .rsrc section"
    );
    for (left_i, left) in sections.iter().enumerate() {
        if left.pointer_to_raw_data == 0 || left.size_of_raw_data == 0 {
            continue;
        }
        let left_end = left.pointer_to_raw_data + left.size_of_raw_data;
        for right in sections.iter().skip(left_i + 1) {
            if right.pointer_to_raw_data == 0 || right.size_of_raw_data == 0 {
                continue;
            }
            let right_end = right.pointer_to_raw_data + right.size_of_raw_data;
            let overlap =
                left.pointer_to_raw_data < right_end && right.pointer_to_raw_data < left_end;
            ensure!(
                !overlap,
                "PE sections {} and {} overlap",
                section_label(&left.header),
                section_label(&right.header)
            );
        }
    }
    let data_dir_off = optional_offset + data_directories_at;
    let security = if usize::try_from(number_of_rva).expect("count fits") > SECURITY_DIRECTORY {
        let off = data_dir_off + SECURITY_DIRECTORY * 8;
        let offset = read_u32(pe, off, "PE")?;
        let size = read_u32(pe, off + 4, "PE")?;
        if offset != 0 || size != 0 {
            let start = usize::try_from(offset).context("certificate table offset overflows")?;
            let len = usize::try_from(size).context("certificate table size overflows")?;
            let end = start
                .checked_add(len)
                .context("certificate table overflows")?;
            ensure!(
                end <= pe.len(),
                "truncated PE: certificate table extends outside the file"
            );
        }
        Some(Security { offset, size })
    } else {
        None
    };
    let old_rsrc_raw = sections
        .iter()
        .find(|section| is_rsrc_name(&section.header))
        .map(|section| section.size_of_raw_data)
        .unwrap_or(0);
    Ok(PeInfo {
        file: pe.to_vec(),
        optional_offset,
        section_alignment,
        file_alignment,
        size_of_headers,
        sections_off,
        sections,
        data_dir_off,
        checksum_off: optional_offset + 64,
        security,
        old_rsrc_raw,
    })
}

impl PeInfo {
    fn rsrc_index(&self) -> Option<usize> {
        self.sections
            .iter()
            .position(|section| is_rsrc_name(&section.header))
    }

    fn section_count_with_rsrc(&self) -> usize {
        if self.rsrc_index().is_some() {
            self.sections.len()
        } else {
            self.sections.len() + 1
        }
    }

    fn existing_leaves(&self) -> anyhow::Result<Vec<ResourceLeaf>> {
        let rva = read_u32(&self.file, self.data_dir_off + RESOURCE_DIRECTORY * 8, "PE")?;
        let size = read_u32(
            &self.file,
            self.data_dir_off + RESOURCE_DIRECTORY * 8 + 4,
            "PE",
        )?;
        if rva == 0 && size == 0 {
            return Ok(Vec::new());
        }
        ensure!(rva != 0, "PE resource directory has a size but no RVA");
        let blob = self.resource_blob(rva)?;
        let mut leaves = Vec::new();
        self.walk_directory(&blob, 0, 0, &mut Vec::new(), &mut leaves)?;
        ensure!(
            leaves.len() <= MAX_RESOURCES,
            "PE resource tree has more than {MAX_RESOURCES} entries"
        );
        Ok(leaves)
    }

    fn resource_blob(&self, rva: u32) -> anyhow::Result<Vec<u8>> {
        let section = self
            .sections
            .iter()
            .find(|section| {
                rva >= section.virtual_address
                    && u64::from(rva)
                        < u64::from(section.virtual_address)
                            + u64::from(section.virtual_size.max(section.size_of_raw_data))
            })
            .context(format!("PE resource RVA {rva:#x} is not in any section"))?;
        let delta = rva - section.virtual_address;
        ensure!(
            delta < section.size_of_raw_data,
            "PE resource RVA {rva:#x} is in the zero-filled tail of {}",
            section_label(&section.header)
        );
        let start = usize::try_from(section.pointer_to_raw_data + delta)
            .context("PE resource offset overflows")?;
        let available = usize::try_from(section.size_of_raw_data - delta)
            .context("PE resource size overflows")?;
        ensure!(
            start + available <= self.file.len(),
            "truncated PE: resource section extends outside the file"
        );
        Ok(self.file[start..start + available].to_vec())
    }

    fn walk_directory(
        &self,
        blob: &[u8],
        offset: usize,
        depth: usize,
        path: &mut Vec<Ident>,
        leaves: &mut Vec<ResourceLeaf>,
    ) -> anyhow::Result<()> {
        ensure!(
            blob.len()
                >= offset
                    .checked_add(16)
                    .context("resource directory offset overflows")?,
            "truncated PE: resource directory at {offset:#x} does not fit"
        );
        let named = usize::from(read_u16(blob, offset + 12, "PE resource")?);
        let ids = usize::from(read_u16(blob, offset + 14, "PE resource")?);
        let count = named + ids;
        ensure!(
            count <= MAX_DIR_ENTRIES,
            "PE resource directory has more than {MAX_DIR_ENTRIES} entries"
        );
        let entries = offset
            .checked_add(16)
            .and_then(|start| start.checked_add(count * 8))
            .context("resource directory size overflows")?;
        ensure!(
            entries <= blob.len(),
            "truncated PE: resource directory at {offset:#x} claims {count} entries"
        );
        for index in 0..count {
            let entry = offset + 16 + index * 8;
            let name_field = read_u32(blob, entry, "PE resource")?;
            let offset_field = read_u32(blob, entry + 4, "PE resource")?;
            let ident = self.resource_ident(blob, name_field)?;
            let child = (offset_field & 0x8000_0000) != 0;
            let child_off =
                usize::try_from(offset_field & 0x7FFF_FFFF).context("resource offset overflows")?;
            if depth < 2 {
                ensure!(
                    child,
                    "PE resource tree is missing a directory level under {}",
                    ident_label(&ident)
                );
                path.push(ident);
                self.walk_directory(blob, child_off, depth + 1, path, leaves)?;
                path.pop();
            } else {
                ensure!(
                    !child,
                    "PE resource tree is deeper than type, name, and language"
                );
                ensure!(
                    blob.len() >= child_off.checked_add(16).context("data entry overflows")?,
                    "truncated PE: resource data entry at {child_off:#x} does not fit"
                );
                let data_rva = read_u32(blob, child_off, "PE resource")?;
                let data_size = read_u32(blob, child_off + 4, "PE resource")?;
                let code_page = read_u32(blob, child_off + 8, "PE resource")?;
                let reserved = read_u32(blob, child_off + 12, "PE resource")?;
                let data = self.read_rva(data_rva, data_size)?;
                ensure!(
                    path.len() == 2,
                    "PE resource tree is missing a type or name"
                );
                leaves.push(ResourceLeaf {
                    type_id: path[0].clone(),
                    name_id: path[1].clone(),
                    lang_id: ident,
                    data,
                    code_page,
                    reserved,
                });
            }
        }
        Ok(())
    }

    fn resource_ident(&self, blob: &[u8], name_field: u32) -> anyhow::Result<Ident> {
        if name_field & 0x8000_0000 == 0 {
            return Ok(Ident::Id(name_field));
        }
        let off =
            usize::try_from(name_field & 0x7FFF_FFFF).context("resource name offset overflows")?;
        ensure!(
            blob.len() >= off.checked_add(2).context("resource name overflows")?,
            "truncated PE: resource name at {off:#x} does not fit"
        );
        let units = usize::from(read_u16(blob, off, "PE resource")?);
        let bytes = units
            .checked_mul(2)
            .context("resource name length overflows")?;
        let end = off
            .checked_add(2)
            .and_then(|start| start.checked_add(bytes))
            .context("resource name overflows")?;
        ensure!(
            end <= blob.len(),
            "truncated PE: resource name at {off:#x} claims {units} UTF-16 units"
        );
        let mut name = Vec::with_capacity(units);
        for index in 0..units {
            name.push(read_u16(blob, off + 2 + index * 2, "PE resource")?);
        }
        Ok(Ident::Name(name))
    }

    fn read_rva(&self, rva: u32, size: u32) -> anyhow::Result<Vec<u8>> {
        let len = usize::try_from(size).context("resource size overflows")?;
        ensure!(
            len <= MAX_RESOURCE_BYTES,
            "PE resource at RVA {rva:#x} is larger than 64 MiB"
        );
        if len == 0 {
            return Ok(Vec::new());
        }
        let section = self
            .sections
            .iter()
            .find(|section| {
                rva >= section.virtual_address
                    && u64::from(rva) + u64::from(size)
                        <= u64::from(section.virtual_address) + u64::from(section.size_of_raw_data)
            })
            .with_context(|| format!("PE resource RVA {rva:#x} is not in any section"))?;
        let start = usize::try_from(section.pointer_to_raw_data + (rva - section.virtual_address))
            .context("resource file offset overflows")?;
        let end = start.checked_add(len).context("resource size overflows")?;
        ensure!(
            end <= self.file.len(),
            "truncated PE: resource at RVA {rva:#x} extends outside the file"
        );
        Ok(self.file[start..end].to_vec())
    }

    fn choose_rsrc_va(&self, virtual_size: usize) -> anyhow::Result<u32> {
        let vsize = u32_size(virtual_size as u64, "resource section")?;
        if let Some(index) = self.rsrc_index() {
            let va = self.sections[index].virtual_address;
            if self.va_fits(index, va, vsize)? {
                return Ok(va);
            }
        }
        self.va_at_end(self.rsrc_index())
    }

    fn va_fits(&self, index: usize, va: u32, virtual_size: u32) -> anyhow::Result<bool> {
        let end = align_up(
            u64::from(va) + u64::from(virtual_size),
            u64::from(self.section_alignment),
        )?;
        for (other_i, other) in self.sections.iter().enumerate() {
            if other_i == index {
                continue;
            }
            let other_end = align_up(
                u64::from(other.virtual_address) + u64::from(other.virtual_size),
                u64::from(self.section_alignment),
            )?;
            let overlaps = u64::from(va) < other_end && u64::from(other.virtual_address) < end;
            if overlaps {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn va_at_end(&self, skip: Option<usize>) -> anyhow::Result<u32> {
        let align = u64::from(self.section_alignment);
        let mut max_end = align;
        for (index, section) in self.sections.iter().enumerate() {
            if Some(index) == skip {
                continue;
            }
            let end = align_up(
                u64::from(section.virtual_address) + u64::from(section.virtual_size),
                align,
            )?;
            max_end = max_end.max(end);
        }
        u32_size(align_up(max_end, align)?, "section virtual address")
    }

    fn ensure_header_room(&mut self, count: usize) -> anyhow::Result<()> {
        let need = self
            .sections_off
            .checked_add(count.checked_mul(40).context("section table overflows")?)
            .context("section table overflows")?;
        if need <= self.size_of_headers as usize {
            return Ok(());
        }
        let new_headers = u32_size(
            align_up(need as u64, u64::from(self.file_alignment))?,
            "SizeOfHeaders",
        )?;
        if let Some(va) = self
            .sections
            .iter()
            .map(|section| section.virtual_address)
            .filter(|va| *va != 0)
            .min()
        {
            ensure!(
                new_headers <= va,
                "PE headers would overlap section virtual address {va:#x}"
            );
        }
        let delta = new_headers - self.size_of_headers;
        splice_zeros(
            &mut self.file,
            self.size_of_headers as usize,
            delta as usize,
        )?;
        shift_raw_after(
            &mut self.sections,
            &mut self.security,
            self.size_of_headers,
            delta,
        )?;
        self.size_of_headers = new_headers;
        Ok(())
    }

    fn commit_rsrc(&mut self, va: u32, content: &[u8]) -> anyhow::Result<()> {
        let virtual_size = u32_size(content.len() as u64, "resource section")?;
        let raw_size = u32_size(
            align_up(content.len() as u64, u64::from(self.file_alignment))?,
            "resource raw size",
        )?;
        let mut raw = vec![0u8; raw_size as usize];
        raw[..content.len()].copy_from_slice(content);
        if let Some(index) = self.rsrc_index() {
            let old_ptr = self.sections[index].pointer_to_raw_data;
            let old_raw = self.sections[index].size_of_raw_data;
            ensure!(old_ptr != 0, "PE .rsrc section has no raw data");
            if raw_size > old_raw {
                let delta = raw_size - old_raw;
                let at = old_ptr
                    .checked_add(old_raw)
                    .context(".rsrc raw range overflows")?;
                splice_zeros(&mut self.file, at as usize, delta as usize)?;
                shift_raw_after(&mut self.sections, &mut self.security, at, delta)?;
            }
            let ptr = self.sections[index].pointer_to_raw_data;
            write_at(&mut self.file, ptr as usize, &raw)?;
            if raw_size < old_raw {
                let slack = (ptr + raw_size) as usize;
                let slack_end = (ptr + old_raw) as usize;
                self.file[slack..slack_end].fill(0);
            }
            self.sections[index].virtual_size = virtual_size;
            self.sections[index].virtual_address = va;
            self.sections[index].size_of_raw_data = raw_size;
        } else {
            let at = self.raw_end();
            let ptr = u32_size(
                align_up(u64::from(at), u64::from(self.file_alignment))?,
                ".rsrc raw pointer",
            )?;
            let gap = ptr - at;
            let insert = gap
                .checked_add(raw_size)
                .context(".rsrc raw size overflows")?;
            splice_zeros(&mut self.file, at as usize, insert as usize)?;
            shift_raw_after(&mut self.sections, &mut self.security, at, insert)?;
            write_at(&mut self.file, ptr as usize, &raw)?;
            self.sections
                .push(new_rsrc_section(va, virtual_size, raw_size, ptr));
        }
        Ok(())
    }

    fn raw_end(&self) -> u32 {
        let mut end = self.size_of_headers;
        for section in &self.sections {
            if section.pointer_to_raw_data != 0 {
                end = end.max(
                    section
                        .pointer_to_raw_data
                        .saturating_add(section.size_of_raw_data),
                );
            }
        }
        end
    }

    fn finish(&mut self) -> anyhow::Result<()> {
        let table_end = self.sections_off + self.sections.len() * 40;
        ensure!(
            table_end <= self.size_of_headers as usize,
            "PE section table does not fit in SizeOfHeaders"
        );
        for (index, section) in self.sections.iter().enumerate() {
            let off = self.sections_off + index * 40;
            self.file[off..off + 40].copy_from_slice(&section.header);
            write_u32(&mut self.file, off + 8, section.virtual_size);
            write_u32(&mut self.file, off + 12, section.virtual_address);
            write_u32(&mut self.file, off + 16, section.size_of_raw_data);
            write_u32(&mut self.file, off + 20, section.pointer_to_raw_data);
        }
        let count = u16::try_from(self.sections.len()).context("too many PE sections")?;
        // COFF starts 20 bytes before the optional header. NumberOfSections is 2 bytes in.
        write_u16(&mut self.file, self.optional_offset - 18, count);
        let size_of_image = self.va_at_end(None)?;
        write_u32(&mut self.file, self.optional_offset + 56, size_of_image);
        write_u32(
            &mut self.file,
            self.optional_offset + 60,
            self.size_of_headers,
        );
        let rsrc = self
            .sections
            .iter()
            .find(|section| is_rsrc_name(&section.header))
            .context("missing .rsrc section")?;
        let dir = self.data_dir_off + RESOURCE_DIRECTORY * 8;
        write_u32(&mut self.file, dir, rsrc.virtual_address);
        write_u32(&mut self.file, dir + 4, rsrc.virtual_size);
        if let Some(security) = self.security {
            let off = self.data_dir_off + SECURITY_DIRECTORY * 8;
            write_u32(&mut self.file, off, security.offset);
            write_u32(&mut self.file, off + 4, security.size);
        }
        let initialized = read_u32(&self.file, self.optional_offset + 8, "PE")?;
        let delta = i64::from(rsrc.size_of_raw_data) - i64::from(self.old_rsrc_raw);
        let updated = i64::from(initialized)
            .checked_add(delta)
            .context("SizeOfInitializedData overflows")?;
        ensure!(updated >= 0, "SizeOfInitializedData would become negative");
        write_u32(
            &mut self.file,
            self.optional_offset + 8,
            u32_size(updated as u64, "SizeOfInitializedData")?,
        );
        write_u32(&mut self.file, self.checksum_off, 0);
        let checksum = pe_checksum(&self.file, self.checksum_off);
        write_u32(&mut self.file, self.checksum_off, checksum);
        Ok(())
    }
}

fn new_rsrc_section(va: u32, virtual_size: u32, raw_size: u32, ptr: u32) -> Section {
    let mut header = [0u8; 40];
    header[..5].copy_from_slice(b".rsrc");
    header[36..40].copy_from_slice(&(SCN_INITIALIZED | SCN_MEM_READ).to_le_bytes());
    Section {
        header,
        virtual_size,
        virtual_address: va,
        size_of_raw_data: raw_size,
        pointer_to_raw_data: ptr,
    }
}

fn shift_raw_after(
    sections: &mut [Section],
    security: &mut Option<Security>,
    at: u32,
    delta: u32,
) -> anyhow::Result<()> {
    if delta == 0 {
        return Ok(());
    }
    for section in sections.iter_mut() {
        if section.pointer_to_raw_data != 0 && section.pointer_to_raw_data >= at {
            section.pointer_to_raw_data = section
                .pointer_to_raw_data
                .checked_add(delta)
                .context("section raw pointer overflows")?;
        }
    }
    if let Some(table) = security
        && table.offset != 0
        && table.offset >= at
    {
        table.offset = table
            .offset
            .checked_add(delta)
            .context("certificate table offset overflows")?;
    }
    Ok(())
}

fn splice_zeros(file: &mut Vec<u8>, at: usize, len: usize) -> anyhow::Result<()> {
    if len == 0 {
        return Ok(());
    }
    ensure!(
        at <= file.len(),
        "cannot insert PE bytes past the end of the file"
    );
    file.splice(at..at, std::iter::repeat_n(0, len));
    Ok(())
}

fn write_at(file: &mut [u8], off: usize, data: &[u8]) -> anyhow::Result<()> {
    let end = off.checked_add(data.len()).context("PE write overflows")?;
    let slot = file
        .get_mut(off..end)
        .with_context(|| format!("PE write of {} bytes at {off:#x} does not fit", data.len()))?;
    slot.copy_from_slice(data);
    Ok(())
}

fn tree_from(leaves: Vec<ResourceLeaf>) -> anyhow::Result<Dir> {
    let mut root = Dir {
        entries: Vec::new(),
    };
    for leaf in leaves {
        insert(
            &mut root,
            &[leaf.type_id, leaf.name_id, leaf.lang_id],
            LeafBody {
                data: leaf.data,
                code_page: leaf.code_page,
                reserved: leaf.reserved,
            },
        )?;
    }
    Ok(root)
}

fn insert(dir: &mut Dir, path: &[Ident], body: LeafBody) -> anyhow::Result<()> {
    let (first, rest) = path
        .split_first()
        .context("internal error: empty resource path")?;
    if rest.is_empty() {
        match dir.entries.binary_search_by(|(id, _)| ident_cmp(id, first)) {
            Ok(index) => bail!(
                "duplicate PE resource {}",
                ident_label(&dir.entries[index].0)
            ),
            Err(index) => dir.entries.insert(index, (first.clone(), Node::Leaf(body))),
        }
        return Ok(());
    }
    match dir.entries.binary_search_by(|(id, _)| ident_cmp(id, first)) {
        Ok(index) => match &mut dir.entries[index].1 {
            Node::Dir(sub) => insert(sub, rest, body),
            Node::Leaf(_) => bail!(
                "PE resource {} is both a directory and a leaf",
                ident_label(first)
            ),
        },
        Err(index) => {
            let mut sub = Dir {
                entries: Vec::new(),
            };
            insert(&mut sub, rest, body)?;
            dir.entries.insert(index, (first.clone(), Node::Dir(sub)));
            Ok(())
        }
    }
}

fn ident_cmp(left: &Ident, right: &Ident) -> Ordering {
    match (left, right) {
        (Ident::Name(left), Ident::Name(right)) => fold_name(left).cmp(&fold_name(right)),
        (Ident::Name(_), Ident::Id(_)) => Ordering::Less,
        (Ident::Id(_), Ident::Name(_)) => Ordering::Greater,
        (Ident::Id(left), Ident::Id(right)) => left.cmp(right),
    }
}

fn fold_name(name: &[u16]) -> Vec<u16> {
    name.iter()
        .map(|unit| {
            if (u16::from(b'a')..=u16::from(b'z')).contains(unit) {
                unit - 32
            } else {
                *unit
            }
        })
        .collect()
}

fn ident_label(id: &Ident) -> String {
    match id {
        Ident::Id(value) => value.to_string(),
        Ident::Name(units) => String::from_utf16_lossy(units),
    }
}

struct FlatDir {
    offset: usize,
    entries: Vec<FlatEntry>,
}

struct FlatEntry {
    ident: Ident,
    name_at: Option<usize>,
    target: Target,
}

enum Target {
    Dir(usize),
    Leaf(usize),
}

struct LeafPlan {
    data: Vec<u8>,
    code_page: u32,
    reserved: u32,
    entry_off: usize,
    data_off: usize,
}

fn build_section(root: &Dir) -> anyhow::Result<Built> {
    let mut flats = Vec::new();
    let mut leaves = Vec::new();
    flatten(root, &mut flats, &mut leaves);
    ensure!(!flats.is_empty(), "PE resource tree is empty");
    let mut cursor = 0usize;
    for flat in &mut flats {
        flat.offset = cursor;
        cursor = cursor
            .checked_add(16 + 8 * flat.entries.len())
            .context("resource directory overflows")?;
    }
    for flat in &mut flats {
        for entry in &mut flat.entries {
            if let Ident::Name(name) = &entry.ident {
                entry.name_at = Some(cursor);
                let raw = 2usize
                    .checked_add(
                        name.len()
                            .checked_mul(2)
                            .context("resource name overflows")?,
                    )
                    .context("resource name overflows")?;
                cursor = cursor
                    .checked_add((raw + 3) & !3)
                    .context("resource names overflow")?;
            }
        }
    }
    for leaf in &mut leaves {
        leaf.entry_off = cursor;
        cursor = cursor
            .checked_add(16)
            .context("resource data entries overflow")?;
    }
    cursor = (cursor + 7) & !7;
    for leaf in &mut leaves {
        leaf.data_off = cursor;
        cursor = cursor
            .checked_add(leaf.data.len())
            .context("resource data overflows")?;
        cursor = (cursor + 7) & !7;
    }
    let mut bytes = vec![0u8; cursor];
    let mut data_offsets = Vec::with_capacity(leaves.len());
    for flat in &flats {
        let named = flat
            .entries
            .iter()
            .filter(|entry| matches!(entry.ident, Ident::Name(_)))
            .count();
        let mut seen_id = false;
        for entry in &flat.entries {
            match &entry.ident {
                Ident::Name(_) if seen_id => bail!("resource directory is not sorted"),
                Ident::Id(_) => seen_id = true,
                Ident::Name(_) => {}
            }
        }
        write_u16(
            &mut bytes,
            flat.offset + 12,
            u16::try_from(named).context("too many resource names")?,
        );
        write_u16(
            &mut bytes,
            flat.offset + 14,
            u16::try_from(flat.entries.len() - named).context("too many resource ids")?,
        );
        for (index, entry) in flat.entries.iter().enumerate() {
            let at = flat.offset + 16 + index * 8;
            let name_field = match &entry.ident {
                Ident::Id(id) => {
                    ensure!(id & 0x8000_0000 == 0, "resource id {id:#x} does not fit");
                    *id
                }
                Ident::Name(name) => {
                    let name_at = entry.name_at.context("resource name was not placed")?;
                    write_u16(
                        &mut bytes,
                        name_at,
                        u16::try_from(name.len()).context("resource name is too long")?,
                    );
                    for (unit_i, unit) in name.iter().enumerate() {
                        write_u16(&mut bytes, name_at + 2 + unit_i * 2, *unit);
                    }
                    u32::try_from(name_at).context("resource name offset overflows")? | 0x8000_0000
                }
            };
            let offset_field = match entry.target {
                Target::Dir(index) => {
                    let child = u32::try_from(flats[index].offset)
                        .context("resource directory offset overflows")?;
                    ensure!(child & 0x8000_0000 == 0, "resource directory is too large");
                    child | 0x8000_0000
                }
                Target::Leaf(index) => {
                    let child = u32::try_from(leaves[index].entry_off)
                        .context("resource data entry offset overflows")?;
                    ensure!(
                        child & 0x8000_0000 == 0,
                        "resource data entries are too large"
                    );
                    child
                }
            };
            write_u32(&mut bytes, at, name_field);
            write_u32(&mut bytes, at + 4, offset_field);
        }
    }
    for leaf in &leaves {
        write_u32(
            &mut bytes,
            leaf.entry_off,
            u32::try_from(leaf.data_off).context("resource data offset overflows")?,
        );
        write_u32(
            &mut bytes,
            leaf.entry_off + 4,
            u32::try_from(leaf.data.len()).context("resource data is too large")?,
        );
        write_u32(&mut bytes, leaf.entry_off + 8, leaf.code_page);
        write_u32(&mut bytes, leaf.entry_off + 12, leaf.reserved);
        bytes[leaf.data_off..leaf.data_off + leaf.data.len()].copy_from_slice(&leaf.data);
        data_offsets.push(leaf.entry_off);
    }
    Ok(Built {
        bytes,
        data_offsets,
    })
}

fn flatten(dir: &Dir, flats: &mut Vec<FlatDir>, leaves: &mut Vec<LeafPlan>) -> usize {
    let index = flats.len();
    flats.push(FlatDir {
        offset: 0,
        entries: Vec::new(),
    });
    let mut entries = Vec::with_capacity(dir.entries.len());
    for (ident, node) in &dir.entries {
        let target = match node {
            Node::Dir(sub) => Target::Dir(flatten(sub, flats, leaves)),
            Node::Leaf(body) => {
                let leaf_index = leaves.len();
                leaves.push(LeafPlan {
                    data: body.data.clone(),
                    code_page: body.code_page,
                    reserved: body.reserved,
                    entry_off: 0,
                    data_off: 0,
                });
                Target::Leaf(leaf_index)
            }
        };
        entries.push(FlatEntry {
            ident: ident.clone(),
            name_at: None,
            target,
        });
    }
    flats[index].entries = entries;
    index
}

fn relocate_data(built: &Built, va: u32) -> anyhow::Result<Vec<u8>> {
    let mut bytes = built.bytes.clone();
    for &off in &built.data_offsets {
        let relative = read_u32(&bytes, off, "resource")?;
        let absolute = relative
            .checked_add(va)
            .context("resource data RVA overflows")?;
        write_u32(&mut bytes, off, absolute);
    }
    Ok(bytes)
}

fn align_up(value: u64, align: u64) -> anyhow::Result<u64> {
    ensure!(
        align.is_power_of_two() && align > 0,
        "PE alignment {align:#x} is not a non-zero power of two"
    );
    value
        .checked_add(align - 1)
        .map(|sum| sum & !(align - 1))
        .context("PE size overflows")
}

fn u32_size(value: u64, what: &str) -> anyhow::Result<u32> {
    u32::try_from(value).with_context(|| format!("{what} does not fit in 32 bits"))
}

fn read_u16(data: &[u8], off: usize, what: &str) -> anyhow::Result<u16> {
    let end = off.checked_add(2).context("read overflows")?;
    let bytes = data.get(off..end).with_context(|| {
        format!(
            "truncated {what}: need 2 bytes at offset {off}, have {}",
            data.len()
        )
    })?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], off: usize, what: &str) -> anyhow::Result<u32> {
    let end = off.checked_add(4).context("read overflows")?;
    let bytes = data.get(off..end).with_context(|| {
        format!(
            "truncated {what}: need 4 bytes at offset {off}, have {}",
            data.len()
        )
    })?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn write_u16(data: &mut [u8], off: usize, value: u16) {
    data[off..off + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(data: &mut [u8], off: usize, value: u32) {
    data[off..off + 4].copy_from_slice(&value.to_le_bytes());
}

/// Mapped-file checksum: 16-bit words folded as Windows does, skipping the
/// 4-byte checksum field, then added to the file length.
fn pe_checksum(data: &[u8], checksum_off: usize) -> u32 {
    let mut sum = 0u32;
    let mut index = 0;
    let end = data.len() & !1;
    while index < end {
        if index == checksum_off {
            index += 4;
            continue;
        }
        let word = u16::from_le_bytes([data[index], data[index + 1]]) as u32;
        sum = sum.wrapping_add(word);
        sum = (sum & 0xFFFF) + (sum >> 16);
        index += 2;
    }
    if data.len() % 2 == 1 {
        sum = sum.wrapping_add(u32::from(data[data.len() - 1]));
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    sum = (sum & 0xFFFF) + (sum >> 16);
    sum = (sum & 0xFFFF) + (sum >> 16);
    sum.wrapping_add(data.len() as u32)
}

/// A tiny executable for tests. `manifest`, when set, is `RT_MANIFEST` id 1,
/// language `0x0409`, code page 1252.
#[cfg(test)]
pub(crate) fn fixture_pe(pe32_plus: bool, manifest: Option<&[u8]>) -> Vec<u8> {
    let rsrc = manifest.map(|bytes| manifest_tree(0x2000, bytes));
    assemble(pe32_plus, rsrc.as_deref(), &[])
}

#[cfg(test)]
fn manifest_tree(section_va: u32, manifest: &[u8]) -> Vec<u8> {
    let mut buf = vec![0u8; 88 + manifest.len()];
    buf[14..16].copy_from_slice(&1u16.to_le_bytes());
    buf[16..20].copy_from_slice(&24u32.to_le_bytes());
    buf[20..24].copy_from_slice(&(24u32 | 0x8000_0000).to_le_bytes());
    buf[24 + 14..24 + 16].copy_from_slice(&1u16.to_le_bytes());
    buf[24 + 16..24 + 20].copy_from_slice(&1u32.to_le_bytes());
    buf[24 + 20..24 + 24].copy_from_slice(&(48u32 | 0x8000_0000).to_le_bytes());
    buf[48 + 14..48 + 16].copy_from_slice(&1u16.to_le_bytes());
    buf[48 + 16..48 + 20].copy_from_slice(&0x0409u32.to_le_bytes());
    buf[48 + 20..48 + 24].copy_from_slice(&72u32.to_le_bytes());
    buf[72..76].copy_from_slice(&(section_va + 88).to_le_bytes());
    buf[76..80].copy_from_slice(&(manifest.len() as u32).to_le_bytes());
    buf[80..84].copy_from_slice(&1252u32.to_le_bytes());
    buf[88..].copy_from_slice(manifest);
    buf
}

#[cfg(test)]
fn named_keep_tree(section_va: u32) -> Vec<u8> {
    let payload = b"keep-me";
    let data_off = 104u32;
    let mut buf = vec![0u8; data_off as usize + payload.len()];
    buf[14] = 1;
    buf[16..20].copy_from_slice(&10u32.to_le_bytes());
    buf[20..24].copy_from_slice(&(24u32 | 0x8000_0000).to_le_bytes());
    buf[24 + 12] = 1;
    buf[24 + 16..24 + 20].copy_from_slice(&(72u32 | 0x8000_0000).to_le_bytes());
    buf[24 + 20..24 + 24].copy_from_slice(&(48u32 | 0x8000_0000).to_le_bytes());
    buf[48 + 14] = 1;
    buf[48 + 20..48 + 24].copy_from_slice(&84u32.to_le_bytes());
    buf[72..74].copy_from_slice(&4u16.to_le_bytes());
    for (index, unit) in "KEEP".encode_utf16().enumerate() {
        let at = 74 + index * 2;
        buf[at..at + 2].copy_from_slice(&unit.to_le_bytes());
    }
    buf[84..88].copy_from_slice(&(section_va + data_off).to_le_bytes());
    buf[88..92].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    buf[92..96].copy_from_slice(&1200u32.to_le_bytes());
    buf[104..].copy_from_slice(payload);
    buf
}

#[cfg(test)]
struct FixSection {
    name: [u8; 8],
    va: u32,
    bytes: Vec<u8>,
    characteristics: u32,
}

/// `tail` sections follow `.text` and the optional `.rsrc` blob (VA `0x2000`
/// when present).
#[cfg(test)]
fn assemble(pe32_plus: bool, rsrc: Option<&[u8]>, tail: &[FixSection]) -> Vec<u8> {
    let file_align = 0x200u32;
    let section_align = 0x1000u32;
    let e_lfanew = 0x80usize;
    let optional_size = if pe32_plus { 0xF0usize } else { 0xE0 };
    let sections_off = e_lfanew + 24 + optional_size;
    let size_of_headers = 0x200u32;
    let mut parts: Vec<FixSection> = vec![FixSection {
        name: *b".text\0\0\0",
        va: 0x1000,
        bytes: vec![0xC3],
        characteristics: 0x6000_0020,
    }];
    if let Some(blob) = rsrc {
        parts.push(FixSection {
            name: *b".rsrc\0\0\0",
            va: 0x2000,
            bytes: blob.to_vec(),
            characteristics: SCN_INITIALIZED | SCN_MEM_READ,
        });
    }
    parts.extend(tail.iter().map(|section| FixSection {
        name: section.name,
        va: section.va,
        bytes: section.bytes.clone(),
        characteristics: section.characteristics,
    }));
    assert!(
        sections_off + parts.len() * 40 <= size_of_headers as usize,
        "fixture section table does not fit"
    );
    let mut raw_ptr = size_of_headers;
    let mut placed = Vec::new();
    for part in parts {
        let raw_size = (part.bytes.len() as u32).div_ceil(file_align) * file_align;
        let raw_size = raw_size.max(file_align);
        placed.push((part, raw_ptr, raw_size));
        raw_ptr += raw_size;
    }
    let mut file = vec![0u8; raw_ptr as usize];
    file[0] = b'M';
    file[1] = b'Z';
    file[0x3C..0x40].copy_from_slice(&(e_lfanew as u32).to_le_bytes());
    file[e_lfanew..e_lfanew + 4].copy_from_slice(b"PE\0\0");
    let coff = e_lfanew + 4;
    let machine: u16 = if pe32_plus { 0x8664 } else { 0x14C };
    file[coff..coff + 2].copy_from_slice(&machine.to_le_bytes());
    file[coff + 2..coff + 4].copy_from_slice(&(placed.len() as u16).to_le_bytes());
    file[coff + 16..coff + 18].copy_from_slice(&(optional_size as u16).to_le_bytes());
    let characteristics: u16 = if pe32_plus { 0x0022 } else { 0x0102 };
    file[coff + 18..coff + 20].copy_from_slice(&characteristics.to_le_bytes());
    let opt = coff + 20;
    let magic: u16 = if pe32_plus {
        PE32_PLUS_MAGIC
    } else {
        PE32_MAGIC
    };
    file[opt..opt + 2].copy_from_slice(&magic.to_le_bytes());
    file[opt + 16..opt + 20].copy_from_slice(&0x1000u32.to_le_bytes());
    if pe32_plus {
        file[opt + 24..opt + 32].copy_from_slice(&0x0000_0001_4000_0000u64.to_le_bytes());
    } else {
        file[opt + 28..opt + 32].copy_from_slice(&0x0040_0000u32.to_le_bytes());
    }
    file[opt + 32..opt + 36].copy_from_slice(&section_align.to_le_bytes());
    file[opt + 36..opt + 40].copy_from_slice(&file_align.to_le_bytes());
    file[opt + 60..opt + 64].copy_from_slice(&size_of_headers.to_le_bytes());
    file[opt + 68..opt + 70].copy_from_slice(&3u16.to_le_bytes());
    let num_rva_off = if pe32_plus { opt + 108 } else { opt + 92 };
    file[num_rva_off..num_rva_off + 4].copy_from_slice(&16u32.to_le_bytes());
    let mut size_of_image = section_align;
    for (part, ptr, raw_size) in &placed {
        let end = (part.va + part.bytes.len() as u32).div_ceil(section_align) * section_align;
        size_of_image = size_of_image.max(end.max(part.va + section_align));
        let _ = (ptr, raw_size);
    }
    file[opt + 56..opt + 60].copy_from_slice(&size_of_image.to_le_bytes());
    if let Some((part, _, _)) = placed
        .iter()
        .find(|(part, _, _)| part.name.starts_with(b".rsrc"))
    {
        let dd = if pe32_plus { opt + 112 } else { opt + 96 };
        let res = dd + 16;
        file[res..res + 4].copy_from_slice(&part.va.to_le_bytes());
        file[res + 4..res + 8].copy_from_slice(&(part.bytes.len() as u32).to_le_bytes());
    }
    for (index, (part, ptr, raw_size)) in placed.iter().enumerate() {
        let off = sections_off + index * 40;
        file[off..off + 8].copy_from_slice(&part.name);
        file[off + 8..off + 12].copy_from_slice(&(part.bytes.len() as u32).to_le_bytes());
        file[off + 12..off + 16].copy_from_slice(&part.va.to_le_bytes());
        file[off + 16..off + 20].copy_from_slice(&raw_size.to_le_bytes());
        file[off + 20..off + 24].copy_from_slice(&ptr.to_le_bytes());
        file[off + 36..off + 40].copy_from_slice(&part.characteristics.to_le_bytes());
        file[*ptr as usize..*ptr as usize + part.bytes.len()].copy_from_slice(&part.bytes);
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_skips_its_field_and_adds_the_length() {
        assert_eq!(pe_checksum(&[0x01, 0x00, 0x00, 0x00, 0x02, 0x00], 2), 7);
        assert_eq!(pe_checksum(&[0x01, 0x00, 0x02, 0x00], 100), 7);
        assert_eq!(pe_checksum(&[0x11, 0x00, 0x22, 0x00], 0), 4);
    }

    #[test]
    fn embeds_icons_and_keeps_the_manifest_on_pe32_and_pe32_plus() {
        let manifest = b"flow-manifest-v1";
        let (ico, frames) = sample_ico();
        for pe32_plus in [false, true] {
            for existing in [None, Some(manifest.as_slice())] {
                let pe = fixture_pe(pe32_plus, existing);
                let once = embed_ico_in_pe(&pe, &ico).expect("embed");
                assert_pe_shape(&once, pe32_plus, 2);
                assert_icon_resources(&once, &frames);
                if let Some(bytes) = existing {
                    assert_manifest(&once, bytes);
                }
                assert!(once.windows(1).any(|byte| byte == [0xC3]));
                let text = section(&once, ".text");
                assert_eq!(text.va, 0x1000);
                assert_eq!(once[text.raw_ptr as usize], 0xC3);
                let twice = embed_ico_in_pe(&once, &ico).expect("re-embed");
                assert_eq!(once, twice);
            }
        }
    }

    #[test]
    fn named_resources_survive_and_icons_replace_cleanly() {
        let blob = named_keep_tree(0x2000);
        let pe = assemble(true, Some(&blob), &[]);
        let (ico, frames) = sample_ico();
        let once = embed_ico_in_pe(&pe, &ico).unwrap();
        assert_icon_resources(&once, &frames);
        let leaves = leaves_of(&once);
        let keep = leaves
            .iter()
            .find(|leaf| is_name(&leaf.name_id, "KEEP"))
            .expect("named resource");
        assert!(matches!(keep.type_id, Ident::Id(10)));
        assert_eq!(keep.data, b"keep-me");
        assert_eq!(keep.code_page, 1200);
        assert!(matches!(keep.lang_id, Ident::Id(0)));
        let twice = embed_ico_in_pe(&once, &ico).unwrap();
        assert_eq!(once, twice);
        assert_eq!(
            section_count(&twice, ".rsrc"),
            1,
            "re-embedding must not add a second .rsrc"
        );
    }

    #[test]
    fn rsrc_moves_when_the_following_section_leaves_no_room() {
        let manifest = b"<assembly manifest=\"keep\"/>";
        let blob = manifest_tree(0x2000, manifest);
        let pe = assemble(
            false,
            Some(&blob),
            &[FixSection {
                name: *b".data\0\0\0",
                va: 0x3000,
                bytes: vec![0xAB],
                characteristics: 0xC000_0040,
            }],
        );
        let payload = vec![0x5A; 0x1100];
        let ico = ico_file(&[(16, &payload)]);
        let once = embed_ico_in_pe(&pe, &ico).unwrap();
        let rsrc = section(&once, ".rsrc");
        let data = section(&once, ".data");
        assert_eq!(data.va, 0x3000);
        assert_eq!(once[data.raw_ptr as usize], 0xAB);
        assert_eq!(rsrc.va, 0x4000, "grown .rsrc must move past .data");
        assert_eq!(section_count(&once, ".rsrc"), 1);
        assert_eq!(sections_of(&once).len(), 3);
        assert_manifest(&once, manifest);
        assert_eq!(
            leaves_of(&once)
                .iter()
                .find(|leaf| is_id(&leaf.type_id, RT_ICON))
                .unwrap()
                .data,
            payload
        );
        let twice = embed_ico_in_pe(&once, &ico).unwrap();
        assert_eq!(once, twice);
    }

    #[test]
    fn adding_rsrc_grows_headers_without_losing_other_sections() {
        let pe = assemble(
            false,
            None,
            &[
                FixSection {
                    name: *b".data\0\0\0",
                    va: 0x2000,
                    bytes: vec![0xAB],
                    characteristics: 0xC000_0040,
                },
                FixSection {
                    name: *b".reloc\0\0",
                    va: 0x3000,
                    bytes: vec![0xCD],
                    characteristics: 0x4200_0040,
                },
            ],
        );
        let headers = u32::from_le_bytes(pe[0x80 + 24 + 60..0x80 + 24 + 64].try_into().unwrap());
        assert_eq!(headers, 0x200);
        let (ico, frames) = sample_ico();
        let once = embed_ico_in_pe(&pe, &ico).unwrap();
        let lfanew = 0x80usize;
        let opt = lfanew + 24;
        let grown = u32::from_le_bytes(once[opt + 60..opt + 64].try_into().unwrap());
        assert!(grown >= 0x400, "headers grew to {grown:#x}");
        assert_eq!(grown % 0x200, 0);
        assert_eq!(sections_of(&once).len(), 4);
        assert_eq!(once[section(&once, ".text").raw_ptr as usize], 0xC3);
        assert_eq!(once[section(&once, ".data").raw_ptr as usize], 0xAB);
        assert_eq!(once[section(&once, ".reloc").raw_ptr as usize], 0xCD);
        assert_icon_resources(&once, &frames);
        let twice = embed_ico_in_pe(&once, &ico).unwrap();
        assert_eq!(once, twice);
    }

    #[test]
    fn truncated_and_corrupt_inputs_fail() {
        let (ico, _) = sample_ico();
        let pe = fixture_pe(false, None);
        for (label, bad_pe) in [
            ("short mz", b"MZ".to_vec()),
            ("dos only", pe[..0x20].to_vec()),
            ("bad signature", {
                let mut broken = pe.clone();
                let lfanew = u32::from_le_bytes(broken[0x3C..0x40].try_into().unwrap()) as usize;
                broken[lfanew..lfanew + 4].copy_from_slice(b"NO\0\0");
                broken
            }),
            ("bad magic", {
                let mut broken = pe.clone();
                let lfanew = u32::from_le_bytes(broken[0x3C..0x40].try_into().unwrap()) as usize;
                broken[lfanew + 24] = 0;
                broken[lfanew + 25] = 0;
                broken
            }),
        ] {
            let err = embed_ico_in_pe(&bad_pe, &ico).expect_err(label);
            let msg = format!("{err:#}");
            assert!(
                msg.contains("PE")
                    || msg.contains("truncated")
                    || msg.contains("MZ")
                    || msg.contains("magic"),
                "{label}: {msg}"
            );
        }
        let short_dir = [0, 0, 1, 0, 1, 0];
        assert!(format!("{:#}", embed_ico_in_pe(&pe, &short_dir).unwrap_err()).contains("ICO"));
        let cursor = [0, 0, 2, 0, 0, 0];
        assert!(
            format!("{:#}", embed_ico_in_pe(&pe, &cursor).unwrap_err()).contains("not an icon")
        );
        let empty = [0, 0, 1, 0, 0, 0];
        assert!(format!("{:#}", embed_ico_in_pe(&pe, &empty).unwrap_err()).contains("no images"));
        let mut overrun = vec![0, 0, 1, 0, 1, 0];
        overrun.extend_from_slice(&[16, 16, 0, 0]);
        overrun.extend_from_slice(&1u16.to_le_bytes());
        overrun.extend_from_slice(&32u16.to_le_bytes());
        overrun.extend_from_slice(&4u32.to_le_bytes());
        overrun.extend_from_slice(&100u32.to_le_bytes());
        assert!(
            format!("{:#}", embed_ico_in_pe(&pe, &overrun).unwrap_err())
                .contains("outside the file")
        );
    }

    fn assert_pe_shape(pe: &[u8], pe32_plus: bool, sections_len: usize) {
        assert_eq!(&pe[..2], b"MZ");
        let lfanew = u32::from_le_bytes(pe[0x3C..0x40].try_into().unwrap()) as usize;
        assert_eq!(&pe[lfanew..lfanew + 4], b"PE\0\0");
        let opt = lfanew + 24;
        let magic = u16::from_le_bytes(pe[opt..opt + 2].try_into().unwrap());
        assert_eq!(
            magic,
            if pe32_plus {
                PE32_PLUS_MAGIC
            } else {
                PE32_MAGIC
            }
        );
        let image = u32::from_le_bytes(pe[opt + 56..opt + 60].try_into().unwrap());
        assert_eq!(image % 0x1000, 0);
        let (rva, size) = resource_dir(pe);
        let rsrc = section(pe, ".rsrc");
        assert_eq!(rva, rsrc.va);
        assert_eq!(size, rsrc.vsize);
        assert_eq!(rsrc.raw_ptr % 0x200, 0);
        assert_eq!(rsrc.raw_size % 0x200, 0);
        assert!(rsrc.vsize <= rsrc.raw_size);
        assert!(image >= rsrc.va + rsrc.vsize);
        assert_eq!(sections_of(pe).len(), sections_len);
        assert_eq!(section_count(pe, ".rsrc"), 1);
        let checksum = u32::from_le_bytes(pe[opt + 64..opt + 68].try_into().unwrap());
        assert_eq!(checksum, pe_checksum(pe, opt + 64));
        assert_ne!(checksum, 0);
    }

    fn assert_icon_resources(pe: &[u8], frames: &[Vec<u8>]) {
        let leaves = leaves_of(pe);
        let icons: Vec<_> = leaves
            .iter()
            .filter(|leaf| is_id(&leaf.type_id, RT_ICON))
            .collect();
        assert_eq!(icons.len(), frames.len());
        for (index, frame) in frames.iter().enumerate() {
            let icon = icons
                .iter()
                .find(|leaf| is_id(&leaf.name_id, (index + 1) as u32))
                .unwrap_or_else(|| panic!("missing RT_ICON {}", index + 1));
            assert!(is_id(&icon.lang_id, ICON_LANG));
            assert_eq!(icon.data, *frame);
            assert!(
                pe.windows(frame.len())
                    .any(|window| window == frame.as_slice())
            );
        }
        let group = leaves
            .iter()
            .find(|leaf| is_id(&leaf.type_id, RT_GROUP_ICON))
            .expect("RT_GROUP_ICON");
        assert!(is_id(&group.name_id, ICON_GROUP_ID));
        assert!(is_id(&group.lang_id, ICON_LANG));
        assert_eq!(group.data.len(), 6 + 14 * frames.len());
        assert_eq!(&group.data[..6], &[0, 0, 1, 0, frames.len() as u8, 0]);
        for (index, frame) in frames.iter().enumerate() {
            let entry = &group.data[6 + index * 14..6 + (index + 1) * 14];
            let side = if index == 0 { 16 } else { 32 };
            assert_eq!(entry[0], side);
            assert_eq!(entry[1], side);
            assert_eq!(u16::from_le_bytes(entry[4..6].try_into().unwrap()), 1);
            assert_eq!(u16::from_le_bytes(entry[6..8].try_into().unwrap()), 32);
            assert_eq!(
                u32::from_le_bytes(entry[8..12].try_into().unwrap()),
                frame.len() as u32
            );
            assert_eq!(
                u16::from_le_bytes(entry[12..14].try_into().unwrap()),
                (index + 1) as u16
            );
        }
        assert_eq!(
            leaves
                .iter()
                .filter(|leaf| is_id(&leaf.type_id, RT_GROUP_ICON))
                .count(),
            1
        );
    }

    fn assert_manifest(pe: &[u8], manifest: &[u8]) {
        let leaves = leaves_of(pe);
        let found = leaves
            .iter()
            .find(|leaf| is_id(&leaf.type_id, 24) && is_id(&leaf.name_id, 1))
            .expect("RT_MANIFEST");
        assert!(is_id(&found.lang_id, 0x0409));
        assert_eq!(found.code_page, 1252);
        assert_eq!(found.data, manifest);
        assert!(pe.windows(manifest.len()).any(|window| window == manifest));
    }

    fn leaves_of(pe: &[u8]) -> Vec<ResourceLeaf> {
        parse_pe(pe).unwrap().existing_leaves().unwrap()
    }

    fn is_id(id: &Ident, value: u32) -> bool {
        matches!(id, Ident::Id(found) if *found == value)
    }

    fn is_name(id: &Ident, text: &str) -> bool {
        match id {
            Ident::Name(units) => {
                units.as_slice() == text.encode_utf16().collect::<Vec<_>>().as_slice()
            }
            Ident::Id(_) => false,
        }
    }

    struct SeenSection {
        va: u32,
        vsize: u32,
        raw_size: u32,
        raw_ptr: u32,
    }

    fn sections_of(pe: &[u8]) -> Vec<(String, SeenSection)> {
        let lfanew = u32::from_le_bytes(pe[0x3C..0x40].try_into().unwrap()) as usize;
        let count = u16::from_le_bytes(pe[lfanew + 6..lfanew + 8].try_into().unwrap()) as usize;
        let optional =
            u16::from_le_bytes(pe[lfanew + 20..lfanew + 22].try_into().unwrap()) as usize;
        let table = lfanew + 24 + optional;
        (0..count)
            .map(|index| {
                let off = table + index * 40;
                let name = String::from_utf8_lossy(
                    pe[off..off + 8].split(|byte| *byte == 0).next().unwrap(),
                )
                .into_owned();
                (
                    name,
                    SeenSection {
                        vsize: u32::from_le_bytes(pe[off + 8..off + 12].try_into().unwrap()),
                        va: u32::from_le_bytes(pe[off + 12..off + 16].try_into().unwrap()),
                        raw_size: u32::from_le_bytes(pe[off + 16..off + 20].try_into().unwrap()),
                        raw_ptr: u32::from_le_bytes(pe[off + 20..off + 24].try_into().unwrap()),
                    },
                )
            })
            .collect()
    }

    fn section(pe: &[u8], name: &str) -> SeenSection {
        sections_of(pe)
            .into_iter()
            .find_map(|(found, section)| (found == name).then_some(section))
            .unwrap_or_else(|| panic!("missing section {name}"))
    }

    fn section_count(pe: &[u8], name: &str) -> usize {
        sections_of(pe)
            .iter()
            .filter(|(found, _)| found == name)
            .count()
    }

    fn resource_dir(pe: &[u8]) -> (u32, u32) {
        let lfanew = u32::from_le_bytes(pe[0x3C..0x40].try_into().unwrap()) as usize;
        let opt = lfanew + 24;
        let magic = u16::from_le_bytes(pe[opt..opt + 2].try_into().unwrap());
        let directories = opt + if magic == PE32_PLUS_MAGIC { 112 } else { 96 };
        let res = directories + 16;
        (
            u32::from_le_bytes(pe[res..res + 4].try_into().unwrap()),
            u32::from_le_bytes(pe[res + 4..res + 8].try_into().unwrap()),
        )
    }

    fn sample_ico() -> (Vec<u8>, Vec<Vec<u8>>) {
        let frames = vec![png(16, [1, 2, 3, 255]), png(32, [4, 5, 6, 255])];
        let bytes: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
        let ico = ico_file(&[(16, bytes[0]), (32, bytes[1])]);
        (ico, frames)
    }

    fn png(size: u32, color: [u8; 4]) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(size, size, image::Rgba(color));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();
        let bytes = cursor.into_inner();
        assert_eq!(
            &bytes[..8],
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
        );
        bytes
    }

    fn ico_file(frames: &[(u8, &[u8])]) -> Vec<u8> {
        let header = 6 + 16 * frames.len();
        let mut file = Vec::new();
        file.extend_from_slice(&0u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&(frames.len() as u16).to_le_bytes());
        let mut offset = header as u32;
        for (side, data) in frames {
            file.extend_from_slice(&[*side, *side, 0, 0]);
            file.extend_from_slice(&1u16.to_le_bytes());
            file.extend_from_slice(&32u16.to_le_bytes());
            file.extend_from_slice(&(data.len() as u32).to_le_bytes());
            file.extend_from_slice(&offset.to_le_bytes());
            offset += data.len() as u32;
        }
        for (_, data) in frames {
            file.extend_from_slice(data);
        }
        file
    }
}
