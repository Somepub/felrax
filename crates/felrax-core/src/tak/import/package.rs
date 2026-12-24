//! Extraction and validation of TAK package files.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

pub(crate) const MAX_NESTING: usize = 2;
const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Files {
    entries: BTreeMap<String, Vec<u8>>,
    total: u64,
}

impl Files {
    pub(crate) fn read(bytes: &[u8]) -> Result<Self, ReadError> {
        let mut files = Files::default();
        files.read_zip(bytes, "", 0)?;
        Ok(files)
    }

    fn read_zip(&mut self, bytes: &[u8], prefix: &str, depth: usize) -> Result<(), ReadError> {
        let mut archive =
            zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| ReadError::NotZip)?;
        for index in 0..archive.len() {
            let mut entry = match archive.by_index(index) {
                Ok(entry) => entry,
                Err(_) => continue,
            };
            if entry.is_dir() {
                continue;
            }
            let Ok(name) = entry.name() else {
                continue;
            };
            let path = format!("{}{}", prefix, name);
            let lower = path.to_ascii_lowercase();
            let nested = lower.ends_with(".zip");
            if !(nested || Self::wanted(&lower)) {
                continue;
            }
            if nested && depth >= MAX_NESTING {
                continue;
            }
            if entry.size() > MAX_ENTRY_BYTES {
                return Err(ReadError::TooLarge);
            }

            let mut data = Vec::with_capacity(entry.size() as usize);
            let read = (&mut entry)
                .take(MAX_ENTRY_BYTES + 1)
                .read_to_end(&mut data)
                .map_err(|_| ReadError::NotZip)?;
            if read as u64 > MAX_ENTRY_BYTES {
                return Err(ReadError::TooLarge);
            }
            self.total += read as u64;
            if self.total > MAX_TOTAL_BYTES {
                return Err(ReadError::TooLarge);
            }

            if nested {
                match self.read_zip(&data, &format!("{}/", path), depth + 1) {
                    Ok(()) | Err(ReadError::NotZip) => {}
                    Err(err) => return Err(err),
                }
            } else {
                self.entries.insert(path, data);
            }
        }
        Ok(())
    }

    pub(crate) fn with_extension<'a>(
        &'a self,
        extension: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a [u8])> {
        self.entries
            .iter()
            .filter(move |(path, _)| path.to_ascii_lowercase().ends_with(extension))
            .map(|(path, data)| (path.as_str(), data.as_slice()))
    }

    pub(crate) fn find(&self, location: &str) -> Option<(String, &[u8])> {
        let wanted = Self::basename(location);
        if wanted.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .find(|(path, _)| Self::basename(path) == wanted)
            .map(|(path, data)| (Self::basename(path), data.as_slice()))
    }

    fn wanted(lower_path: &str) -> bool {
        [".pref", ".p12", ".pfx"]
            .iter()
            .any(|extension| lower_path.ends_with(extension))
    }

    fn basename(path: &str) -> String {
        path.replace('\\', "/")
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    }
}

pub(crate) enum ReadError {
    NotZip,
    TooLarge,
}
