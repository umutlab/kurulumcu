//! Resmi siteden indirme, doğrulama ve çalıştırma.

use crate::catalog::{DirectSource, InstallerKind};
use crate::signature;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const MAX_BYTES: u64 = 1024 * 1024 * 1024;
const FILE_SHARE_READ: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("İndirilemedi: {0}")]
    Http(#[from] ureq::Error),
    #[error("Dosya işlemi başarısız: {0}")]
    Io(#[from] std::io::Error),
    #[error("Dosya 1 GB sınırını aşıyor, indirme durduruldu")]
    TooLarge,
    #[error("İndirme yarıda kesildi, yeniden dene")]
    Incomplete,
    #[error(transparent)]
    Signature(#[from] signature::Error),
    #[error("Durduruldu")]
    Cancelled,
    #[error("Kurulum iptal edildi")]
    CancelledInInstaller,
    #[error("Yönetici izni verilmedi")]
    ElevationDenied,
    #[error("Kurulum programı hata verdi (kod {0})")]
    ExitCode(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Success {
    Done,
    AlreadyCurrent,
    RebootNeeded,
}

/// Doğrulanmış, kurulum bitene kadar yazmaya ve silmeye karşı kilitli dosya.
/// Alanların sırası önemli: önce kilit bırakılır, sonra klasör silinir.
pub struct Verified {
    _lock: File,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

pub fn install(
    source: &DirectSource,
    cancel: &AtomicBool,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<Success, Error> {
    let installer = fetch(source, cancel, progress)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    interpret(launch(source, &installer.path)?)
}

/// İndirir ve doğrular, çalıştırmaz.
pub fn fetch(
    source: &DirectSource,
    cancel: &AtomicBool,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<Verified, Error> {
    let dir = tempfile::Builder::new().prefix("kurulumcu-").tempdir()?;
    // Sunucunun önerdiği dosya adı kullanılmaz.
    let path = resolve(dir.path())?.join(match source.kind {
        InstallerKind::Exe => "kurulum.exe",
        InstallerKind::Msi => "kurulum.msi",
    });
    download(&source.url, &path, cancel, progress)?;
    let lock = lock_file(&path)?;
    signature::verify(&lock, &path, &source.publisher)?;
    Ok(Verified {
        _lock: lock,
        path,
        _dir: dir,
    })
}

/// TEMP bir bağlantı (junction) üzerinden geçiyorsa gerçek yolu verir. Aksi halde bağlantı,
/// doğrulamadan sonra başka bir klasöre çevrilebilirdi.
fn resolve(dir: &Path) -> std::io::Result<PathBuf> {
    let real = dir.canonicalize()?;
    // ShellExecute ve msiexec `\\?\` önekini kabul etmez.
    let plain = real
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .filter(|s| !s.starts_with("UNC"))
        .map(PathBuf::from);
    Ok(plain.unwrap_or(real))
}

/// Doğrulama ile çalıştırma arasında dosyanın değiştirilmesini önler.
fn lock_file(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

fn download(
    url: &str,
    path: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<(), Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(10)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        // Sıkıştırılmış yanıtta boyut bilinmez; ilerleme ve eksik indirme denetimi boyuta dayanır.
        .accept_encoding("")
        .user_agent(concat!("Kurulumcu/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut response = agent.get(url).call()?;
    let total = response.body().content_length();
    if total.is_some_and(|t| t > MAX_BYTES) {
        return Err(Error::TooLarge);
    }
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let done = copy(
        &mut response.body_mut().as_reader(),
        &mut file,
        MAX_BYTES,
        cancel,
        |done| progress(done, total),
    )?;
    if total.is_some_and(|t| t != done) {
        return Err(Error::Incomplete);
    }
    file.sync_all()?;
    Ok(())
}

fn copy(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<u64, Error> {
    let mut buffer = vec![0u8; 128 * 1024];
    let mut done = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            return Ok(done);
        }
        done += n as u64;
        if done > limit {
            return Err(Error::TooLarge);
        }
        writer.write_all(&buffer[..n])?;
        progress(done);
    }
}

fn launch(source: &DirectSource, installer: &Path) -> Result<u32, Error> {
    match source.kind {
        // Yetki isteği exe'nin kendi bildirimine bırakılır; kullanıcıya özel kurulumlar yükseltilmez.
        InstallerKind::Exe => {
            let args = source.silent_args.as_deref().unwrap_or_default();
            run_and_wait(installer, OsStr::new(args), false)
        }
        // /qn modunda msiexec izin penceresi açamaz, bu yüzden baştan yükseltilir.
        InstallerKind::Msi => {
            let mut args = OsString::from("/i \"");
            args.push(installer);
            args.push("\" /qn /norestart");
            run_and_wait(&system_directory()?.join("msiexec.exe"), &args, true)
        }
    }
}

fn system_directory() -> std::io::Result<PathBuf> {
    let mut buffer = [0u16; 260];
    // SAFETY: Tampon ve uzunluğu birbiriyle uyumlu.
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..len])))
}

/// `CreateProcess` yönetici isteyen exe'lerde başarısız olur, `ShellExecuteEx` UAC penceresini açar.
fn run_and_wait(exe: &Path, args: &OsStr, elevate: bool) -> Result<u32, Error> {
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (file, params, verb) = (wide(exe.as_os_str()), wide(args), wide(OsStr::new("runas")));
    let directory = wide(system_directory()?.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: if elevate { verb.as_ptr() } else { null() },
        lpFile: file.as_ptr(),
        lpParameters: params.as_ptr(),
        lpDirectory: directory.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // SAFETY: Bütün metinler null ile biter ve çağrı boyunca yaşar.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let error = std::io::Error::last_os_error();
        return Err(
            if error.raw_os_error() == Some(ERROR_CANCELLED.cast_signed()) {
                Error::ElevationDenied
            } else {
                error.into()
            },
        );
    }
    if info.hProcess.is_null() {
        return Err(std::io::Error::other("kurulum süreci izlenemedi").into());
    }
    // SAFETY: NOCLOSEPROCESS ile gelen tutamacın sahibi biziz; OwnedHandle kapatır.
    let _process = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
    let mut code = 0u32;
    // SAFETY: Tutamaç `_process` sayesinde açık.
    let ok = unsafe {
        WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(info.hProcess, &mut code) != 0
    };
    if ok {
        Ok(code)
    } else {
        Err(std::io::Error::last_os_error().into())
    }
}

fn interpret(code: u32) -> Result<Success, Error> {
    match code {
        0 => Ok(Success::Done),
        1641 | 3010 => Ok(Success::RebootNeeded),
        // ERROR_PRODUCT_VERSION: aynı ya da daha yeni bir sürüm zaten kurulu.
        1638 => Ok(Success::AlreadyCurrent),
        1602 => Err(Error::CancelledInInstaller),
        1223 => Err(Error::ElevationDenied),
        code => Err(Error::ExitCode(code)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static RUN: AtomicBool = AtomicBool::new(false);

    #[test]
    fn plain_http_is_refused() {
        let dir = tempfile::tempdir().expect("klasör");
        let path = dir.path().join("x.exe");
        let result = download("http://example.com/x.exe", &path, &RUN, |_, _| {});
        assert!(matches!(result, Err(Error::Http(_))));
        assert!(!path.exists());
    }

    #[test]
    fn copy_enforces_limit_and_cancel() {
        let mut out = Vec::new();
        assert!(matches!(
            copy(&mut &[0u8; 11][..], &mut out, 10, &RUN, |_| {}),
            Err(Error::TooLarge)
        ));
        out.clear();
        assert!(matches!(
            copy(&mut &[0u8; 10][..], &mut out, 10, &RUN, |_| {}),
            Ok(10)
        ));
        let cancelled = AtomicBool::new(true);
        assert!(matches!(
            copy(&mut &[0u8; 1][..], &mut out, 10, &cancelled, |_| {}),
            Err(Error::Cancelled)
        ));
    }

    #[test]
    fn locked_file_cannot_be_replaced_but_still_runs() {
        let dir = tempfile::tempdir().expect("klasör");
        let path = dir.path().join("kurulum.exe");
        let cmd = system_directory().expect("System32").join("cmd.exe");
        std::fs::copy(cmd, &path).expect("kopyalanmalı");
        let _lock = lock_file(&path).expect("kilitlenmeli");

        assert!(OpenOptions::new().write(true).open(&path).is_err());
        assert!(std::fs::remove_file(&path).is_err());
        assert!(std::fs::rename(&path, dir.path().join("y.exe")).is_err());
        let code = run_and_wait(&path, OsStr::new("/d /c exit 7"), false).expect("çalışmalı");
        assert_eq!(code, 7);
    }

    #[test]
    fn resolved_path_is_plain_and_exists() {
        let dir = tempfile::tempdir().expect("klasör");
        let path = resolve(dir.path()).expect("çözülmeli");
        assert!(path.is_dir());
        assert!(!path.to_string_lossy().starts_with(r"\\"));
    }

    #[test]
    fn exit_codes() {
        assert_eq!(interpret(0).expect("ok"), Success::Done);
        assert_eq!(interpret(3010).expect("ok"), Success::RebootNeeded);
        assert_eq!(interpret(1638).expect("ok"), Success::AlreadyCurrent);
        assert!(matches!(interpret(1602), Err(Error::CancelledInInstaller)));
        assert!(matches!(interpret(1223), Err(Error::ElevationDenied)));
        assert!(matches!(interpret(5), Err(Error::ExitCode(5))));
    }
}
