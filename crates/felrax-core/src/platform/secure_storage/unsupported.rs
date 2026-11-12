//! Fallback behavior when secure credential storage is unavailable.

pub(super) fn protect(_plaintext: &[u8]) -> Result<Vec<u8>, String> {
    Err(format!(
        "Protected profile storage is unavailable on {}",
        std::env::consts::OS
    ))
}

pub(super) fn unprotect(_protected: &[u8]) -> Result<Vec<u8>, String> {
    Err(format!(
        "Protected profile storage is unavailable on {}",
        std::env::consts::OS
    ))
}
