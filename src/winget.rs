//! winget'i bulma, çalıştırma ve çıktısını dilden bağımsız çözme.

use serde::Deserialize;
use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("winget çalıştırılamadı: {0}")]
    Io(#[from] std::io::Error),
    #[error("winget çıktısı okunamadı: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("{0}")]
    Failed(String),
    #[error("Geçersiz paket kimliği: {0}")]
    InvalidId(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Install,
    Upgrade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Success {
    Done,
    AlreadyCurrent,
    RebootNeeded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    pub name: String,
    pub id: String,
    pub current: String,
    pub available: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Upgrades {
    pub list: Vec<Upgrade>,
    /// winget'in kimliğini "…" ile kısalttığı, bu yüzden güncellenemeyen satırlar.
    pub unreadable: usize,
}

#[derive(Debug, Clone)]
pub struct Winget {
    exe: PathBuf,
}

impl Winget {
    /// Tam yol kullanılır: yalnızca "winget" denseydi Windows önce exe'nin durduğu
    /// klasöre (çoğunlukla İndirilenler) bakar ve oraya bırakılmış sahte dosyayı çalıştırırdı.
    pub fn locate() -> Option<Self> {
        let exe = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join(r"Microsoft\WindowsApps\winget.exe");
        // Uygulama takma adı bir yeniden ayrıştırma noktasıdır, `exists()` onu izleyemeyebilir.
        (exe.is_absolute() && exe.symlink_metadata().is_ok()).then_some(Self { exe })
    }

    fn output(&self, args: &[&str]) -> std::io::Result<Output> {
        Command::new(&self.exe)
            .args(args)
            .args(["--accept-source-agreements", "--disable-interactivity"])
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    }

    /// Winget deposundaki bir pakete karşılık gelen kurulu programların kimlikleri.
    pub fn installed(&self) -> Result<HashSet<String>, Error> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("export.json");
        let output = self.output(&["export", "--source", "winget", "-o", path_str(&file)?])?;
        // Eşleşmeyen programlar olduğunda winget uyarı koduyla çıkabilir; belirleyici olan dosyadır.
        match std::fs::read_to_string(&file) {
            Ok(json) => parse_export(&json),
            Err(_) => Err(Error::Failed(describe(exit_code(&output)))),
        }
    }

    pub fn upgrades(&self) -> Result<Upgrades, Error> {
        let output = self.output(&["upgrade", "--source", "winget"])?;
        match exit_code(&output) {
            0 | UPDATE_NOT_APPLICABLE => {
                Ok(parse_upgrades(&String::from_utf8_lossy(&output.stdout)))
            }
            code => Err(Error::Failed(describe(code))),
        }
    }

    pub fn run(&self, action: Action, id: &str) -> Result<Success, Error> {
        if !is_valid_id(id) {
            return Err(Error::InvalidId(id.to_owned()));
        }
        let verb = match action {
            Action::Install => "install",
            Action::Upgrade => "upgrade",
        };
        let output = self.output(&[
            verb,
            "--id",
            id,
            "--exact",
            "--source",
            "winget",
            "--silent",
            "--accept-package-agreements",
        ])?;
        interpret(exit_code(&output))
    }
}

fn path_str(path: &Path) -> Result<&str, Error> {
    path.to_str()
        .ok_or_else(|| Error::Failed("Geçici klasör yolu okunamadı".into()))
}

/// Winget kimliği "Yayıncı.Program" biçimindedir. Seçenek (`-x`) ya da yol gibi
/// yorumlanabilecek hiçbir şey komut satırına geçmez.
pub fn is_valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.contains('.')
        && !id.ends_with('.')
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '+' | '_'))
}

