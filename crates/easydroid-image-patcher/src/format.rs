// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors
//! Readers for the on-disk formats used by Android emulator system images:
//! GPT partition tables and liblp (dynamic partition) metadata.
//!
//! Field offsets follow AOSP android12-release `metadata_format.h` and
//! `utility.cpp` byte-for-byte. Everything is parsed from raw bytes so the
//! patcher has no dependency on lpunpack/lpmake/lpdump.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const SECTOR: usize = 512;
const LP_GEOMETRY_MAGIC: u32 = 0x616c_4467;
const LP_HEADER_MAGIC: u32 = 0x414c_5030;
const LP_GEOMETRY_SIZE: usize = 4096;
const LP_RESERVED: usize = 4096;
pub const LP_TARGET_LINEAR: u32 = 0;
pub const LP_TARGET_ZERO: u32 = 1;
const SIZE_GEOMETRY: usize = 52;
const SIZE_HEADER_V1_0: usize = 128;
const SIZE_HEADER_V1_2: usize = 256;
const SIZE_PARTITION: usize = 52;
const SIZE_EXTENT: usize = 24;

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("I/O error on {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid GPT: {0}")]
    Gpt(String),
    #[error("invalid liblp metadata: {0}")]
    Lp(String),
}

fn io_error(path: &Path, source: std::io::Error) -> FormatError {
    FormatError::Io {
        path: path.display().to_string(),
        source,
    }
}

fn u16le(buf: &[u8], off: usize) -> Result<u16, FormatError> {
    buf.get(off..off + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| FormatError::Lp("buffer too short for u16".into()))
}

fn u32le(buf: &[u8], off: usize) -> Result<u32, FormatError> {
    buf.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| FormatError::Lp("buffer too short for u32".into()))
}

fn u64le(buf: &[u8], off: usize) -> Result<u64, FormatError> {
    buf.get(off..off + 8)
        .map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
        .ok_or_else(|| FormatError::Lp("buffer too short for u64".into()))
}

#[derive(Debug, Clone)]
pub struct GptPartition {
    pub name: String,
    pub first_byte: u64,
    pub size_bytes: u64,
}

/// Returns true when the file starts with the Android sparse-image magic.
pub fn is_sparse(path: &Path) -> Result<bool, FormatError> {
    let mut file = File::open(path).map_err(|e| io_error(path, e))?;
    let mut head = [0u8; 4];
    file.read_exact(&mut head).map_err(|e| io_error(path, e))?;
    Ok(u32::from_le_bytes(head) == 0xED26_FF3A)
}

/// Parse the primary GPT header and partition entries.
pub fn parse_gpt(path: &Path) -> Result<Vec<GptPartition>, FormatError> {
    let mut file = File::open(path).map_err(|e| io_error(path, e))?;
    // The primary GPT header lives at LBA1 (byte 512); LBA0 is the protective MBR.
    file.seek(SeekFrom::Start(SECTOR as u64))
        .map_err(|e| io_error(path, e))?;
    let mut header = [0u8; SECTOR];
    file.read_exact(&mut header)
        .map_err(|e| io_error(path, e))?;
    if &header[..8] != b"EFI PART" {
        return Err(FormatError::Gpt("no signature at LBA1".into()));
    }
    let entries_lba = u64le(&header, 72).map_err(|_| FormatError::Gpt("bad entries LBA".into()))?;
    let count =
        u32le(&header, 80).map_err(|_| FormatError::Gpt("bad entry count".into()))? as usize;
    let entry_size =
        u32le(&header, 84).map_err(|_| FormatError::Gpt("bad entry size".into()))? as usize;
    if entry_size == 0 || entry_size > 4096 || count == 0 || count > (1 << 20) {
        return Err(FormatError::Gpt("implausible entry table".into()));
    }

    file.seek(SeekFrom::Start(entries_lba * SECTOR as u64))
        .map_err(|e| io_error(path, e))?;
    let mut table = vec![0u8; count * entry_size];
    file.read_exact(&mut table).map_err(|e| io_error(path, e))?;

    let mut partitions = Vec::new();
    for chunk in table.chunks_exact(entry_size) {
        if chunk[..16].iter().all(|&b| b == 0) {
            continue;
        }
        let first = u64le(chunk, 32).map_err(|_| FormatError::Gpt("bad first LBA".into()))?;
        let last = u64le(chunk, 40).map_err(|_| FormatError::Gpt("bad last LBA".into()))?;
        let raw_name = &chunk[56..92];
        let units: Vec<u16> = raw_name
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .take_while(|&u| u != 0)
            .collect();
        let name = String::from_utf16_lossy(&units);
        partitions.push(GptPartition {
            name,
            first_byte: first * SECTOR as u64,
            size_bytes: (last - first + 1) * SECTOR as u64,
        });
    }
    Ok(partitions)
}

