//! Deterministic Python-compatible PAX tar writer for deployment bundles.

use super::Bundle;
use crate::constant as keys;

/// Returns a deterministic tar archive including the new manifest.
pub(super) fn build_tar_bytes(bundle: &Bundle) -> Vec<u8> {
    let manifest_text = bundle.get_manifest_text();
    let mut entries: Vec<(&str, &[u8], u32)> = bundle
        .files
        .iter()
        .map(|(path, data)| {
            (
                path.as_str(),
                data.as_slice(),
                bundle
                    .modes
                    .get(path)
                    .copied()
                    .unwrap_or(keys::BUNDLE_FILE_MODE),
            )
        })
        .collect();
    entries.push((
        keys::MANAGED_MANIFEST_STAGE_NAME,
        manifest_text.as_bytes(),
        keys::BUNDLE_FILE_MODE,
    ));
    entries.sort_by(|left, right| left.0.cmp(right.0));
    let mut archive: Vec<u8> = Vec::new();
    for (path, data, mode) in entries {
        append_tar_entry(&mut archive, path, data, mode);
    }
    archive.resize(archive.len() + 2 * keys::TAR_BLOCK_SIZE, 0);
    let remainder = archive.len() % keys::TAR_RECORD_SIZE;
    if remainder > 0 {
        archive.resize(archive.len() + (keys::TAR_RECORD_SIZE - remainder), 0);
    }
    archive
}

/// Appends one file entry, with any PAX extended header, to a tar archive.
fn append_tar_entry(archive: &mut Vec<u8>, path: &str, data: &[u8], mode: u32) {
    let pax_data = build_pax_data(path, data.len());
    if let Some(pax_data) = &pax_data {
        archive.extend(build_tar_header(
            keys::TAR_PAX_HEADER_NAME,
            0,
            pax_data.len(),
            keys::TAR_TYPE_PAX,
        ));
        append_tar_data(archive, pax_data);
    }
    let header_size = if data.len() >= keys::TAR_PAX_SIZE_THRESHOLD {
        0
    } else {
        data.len()
    };
    archive.extend(build_tar_header(
        path,
        mode,
        header_size,
        keys::TAR_TYPE_REGULAR,
    ));
    append_tar_data(archive, data);
}

/// Appends file data padded with zero bytes to a whole tar block.
fn append_tar_data(archive: &mut Vec<u8>, data: &[u8]) {
    archive.extend_from_slice(data);
    let remainder = data.len() % keys::TAR_BLOCK_SIZE;
    if remainder > 0 {
        archive.resize(archive.len() + (keys::TAR_BLOCK_SIZE - remainder), 0);
    }
}

/// Builds one 512-byte ustar header block for a tar entry.
fn build_tar_header(name: &str, mode: u32, size: usize, typeflag: u8) -> Vec<u8> {
    let mut block = vec![0u8; keys::TAR_BLOCK_SIZE];
    let header_name = convert_to_tar_name(name);
    let name_bytes = header_name.as_bytes();
    let copied = name_bytes.len().min(keys::TAR_NAME_FIELD_SIZE);
    block[..copied].copy_from_slice(&name_bytes[..copied]);
    write_octal_field(&mut block, keys::TAR_MODE_OFFSET, &format!("{:07o}", mode));
    write_octal_field(&mut block, keys::TAR_UID_OFFSET, &format!("{:07o}", 0));
    write_octal_field(&mut block, keys::TAR_GID_OFFSET, &format!("{:07o}", 0));
    write_octal_field(&mut block, keys::TAR_SIZE_OFFSET, &format!("{:011o}", size));
    write_octal_field(&mut block, keys::TAR_MTIME_OFFSET, &format!("{:011o}", 0));
    block[keys::TAR_TYPE_OFFSET] = typeflag;
    let magic_start = keys::TAR_MAGIC_OFFSET;
    block[magic_start..magic_start + keys::TAR_MAGIC.len()].copy_from_slice(keys::TAR_MAGIC);
    let checksum_start = keys::TAR_CHECKSUM_OFFSET;
    let checksum_end = checksum_start + keys::TAR_SHORT_FIELD_SIZE;
    for byte in &mut block[checksum_start..checksum_end] {
        *byte = b' ';
    }
    let checksum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
    let checksum_text = format!("{:06o}", checksum);
    block[checksum_start..checksum_start + checksum_text.len()]
        .copy_from_slice(checksum_text.as_bytes());
    block[checksum_start + checksum_text.len()] = 0;
    block[checksum_start + checksum_text.len() + 1] = b' ';
    block
}

/// Writes one formatted octal field into a tar header block.
fn write_octal_field(block: &mut [u8], offset: usize, text: &str) {
    block[offset..offset + text.len()].copy_from_slice(text.as_bytes());
}

/// Converts one entry name to the ASCII form stored in a ustar name field.
fn convert_to_tar_name(name: &str) -> String {
    name.chars()
        .map(
            |character| {
                if character.is_ascii() { character } else { '?' }
            },
        )
        .collect()
}

/// Builds PAX extended header data for one entry, when it cannot fit ustar.
fn build_pax_data(path: &str, size: usize) -> Option<Vec<u8>> {
    let path_needs_pax = path.chars().count() > keys::TAR_NAME_FIELD_SIZE || !path.is_ascii();
    let size_needs_pax = size >= keys::TAR_PAX_SIZE_THRESHOLD;
    if !path_needs_pax && !size_needs_pax {
        return None;
    }
    let mut records: Vec<u8> = Vec::new();
    if path_needs_pax {
        append_pax_record(&mut records, keys::PATH_KEY.as_bytes(), path.as_bytes());
    }
    if size_needs_pax {
        append_pax_record(
            &mut records,
            keys::TAR_PAX_SIZE_KEYWORD,
            size.to_string().as_bytes(),
        );
    }
    Some(records)
}

/// Appends one `len keyword=value` PAX record to extended header data.
fn append_pax_record(records: &mut Vec<u8>, keyword: &[u8], value: &[u8]) {
    let base_length = 1 + keyword.len() + 1 + value.len() + 1;
    let mut digits = 1;
    loop {
        let total = base_length + digits;
        let total_digits = total.to_string().len();
        if total_digits == digits {
            break;
        }
        digits = total_digits;
    }
    records.extend_from_slice((base_length + digits).to_string().as_bytes());
    records.push(b' ');
    records.extend_from_slice(keyword);
    records.push(b'=');
    records.extend_from_slice(value);
    records.push(b'\n');
}
