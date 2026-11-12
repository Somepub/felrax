//! Windows secure credential storage.

use std::ptr;
use windows_sys::Win32::{
    Foundation::{GetLastError, HLOCAL, LocalFree},
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

pub(super) fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let input = input_blob(plaintext)?;
    let mut output = OwnedBlob::default();
    let succeeded = unsafe {
        CryptProtectData(
            &input,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            output.as_mut_ptr(),
        )
    };

    finish(succeeded, output, "protect")
}

pub(super) fn unprotect(protected: &[u8]) -> Result<Vec<u8>, String> {
    let input = input_blob(protected)?;
    let mut output = OwnedBlob::default();
    let succeeded = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            output.as_mut_ptr(),
        )
    };

    finish(succeeded, output, "unprotect")
}

fn input_blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, String> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: bytes
            .len()
            .try_into()
            .map_err(|_| "Profile data exceeds the DPAPI size limit".to_owned())?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

fn finish(succeeded: i32, output: OwnedBlob, action: &str) -> Result<Vec<u8>, String> {
    if succeeded == 0 {
        return Err(format!(
            "Windows DPAPI {action} failed with OS error {}",
            unsafe { GetLastError() }
        ));
    }

    output.to_vec()
}

#[derive(Default)]
struct OwnedBlob(CRYPT_INTEGER_BLOB);

impl OwnedBlob {
    fn as_mut_ptr(&mut self) -> *mut CRYPT_INTEGER_BLOB {
        &mut self.0
    }

    fn to_vec(&self) -> Result<Vec<u8>, String> {
        if self.0.cbData == 0 {
            return Ok(Vec::new());
        }
        if self.0.pbData.is_null() {
            return Err("Windows DPAPI returned a null buffer".to_owned());
        }

        Ok(unsafe { std::slice::from_raw_parts(self.0.pbData, self.0.cbData as usize).to_vec() })
    }
}

impl Drop for OwnedBlob {
    fn drop(&mut self) {
        if !self.0.pbData.is_null() {
            unsafe {
                LocalFree(self.0.pbData as HLOCAL);
            }
            self.0 = CRYPT_INTEGER_BLOB::default();
        }
    }
}