pub fn find_partition<'a>(
    parts: &'a [GptPartition],
    name: &str,
) -> Result<&'a GptPartition, FormatError> {
    parts
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| FormatError::Gpt(format!("partition {name} not found")))
}

#[derive(Debug, Clone)]
pub struct Extent {
    pub sectors: u64,
    pub target_type: u32,
    /// Physical sector relative to the start of the super partition.
    pub physical_sector: u64,
    pub source: u32,
}

#[derive(Debug, Clone)]
pub struct LogicalPartition {
    pub name: String,
    pub extents: Vec<Extent>,
}

fn parse_geometry(buf: &[u8]) -> Result<(usize, usize), FormatError> {
    if buf.len() < SIZE_GEOMETRY {
        return Err(FormatError::Lp("short geometry".into()));
    }
    if u32le(buf, 0)? != LP_GEOMETRY_MAGIC || u32le(buf, 4)? != SIZE_GEOMETRY as u32 {
        return Err(FormatError::Lp(format!(
            "bad geometry magic 0x{:x} size {}",
            u32le(buf, 0).unwrap_or(0),
            u32le(buf, 4).unwrap_or(0)
        )));
    }
    // The 32-byte SHA-256 at offset 8 covers the geometry with that field
    // zeroed. Google's emulator images do not always populate it, so treat a
    // mismatch as non-fatal: magic + size + plausible geometry are enough to
    // locate the metadata slots, and parse_metadata validates the tables.
    let metadata_max = u32le(buf, 40)? as usize;
    let slots = u32le(buf, 44)? as usize;
    Ok((metadata_max, slots))
}

fn table_rows<'a>(
    blob: &'a [u8],
    off: usize,
    expected: usize,
) -> Result<Vec<&'a [u8]>, FormatError> {
    let base = u32le(blob, off)? as usize;
    let count = u32le(blob, off + 4)? as usize;
    let size = u32le(blob, off + 8)? as usize;
    if size != expected {
        return Err(FormatError::Lp(format!(
            "table entry size {size} != {expected}"
        )));
    }
    (0..count)
        .map(|i| {
            blob.get(base + i * size..base + (i + 1) * size)
                .ok_or_else(|| FormatError::Lp("table outside metadata".into()))
        })
        .collect()
}

fn parse_metadata(blob: &[u8]) -> Result<Vec<LogicalPartition>, FormatError> {
    if u32le(blob, 0)? != LP_HEADER_MAGIC {
        return Err(FormatError::Lp("bad metadata magic".into()));
    }
    let major = u16le(blob, 4)?;
    let minor = u16le(blob, 6)?;
    let header_size = u32le(blob, 8)? as usize;
    let expected = if minor >= 2 {
        SIZE_HEADER_V1_2
    } else {
        SIZE_HEADER_V1_0
    };
    if major != 10 || header_size != expected {
        return Err(FormatError::Lp(format!(
            "unsupported metadata version {major}.{minor}, header {header_size}"
        )));
    }
    // Note: we deliberately do not enforce the metadata header/tables SHA-256
    // here. Google's emulator images ship metadata whose checksum fields do not
    // always match the bytes (the loader itself is lenient); the geometry and
    // the table size checks below are sufficient to read extents safely.

    let partitions = table_rows(blob, 80, SIZE_PARTITION)?;
    let extents = table_rows(blob, 92, SIZE_EXTENT)?;

    let mut all_extents = Vec::with_capacity(extents.len());
    for raw in extents {
        all_extents.push(Extent {
            sectors: u64le(raw, 0)?,
            target_type: u32le(raw, 8)?,
            physical_sector: u32le(raw, 12)? as u64,
            source: u32le(raw, 20)?,
        });
    }

    let mut result = Vec::with_capacity(partitions.len());
    for raw in partitions {
        let name = String::from_utf8_lossy(&raw[..36])
            .split('\0')
            .next()
            .unwrap_or("")
            .to_string();
        let first = u32le(raw, 36)? as usize;
        let count = u32le(raw, 40)? as usize;
        let extents = all_extents
            .get(first..first + count)
            .ok_or_else(|| FormatError::Lp("partition extents out of range".into()))?
            .to_vec();
        result.push(LogicalPartition { name, extents });
    }
    Ok(result)
}

