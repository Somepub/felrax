#[cfg(target_os = "windows")]
pub fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::{
        Foundation::{GetLastError, LocalFree},
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData},
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plaintext
            .len()
            .try_into()
            .map_err(|_| "Profile is too large to protect".to_owned())?,
        pbData: plaintext.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(format!("Windows DPAPI protection failed: {}", unsafe {
            GetLastError()
        }));
    }
    let protected =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(output.pbData as _);
    }
    Ok(protected)
}

#[cfg(target_os = "windows")]
pub fn unprotect(protected: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::{
        Foundation::{GetLastError, LocalFree},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
        },
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: protected
            .len()
            .try_into()
            .map_err(|_| "Protected profile is too large".to_owned())?,
        pbData: protected.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(format!("Windows DPAPI unprotect failed: {}", unsafe {
            GetLastError()
        }));
    }
    let plaintext =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(output.pbData as _);
    }
    Ok(plaintext)
}

#[cfg(target_os = "android")]
pub fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    call_android("protectProfile", plaintext)
}

#[cfg(target_os = "android")]
pub fn unprotect(protected: &[u8]) -> Result<Vec<u8>, String> {
    call_android("unprotectProfile", protected)
}

#[cfg(target_os = "android")]
fn call_android(method: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    use jni::objects::{JByteArray, JObject, JValue};

    crate::platform::jni::with_activity(|env, activity| {
        let input = env
            .byte_array_from_slice(bytes)
            .map_err(|error| format!("{method}: unable to allocate input: {error:?}"))?;
        let input_object = JObject::from(input);
        let output = env
            .call_method(activity, method, "([B)[B", &[JValue::Object(&input_object)])
            .map_err(|error| format!("{method} failed: {error:?}"))?
            .l()
            .map_err(|error| format!("{method} returned invalid data: {error:?}"))?;
        env.convert_byte_array(JByteArray::from(output))
            .map_err(|error| format!("{method}: unable to read output: {error:?}"))
    })
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub fn protect(_plaintext: &[u8]) -> Result<Vec<u8>, String> {
    Err("Platform-protected profile storage is unavailable on this OS".to_owned())
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub fn unprotect(_protected: &[u8]) -> Result<Vec<u8>, String> {
    Err("Platform-protected profile storage is unavailable on this OS".to_owned())
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip_and_tamper_rejection() {
        let plaintext = b"felrax protected profile test";
        let protected = protect(plaintext).expect("DPAPI should protect data");
        assert_ne!(protected, plaintext);
        assert_eq!(
            unprotect(&protected).expect("DPAPI should unprotect data"),
            plaintext
        );

        let last = protected.len() - 1;
        let mut tampered = protected;
        tampered[last] ^= 1;
        assert!(unprotect(&tampered).is_err());
    }
}
