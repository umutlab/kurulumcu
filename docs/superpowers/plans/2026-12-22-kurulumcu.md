# Kurulumcu uygulama planı

**Spec:** ../specs/2026-12-22-kurulumcu-design.md

| Dosya | Sorumluluk | Testle kanıtlanan |
|---|---|---|
| `catalog/apps.json`, `src/catalog.rs` | Program ve profil verisi, Türkçe arama | Kimlikler tekil, adresler HTTPS, profiller geçerli programlara işaret ediyor |
| `src/winget.rs` | winget'i bulma, çalıştırma, çıktı ve hata kodu çözme | Gerçek çıktı örneği, "<" sürümler, kesilmiş kimlik, bozuk JSON |
| `src/signature.rs` | Authenticode ve yayıncı doğrulama | İmzasız, bozulmuş ve yanlış yayıncılı dosya reddi |
| `src/direct.rs` | İndirme, kilitleme, çalıştırma | HTTP reddi, kilitli dosyaya yazılamaması, çıkış kodları |
| `src/queue.rs` | Sıralı iş kuyruğu, durdurma | Hata sonrası devam, durdurunca kalanların atlanması |
| `src/ui.rs`, `src/theme.rs` | Arayüz | Çalıştırıp gözle kontrol |

## Gözden kaçabilecek durumlar

- winget hiç yok: açıklama göster, resmi site kaynağı çalışmaya devam etsin.
- UAC reddedildi: program "iptal edildi" olsun, kuyruk sürsün.
- İnternet yok: anlaşılır hata.
- Program zaten kurulu: hata değil, "zaten güncel".
- Kurulum sürerken pencere kapatma: sor.
