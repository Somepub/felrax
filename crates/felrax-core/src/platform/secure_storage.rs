//! Platform credential storage implementations.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(any(target_os = "android", target_os = "linux", target_os = "windows")))]
mod unsupported;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "android")]
use android as backend;

#[cfg(target_os = "linux")]
use linux as backend;

#[cfg(not(any(target_os = "android", target_os = "linux", target_os = "windows")))]
use unsupported as backend;

#[cfg(target_os = "windows")]
use windows as backend;

#[cfg(all(target_os = "linux", feature = "flathub"))]
pub use linux::portal::prepare_profile;

pub fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    backend::protect(plaintext)
}

pub fn unprotect(protected: &[u8]) -> Result<Vec<u8>, String> {
    backend::unprotect(protected)
}

#[cfg(all(test, any(target_os = "windows", target_os = "linux")))]
mod tests {
    use super::{protect, unprotect};

    #[test]
    fn round_trip() {
        let plaintext = b"felrax protected profile test";
        let protected = protect(plaintext).unwrap();

        assert_ne!(protected, plaintext);
        assert_eq!(unprotect(&protected).unwrap(), plaintext);
    }

    #[test]
    fn rejects_tampering() {
        let mut protected = protect(b"felrax protected profile test").unwrap();
        *protected.last_mut().unwrap() ^= 1;

        assert!(unprotect(&protected).is_err());
    }
}
