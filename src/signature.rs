//! Authenticode doğrulaması: imza geçerli mi ve beklenen yayıncıya mı ait?

use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CERT_E_REVOCATION_FAILURE, CRYPT_E_REVOCATION_OFFLINE, TRUST_E_NOSIGNATURE,
};
use windows_sys::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
};
use windows_sys::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CHOICE_FILE, WTD_DISABLE_MD2_MD4, WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
    WTD_REVOKE_WHOLECHAIN, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
    WinVerifyTrust,
};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("Dosya imzasız, güvenlik için çalıştırılmadı")]
    Unsigned,
    #[error("Sertifikanın iptal durumu denetlenemedi. İnternet bağlantını kontrol et")]
    RevocationUnknown,
    #[error("Dijital imza geçersiz (0x{0:08X}), güvenlik için çalıştırılmadı")]
    Invalid(u32),
    #[error("Dosyayı \"{found}\" imzalamış, \"{expected}\" bekleniyordu. Çalıştırılmadı")]
    WrongPublisher { expected: String, found: String },
}

/// `file`, `path` konumundaki dosyanın açık tutamacıdır. Doğrulama tutamaç üzerinden
/// yapılır; çağıran, dosyayı yazmaya karşı kilitli tutmalıdır.
pub fn verify(file: &File, path: &Path, expected_publisher: &str) -> Result<(), Error> {
    let found = signer(file, path)?;
    if found == expected_publisher {
        Ok(())
    } else {
        Err(Error::WrongPublisher {
            expected: expected_publisher.to_owned(),
            found,
        })
    }
}

/// İmzayı doğrular ve imzalayanın adını döndürür.
pub fn signer(file: &File, path: &Path) -> Result<String, Error> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: wide.as_ptr(),
        hFile: file.as_raw_handle(),
        pgKnownSubject: null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;

    // SAFETY: `data`, `file_info` ve `wide` çağrı boyunca yaşar, boyut alanları doğrudur.
    let status = unsafe { WinVerifyTrust(null_mut(), &mut action, (&raw mut data).cast()) };
    let result = match status {
        // SAFETY: Doğrulama başarılı, durum verisi aşağıdaki CLOSE çağrısına kadar geçerli.
        0 => unsafe { signer_name(&data) }.ok_or(Error::Unsigned),
        TRUST_E_NOSIGNATURE => Err(Error::Unsigned),
        CERT_E_REVOCATION_FAILURE | CRYPT_E_REVOCATION_OFFLINE => Err(Error::RevocationUnknown),
        other => Err(Error::Invalid(other.cast_unsigned())),
    };

    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: Aynı `data` ile açılan durum verisi serbest bırakılıyor.
    unsafe { WinVerifyTrust(null_mut(), &mut action, (&raw mut data).cast()) };
    result
}

/// # Safety
/// `data`, başarılı bir `WTD_STATEACTION_VERIFY` çağrısından gelmeli ve henüz kapatılmamış olmalı.
unsafe fn signer_name(data: &WINTRUST_DATA) -> Option<String> {
    // SAFETY: Her işaretçi kullanılmadan önce null denetiminden geçer; ömürleri `data` durumuna bağlı.
    unsafe {
        let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
        if signer.is_null() {
            return None;
        }
        let cert = WTHelperGetProvCertFromChain(signer, 0);
        if cert.is_null() || (*cert).pCert.is_null() {
            return None;
        }
        cert_name((*cert).pCert)
    }
}

/// # Safety
/// `cert` geçerli bir sertifika bağlamı olmalı.
unsafe fn cert_name(cert: *const CERT_CONTEXT) -> Option<String> {
    let get = |buffer: *mut u16, len: u32| {
        // SAFETY: `cert` geçerli, `buffer` ya null ya da `len` elemanlık bir alan.
        unsafe { CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, null(), buffer, len) }
    };
    let len = get(null_mut(), 0);
    let mut buffer = vec![0u16; len as usize];
    let written = get(buffer.as_mut_ptr(), len) as usize;
    // Dönen uzunluk sondaki null karakteri içerir; yalnızca null ise ad yoktur.
    (written > 1).then(|| String::from_utf16_lossy(&buffer[..written - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn check(path: &Path) -> Result<String, Error> {
        signer(&File::open(path).expect("dosya açılmalı"), path)
    }

    /// Her Windows 10/11'de bulunan, imzası dosyanın içine gömülü bir Microsoft exe'si.
    fn signed_file() -> PathBuf {
        PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot")).join("explorer.exe")
    }

    #[test]
    fn accepts_expected_publisher_only() {
        let path = signed_file();
        let file = File::open(&path).expect("dosya açılmalı");
        let name = signer(&file, &path).expect("explorer.exe imzalı olmalı");
        assert!(name.starts_with("Microsoft"), "{name}");
        assert_eq!(verify(&file, &path, &name), Ok(()));
        assert!(matches!(
            verify(&file, &path, "Valve Corp."),
            Err(Error::WrongPublisher { .. })
        ));
    }

    #[test]
    fn rejects_unsigned_file() {
        let own_exe = std::env::current_exe().expect("test exe");
        assert_eq!(check(&own_exe), Err(Error::Unsigned));
    }

    #[test]
    fn rejects_tampered_file() {
        let dir = tempfile::tempdir().expect("geçici klasör");
        let copy = dir.path().join("bozuk.exe");
        let mut bytes = std::fs::read(signed_file()).expect("okunmalı");
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xFF;
        std::fs::write(&copy, bytes).expect("yazılmalı");
        assert!(check(&copy).is_err());
    }
}