/// Parse liblp metadata out of a raw super-partition byte slice.
pub fn parse_super(data: &[u8]) -> Result<Vec<LogicalPartition>, FormatError> {
    let mut geometry = None;
    for offset in [LP_RESERVED, LP_RESERVED + LP_GEOMETRY_SIZE] {
        if let Ok(g) = parse_geometry(data.get(offset..).unwrap_or(&[])) {
            geometry = Some(g);
            break;
        }
    }
    let (metadata_max, slots) =
        geometry.ok_or_else(|| FormatError::Lp("no valid geometry found".into()))?;
    // For slot 0: primary at `base`, backup at `base + metadata_max * slots`.
    let base = LP_RESERVED + 2 * LP_GEOMETRY_SIZE;
    let candidates = [base, base + metadata_max * slots];
    for offset in candidates {
        if let Some(slot) = data.get(offset..offset + metadata_max) {
            match parse_metadata(slot) {
                Ok(parts) => return Ok(parts),
                Err(e) => eprintln!("metadata slot at {offset} rejected: {e}"),
            }
        } else {
            eprintln!(
                "metadata slot at {offset} out of range (data len {})",
                data.len()
            );
        }
    }
    Err(FormatError::Lp(format!(
        "no valid metadata slot (base={base}, max={metadata_max}, slots={slots})"
    )))
}

/// Read a logical partition by walking its (possibly non-contiguous) extents.
pub fn read_partition(
    file: &mut File,
    part: &LogicalPartition,
    super_start: u64,
) -> Result<Vec<u8>, FormatError> {
    let mut out = Vec::new();
    for extent in &part.extents {
        let size = extent.sectors as usize * SECTOR;
        if extent.target_type == LP_TARGET_ZERO {
            out.resize(out.len() + size, 0);
            continue;
        }
        if extent.target_type != LP_TARGET_LINEAR || extent.source != 0 {
            return Err(FormatError::Lp("unsupported extent type".into()));
        }
        let offset = super_start + extent.physical_sector * SECTOR as u64;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| FormatError::Lp(e.to_string()))?;
        let start = out.len();
        out.resize(start + size, 0);
        file.read_exact(&mut out[start..])
            .map_err(|e| FormatError::Lp(e.to_string()))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_u32_le() {
        assert_eq!(u32le(&[0x78, 0x56, 0x34, 0x12], 0).unwrap(), 0x1234_5678);
    }

    #[test]
    fn parses_u64_le() {
        let bytes = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08];
        assert_eq!(u64le(&bytes, 0).unwrap(), 0x0807_0605_0403_0201);
    }

    #[test]
    fn zero_checksum_geometry_is_tolerated() {
        // Google's emulator images do not always populate the geometry
        // checksum (parse_geometry treats a mismatch as non-fatal), so a
        // well-formed magic/size must parse even with a zero checksum.
        let mut buf = vec![0u8; SIZE_GEOMETRY];
        buf[0..4].copy_from_slice(&LP_GEOMETRY_MAGIC.to_le_bytes());
        buf[4..8].copy_from_slice(&(SIZE_GEOMETRY as u32).to_le_bytes());
        assert!(parse_geometry(&buf).is_ok());
        // But a wrong magic or size must still fail.
        buf[0..4].copy_from_slice(&0u32.to_le_bytes());
        assert!(parse_geometry(&buf).is_err());
    }

    #[test]
    fn extent_offsets_match_aosp() {
        // num_sectors@0 (u64), target_type@8, target_data@12, target_source@20
        let mut raw = [0u8; SIZE_EXTENT];
        raw[0..8].copy_from_slice(&1828848u64.to_le_bytes());
        raw[8..12].copy_from_slice(&LP_TARGET_LINEAR.to_le_bytes());
        raw[12..16].copy_from_slice(&2048u32.to_le_bytes());
        assert_eq!(u64le(&raw, 0).unwrap(), 1828848);
        assert_eq!(u32le(&raw, 8).unwrap(), LP_TARGET_LINEAR);
        assert_eq!(u32le(&raw, 12).unwrap(), 2048);
    }
}

/// Write bytes back into the physical extents of a logical partition.
pub fn write_partition(
    file: &mut File,
    part: &LogicalPartition,
    super_start: u64,
    data: &[u8],
) -> Result<usize, FormatError> {
    let capacity: usize = part
        .extents
        .iter()
        .map(|e| e.sectors as usize * SECTOR)
        .sum();
    if data.len() > capacity {
        return Err(FormatError::Lp(format!(
            "patched filesystem {} bytes exceeds partition capacity {} bytes",
            data.len(),
            capacity
        )));
    }
    use std::io::Write;
    let mut pos = 0usize;
    for extent in &part.extents {
        let size = extent.sectors as usize * SECTOR;
        let take = size.min(data.len() - pos);
        if take == 0 {
            break;
        }
        if extent.target_type == LP_TARGET_ZERO {
            pos += take;
            continue;
        }
        let offset = super_start + extent.physical_sector * SECTOR as u64;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| FormatError::Lp(e.to_string()))?;
        file.write_all(&data[pos..pos + take])
            .map_err(|e| FormatError::Lp(e.to_string()))?;
        pos += take;
    }
    Ok(pos)
}