fn parse_export(json: &str) -> Result<HashSet<String>, Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Export {
        #[serde(default)]
        sources: Vec<Source>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Source {
        #[serde(default)]
        packages: Vec<Package>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Package {
        package_identifier: String,
    }

    let export: Export = serde_json::from_str(json.trim_start_matches('\u{feff}'))?;
    Ok(export
        .sources
        .into_iter()
        .flat_map(|s| s.packages)
        .map(|p| p.package_identifier)
        .collect())
}

/// `winget upgrade` yalnızca tablo basar ve başlıkları Windows diline göre değişir.
/// Bu yüzden satırlar sağdan okunur: ..., kimlik, [<] sürüm, yeni sürüm.
fn parse_upgrades(stdout: &str) -> Upgrades {
    let mut in_table = false;
    let mut found = Upgrades::default();
    for line in stdout.lines() {
        // İlerleme göstergesi satır başını \r ile tekrar yazabilir.
        let line = line.rsplit('\r').find(|s| !s.is_empty()).unwrap_or("");
        if line.len() >= 10 && line.chars().all(|c| c == '-') {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        match parse_upgrade_row(line) {
            Some(upgrade) if found.list.iter().any(|u| u.id == upgrade.id) => {}
            Some(upgrade) => found.list.push(upgrade),
            None if line.contains('…') => found.unreadable += 1,
            None => {}
        }
    }
    found
}

fn parse_upgrade_row(line: &str) -> Option<Upgrade> {
    let has_digit = |s: &str| s.chars().any(|c| c.is_ascii_digit());
    let mut tokens = line.split_whitespace().rev().peekable();
    let available = tokens.next()?;
    let current = tokens.next()?;
    let below = tokens.next_if(|t| *t == "<").is_some();
    let id = tokens.next()?;
    let mut name: Vec<_> = tokens.collect();
    name.reverse();
    // Program adı da olmalı; yoksa bu bir tablo satırı değildir.
    (!name.is_empty() && is_valid_id(id) && has_digit(available) && has_digit(current)).then(|| {
        Upgrade {
            name: name.join(" "),
            id: id.to_owned(),
            current: if below {
                format!("< {current}")
            } else {
                current.to_owned()
            },
            available: available.to_owned(),
        }
    })
}

const UPDATE_NOT_APPLICABLE: u32 = 0x8A15_002B;

fn exit_code(output: &Output) -> u32 {
    // Sinyalle sonlanma Windows'ta yoktur, kod her zaman bulunur.
    output.status.code().unwrap_or(-1).cast_unsigned()
}

fn interpret(code: u32) -> Result<Success, Error> {
    match code {
        0 => Ok(Success::Done),
        UPDATE_NOT_APPLICABLE | 0x8A15_0061 | 0x8A15_010D | 0x8A15_010E => {
            Ok(Success::AlreadyCurrent)
        }
        0x8A15_0109 | 0x8A15_010B => Ok(Success::RebootNeeded),
        code => Err(Error::Failed(describe(code))),
    }
}

/// Kodlar: winget-cli deposundaki returnCodes.md.
fn describe(code: u32) -> String {
    let text = match code {
        0x8A15_0008 => "Kurulum dosyası indirilemedi. İnternet bağlantını kontrol et",
        0x8A15_0010 => "Bu bilgisayara uygun kurulum dosyası yok",
        0x8A15_0011 => "Dosyanın özeti beklenenle uyuşmuyor, güvenlik için kurulmadı",
        0x8A15_0014 => "Program winget deposunda bulunamadı",
        0x8A15_0056 => "Bu program yönetici olarak kurulamaz. Kurulumcu'yu normal aç",
        0x8A15_0101 | 0x8A15_0103 | 0x8A15_0111 => "Program açık. Kapatıp yeniden dene",
        0x8A15_0102 => "Başka bir kurulum sürüyor. Bitince yeniden dene",
        0x8A15_0104 | 0x8A15_0110 => "Gerekli bir bileşen kurulamadı",
        0x8A15_0105 => "Diskte yer yok",
        0x8A15_0106 => "Bellek yetersiz. Diğer programları kapatıp yeniden dene",
        0x8A15_0107 => "İnternet bağlantısı yok",
        0x8A15_010A => "Önce bilgisayarı yeniden başlat, sonra tekrar dene",
        0x8A15_010C => "Kurulum iptal edildi",
        0x8A15_010F => "Kurum ilkesi bu kurulumu engelliyor",
        _ => return format!("winget hata verdi (0x{code:08X})"),
    };
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL_OUTPUT: &str = "\
Name                                Id                                     Version        Available
--------------------------------------------------------------------------------------------------------
Google Chrome                       Google.Chrome.EXE                      159.0.8154.108 159.0.8154.113
Unity Hub                           Unity.UnityHub                         < 4.0.4.65535  4.0.4.65535
Visual Studio Derleme Araçları 2022 Microsoft.VisualStudio.2022.BuildTools 17.14.46       17.14.47
WinRAR 7.23 (64 bit)                RARLab.WinRAR                          7.23.0         7.30.0
12 upgrades available.
1 package(s) have version numbers that cannot be determined. Use --include-unknown to see all results.
Installed package is not available from any source: Codex Primary Runtime
";

    #[test]
    fn parses_real_upgrade_table() {
        let Upgrades {
            list: got,
            unreadable,
        } = parse_upgrades(REAL_OUTPUT);
        assert_eq!(unreadable, 0);
        let ids: Vec<_> = got.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "Google.Chrome.EXE",
                "Unity.UnityHub",
                "Microsoft.VisualStudio.2022.BuildTools",
                "RARLab.WinRAR"
            ]
        );
        assert_eq!(got[1].current, "< 4.0.4.65535");
        assert_eq!(got[3].available, "7.30.0");
        assert_eq!(got[3].name, "WinRAR 7.23 (64 bit)");
    }

    #[test]
    fn header_language_and_carriage_returns_do_not_matter() {
        let text = "   - \r   \\ \rAd  Kimlik  Sürüm  Kullanılabilir\r\n--------------------\r\nGit  Git.Git  2.1  2.2\r\n";
        assert_eq!(parse_upgrades(text).list.len(), 1);
    }

    #[test]
    fn truncated_ids_are_counted_and_garbage_is_skipped() {
        let text =
            "--------------------\nUzun  Yayinci.CokUzunKim…  1.0  2.0\n\nTek\nA  -x.y  1  2\n";
        let got = parse_upgrades(text);
        assert!(got.list.is_empty());
        assert_eq!(got.unreadable, 1);
        assert_eq!(parse_upgrades(""), Upgrades::default());
    }

    #[test]
    fn parses_export_and_rejects_broken_json() {
        let json = r#"{"Sources":[{"Packages":[{"PackageIdentifier":"Git.Git"}]}]}"#;
        assert!(parse_export(json).expect("geçerli").contains("Git.Git"));
        assert!(parse_export("{}").expect("boş").is_empty());
        assert!(parse_export("{").is_err());
    }

    #[test]
    fn id_validation_blocks_option_injection() {
        for bad in [
            "", "--all", "-e.x", "a b.c", "..\\x.y", "nodot", "a.b\"", "a.",
        ] {
            assert!(!is_valid_id(bad), "{bad}");
        }
        for good in [
            "Notepad++.Notepad++",
            "7zip.7zip",
            "Microsoft.VCRedist.2015+.x64",
        ] {
            assert!(is_valid_id(good), "{good}");
        }
    }

    #[test]
    fn exit_codes_map_to_outcomes() {
        assert_eq!(interpret(0).expect("ok"), Success::Done);
        assert_eq!(interpret(0x8A15_002B).expect("ok"), Success::AlreadyCurrent);
        assert_eq!(interpret(0x8A15_0109).expect("ok"), Success::RebootNeeded);
        assert!(interpret(0x8A15_0011).is_err());
        let unknown = interpret(0x1234).expect_err("hata").to_string();
        assert!(unknown.contains("0x00001234"));
    }

    /// Gerçek winget ile çalışır: `cargo test -- --ignored`.
    /// Güncel olduğu bilinen kurulu bir paketi "kurmaya" çalışır, sistemde bir şey değiştirmez.
    #[test]
    #[ignore = "winget ve internet gerektirir"]
    fn live_install_of_current_package_changes_nothing() {
        let winget = Winget::locate().expect("winget kurulu olmalı");
        let installed = winget.installed().expect("export");
        let upgrades = winget.upgrades().expect("upgrade");
        let id = ["7zip.7zip", "Git.Git"]
            .into_iter()
            .find(|id| installed.contains(*id) && !upgrades.list.iter().any(|u| u.id == *id))
            .expect("güncel bir paket gerekli");
        assert_eq!(
            winget.run(Action::Install, id).expect("install"),
            Success::AlreadyCurrent
        );
        assert!(winget.run(Action::Install, "Olmayan.Paket123").is_err());
    }
}
