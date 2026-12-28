//! Checks the Authenticode digital signature using Windows itself.

use std::{fs::File, os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle}, path::Path, ptr};
use windows_sys::Win32::Security::{Cryptography::*, WinTrust::*};

/// Opens the file so that nobody can change or swap it until it is closed,
/// and checks the signature. Keep the returned File while the installer runs.
pub fn verify(path: &Path, publisher: &str) -> Result<File, String> {
    const SHARE_READ: u32 = 1;
    let file = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(path).map_err(|e| e.to_string())?;
    let signer = signer(path, &file)?;
    if signer != publisher {
        return Err(format!("Different publisher: {signer}, expected {publisher}"));
    }
    Ok(file)
}

fn signer(path: &Path, file: &File) -> Result<String, String> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: all pointers stay valid until the state is closed at the end of the block.
    unsafe {
        let mut info: WINTRUST_FILE_INFO = std::mem::zeroed();
        info.cbStruct = size_of::<WINTRUST_FILE_INFO>() as u32;
        info.pcwszFilePath = wide.as_ptr();
        info.hFile = file.as_raw_handle() as _;

        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_WHOLECHAIN;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut info;
        data.dwStateAction = WTD_STATEACTION_VERIFY;

        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let status = WinVerifyTrust(ptr::null_mut(), &mut action, &mut data as *mut _ as *mut _);
        let result = if status == 0 {
            organization(data.hWVTStateData).ok_or_else(|| "Could not read the publisher".to_string())
        } else {
            Err(format!("Invalid signature (0x{:08X})", status as u32))
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(ptr::null_mut(), &mut action, &mut data as *mut _ as *mut _);
        result
    }
}

/// The O (organization) field of the certificate that signed the file.
unsafe fn organization(state: windows_sys::Win32::Foundation::HANDLE) -> Option<String> {
    let prov = WTHelperProvDataFromStateData(state);
    if prov.is_null() { return None; }
    let sgnr = WTHelperGetProvSignerFromChain(prov, 0, 0, 0);
    if sgnr.is_null() { return None; }
    let cert = WTHelperGetProvCertFromChain(sgnr, 0);
    if cert.is_null() || (*cert).pCert.is_null() { return None; }
    let oid = b"2.5.4.10\0";
    let mut buf = [0u16; 256];
    let n = CertGetNameStringW((*cert).pCert, CERT_NAME_ATTR_TYPE, 0, oid.as_ptr() as _, buf.as_mut_ptr(), buf.len() as u32);
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}
