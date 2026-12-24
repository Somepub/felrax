//! Bounded CoT import for downloaded TAK mission files.

use crate::{dispatcher::DispatcherHandle, time::now_ts};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

const MAX_COT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_NESTED_ARCHIVE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_EXPANDED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ARCHIVE_DEPTH: usize = 2;

pub(super) fn import_package_cot(
    path: &Path,
    dispatcher: &DispatcherHandle,
) -> Result<usize, String> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "mission file has no supported extension".to_owned())?;
    if extension.eq_ignore_ascii_case("cot") || extension.eq_ignore_ascii_case("xml") {
        let bytes = read_bounded_file(path, MAX_COT_BYTES)?;
        return dispatch_cot(&bytes, dispatcher);
    }
    if !extension.eq_ignore_ascii_case("zip") {
        return Ok(0);
    }

    let bytes = read_bounded_file(path, MAX_ARCHIVE_BYTES)?;
    let mut expanded = 0;
    import_cot_from_zip(&bytes, dispatcher, 0, &mut expanded)
}

fn read_bounded_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let mut file = File::open(path).map_err(|error| format!("open mission file: {error}"))?;
    if file
        .metadata()
        .map_err(|error| format!("read mission file metadata: {error}"))?
        .len()
        > max_bytes
    {
        return Err(format!(
            "mission file exceeds the {} MiB limit",
            max_bytes / 1024 / 1024
        ));
    }

    let mut bytes = Vec::new();
    file.by_ref()
        .take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("read mission file: {error}"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!(
            "mission file exceeds the {} MiB limit",
            max_bytes / 1024 / 1024
        ));
    }
    Ok(bytes)
}

fn import_cot_from_zip(
    bytes: &[u8],
    dispatcher: &DispatcherHandle,
    depth: usize,
    expanded: &mut u64,
) -> Result<usize, String> {
    if depth > MAX_ARCHIVE_DEPTH {
        return Ok(0);
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| format!("read mission ZIP: {error}"))?;
    let mut imported = 0;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("read mission ZIP entry: {error}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|error| format!("read mission ZIP entry name: {error}"))?
            .to_ascii_lowercase();
        let nested_archive = name.ends_with(".zip") && depth < MAX_ARCHIVE_DEPTH;
        let cot_file = name.ends_with(".cot") || name.ends_with(".xml");
        if !nested_archive && !cot_file {
            continue;
        }

        let max_entry_bytes = if nested_archive {
            MAX_NESTED_ARCHIVE_BYTES
        } else {
            MAX_COT_BYTES
        };
        if entry.size() > max_entry_bytes {
            continue;
        }
        let mut content = Vec::with_capacity(entry.size() as usize);
        let read = entry
            .by_ref()
            .take(max_entry_bytes + 1)
            .read_to_end(&mut content)
            .map_err(|error| format!("read mission ZIP entry: {error}"))?;
        if read as u64 > max_entry_bytes {
            continue;
        }
        *expanded = expanded.saturating_add(read as u64);
        if *expanded > MAX_TOTAL_EXPANDED_BYTES {
            return Err("mission ZIP expands beyond the 64 MiB total limit".to_owned());
        }

        if nested_archive {
            imported += import_cot_from_zip(&content, dispatcher, depth + 1, expanded)?;
        } else {
            imported += dispatch_cot(&content, dispatcher)?;
        }
    }
    Ok(imported)
}

fn dispatch_cot(bytes: &[u8], dispatcher: &DispatcherHandle) -> Result<usize, String> {
    let xml = std::str::from_utf8(bytes)
        .map_err(|_| "mission CoT file is not valid UTF-8 XML".to_owned())?;
    dispatcher
        .dispatch_tak_cot(xml, now_ts().seconds.max(0) as u64)
        .map_err(|error| format!("dispatch mission CoT: {error}"))
}
