# Katkı

## Program eklemek

`catalog/apps.json` dosyasına bir kayıt ekle:

```json
{
  "id": "ornek",
  "name": "Örnek Program",
  "category": "arac",
  "description": "Ne işe yaradığını anlatan kısa bir cümle",
  "homepage": "https://ornek.com/",
  "winget": "Yayinci.Program"
}
```

winget kimliğini doğrula:

```powershell
winget show --id Yayinci.Program --exact --source winget
```

### Resmi site kaynağı (isteğe bağlı)

```json
"direct": {
  "url": "https://ornek.com/latest/setup.exe",
  "kind": "exe",
  "publisher": "Ornek Yazilim A.S.",
  "silent_args": "/S"
}
```

- `url` üreticinin kendi alan adında olmalı ve her zaman son sürümü vermeli.
- `publisher`, dosyanın dijital imzasındaki addır. İmzasız programlar kabul edilmez.
- `silent_args` bilinmiyorsa `null` yaz, kurulum penceresi açılır. `msi` için bu alanı ekleme.

Kaynağı indirip imzasını denetle (program çalıştırılmaz):

```powershell
cargo run --release --example dogrula -- ornek
```

Lisanssız yazılım, crack ya da üreticisi dışında bir siteden dosya veren kaynaklar kabul edilmez.

## Göndermeden önce

```powershell
cargo fmt --check
```

```powershell
cargo clippy --all-targets -- -D warnings
```

```powershell
cargo test
```
