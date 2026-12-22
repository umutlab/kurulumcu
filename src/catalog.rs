//! Exe'ye gömülü program kataloğu ve Türkçe arama.

use serde::Deserialize;

const CATALOG_JSON: &str = include_str!("../catalog/apps.json");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub categories: Vec<Category>,
    pub profiles: Vec<Profile>,
    pub apps: Vec<App>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub apps: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub homepage: String,
    pub winget: String,
    /// Aynı programın winget'te göründüğü diğer kimlikler. Yalnızca "kurulu mu" kontrolünde kullanılır.
    #[serde(default)]
    pub winget_aliases: Vec<String>,
    pub direct: Option<DirectSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectSource {
    pub url: String,
    pub kind: InstallerKind,
    /// Authenticode sertifikasındaki ad. Birebir eşleşmezse dosya çalıştırılmaz.
    pub publisher: String,
    /// `None` ise kurulum penceresi açılır, kullanıcı elle ilerler. MSI'da kullanılmaz.
    pub silent_args: Option<String>,
}

impl DirectSource {
    pub fn is_silent(&self) -> bool {
        self.kind == InstallerKind::Msi || self.silent_args.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallerKind {
    Exe,
    Msi,
}

impl Catalog {
    pub fn embedded() -> Result<Self, serde_json::Error> {
        serde_json::from_str(CATALOG_JSON)
    }
}

impl App {
    /// `needle` önceden [`fold`] edilmiş olmalı.
    pub fn matches(&self, needle: &str) -> bool {
        [&self.name, &self.description, &self.winget]
            .iter()
            .any(|field| fold(field).contains(needle))
    }

    pub fn is_known_as(&self, winget_id: &str) -> bool {
        std::iter::once(&self.winget)
            .chain(&self.winget_aliases)
            .any(|id| id.eq_ignore_ascii_case(winget_id))
    }
}

/// Aramada büyük/küçük harf ve Türkçe karakter farkını yok sayar: "İletişim" = "iletisim".
pub fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'İ' | 'I' | 'ı' => 'i',
            'Ş' | 'ş' => 's',
            'Ğ' | 'ğ' => 'g',
            'Ü' | 'ü' => 'u',
            'Ö' | 'ö' => 'o',
            'Ç' | 'ç' => 'c',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn catalog() -> Catalog {
        Catalog::embedded().expect("katalog geçerli JSON olmalı")
    }

    #[test]
    fn ids_are_unique() {
        let catalog = catalog();
        let mut seen = HashSet::new();
        for app in &catalog.apps {
            assert!(seen.insert(&app.id), "yinelenen id: {}", app.id);
        }
        let mut seen = HashSet::new();
        for id in catalog
            .apps
            .iter()
            .flat_map(|a| std::iter::once(&a.winget).chain(&a.winget_aliases))
        {
            assert!(
                seen.insert(id.to_ascii_lowercase()),
                "yinelenen winget: {id}"
            );
        }
    }

    #[test]
    fn references_resolve() {
        let catalog = catalog();
        let ids: HashSet<_> = catalog.apps.iter().map(|a| &a.id).collect();
        let categories: HashSet<_> = catalog.categories.iter().map(|c| &c.id).collect();
        for app in &catalog.apps {
            assert!(categories.contains(&app.category), "{}", app.id);
        }
        for profile in &catalog.profiles {
            for id in &profile.apps {
                assert!(ids.contains(id), "{}: {id}", profile.name);
            }
        }
    }

    #[test]
    fn winget_ids_cannot_be_read_as_options() {
        for app in &catalog().apps {
            assert!(crate::winget::is_valid_id(&app.winget), "{}", app.winget);
        }
    }

    #[test]
    fn urls_are_plain_https() {
        for app in &catalog().apps {
            let direct = app.direct.iter().map(|d| &d.url);
            for raw in std::iter::once(&app.homepage).chain(direct) {
                let url = url::Url::parse(raw).expect("geçerli adres");
                assert_eq!(url.scheme(), "https", "{raw}");
                assert!(url.domain().is_some(), "alan adı olmalı: {raw}");
                assert!(url.username().is_empty() && url.password().is_none());
            }
            if let Some(direct) = &app.direct {
                assert!(!direct.publisher.trim().is_empty(), "{}", app.id);
            }
        }
    }

    #[test]
    fn search_ignores_turkish_letters_and_case() {
        assert_eq!(fold("İLETİŞİM ığüöç"), "iletisim iguoc");
        let catalog = catalog();
        let find = |q: &str| {
            let q = fold(q);
            catalog.apps.iter().any(|a| a.matches(&q))
        };
        assert!(find("TARAYICI"));
        assert!(find("tarayıcı"));
        assert!(!find("böyle bir program yok"));
    }
}
