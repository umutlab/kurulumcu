# Kurulumcu

Format sonrası ihtiyacın olan programları tek listeden seç, tek tıkla kur, sonra da güncel tut. Windows 10 ve 11 için, Rust ile yazıldı, açık kaynak.

![Kurulumcu ekranı](assets/ekran.png)

*In short: a small, portable Windows app (Turkish UI) that installs and updates your programs after a clean install, through winget or straight from the vendor's site with signature checks.*

## Neler yapar?

- **134 program, 10 kategori:** tarayıcılar, oyun platformları, geliştirici araçları, iletişim, medya, ofis, tasarım, sistem araçları, güvenlik ve Windows bileşenleri.
- **Hazır profiller:** Günlük, Oyuncu, Geliştirici, Öğrenci, İçerik üretici. Kurulu olanları atlar, eksikleri işaretler.
- **İki kaynak:** winget ya da 27 program için doğrudan üreticinin sitesi.
- **Güncelleme:** winget'in tanıdığı bütün kurulu programları listeler, seçtiklerini günceller.
- **Sırayla ve sessizce kurar:** Bir program hata verirse diğerleri devam eder, hatanın nedeni satırında yazar.
- **Taşınabilir:** Tek `.exe`. Kurulum istemez, veri toplamaz.

## Kullanım

1. [Sürümler](../../releases) sayfasından `kurulumcu.exe` dosyasını indir ve aç.
2. Bir profil seç ya da programları tek tek işaretle.
3. Sağ alttaki **kur** düğmesine bas.

Bilmen gerekenler:

- Yönetici izni isteyen programlarda Windows onay penceresi açılır.
- winget ile kurarken programların lisans sözleşmelerini kabul etmiş olursun.
- GOG Galaxy, Battle.net ve Minecraft resmi siteden kurulurken kendi pencerelerini açar.
- `kurulumcu.exe` kod imzalama sertifikasıyla imzalı değil, bu yüzden SmartScreen uyarı gösterebilir. Dosyanın bu depoda derlendiğini şöyle doğrulayabilirsin: `gh attestation verify kurulumcu.exe --repo umutlab/kurulumcu`

## Güvenlik

Resmi siteden inen her dosya çalıştırılmadan önce şu adımlardan geçer:

1. Bağlantı ve bütün yönlendirmeler HTTPS olmak zorunda.
2. Dosya, kurulum bitene kadar değiştirilmeye karşı kilitlenir.
3. Windows dijital imzayı ve sertifikanın iptal durumunu denetler.
4. İmzalayan ad, katalogdaki yayıncıyla birebir aynı olmalı.

Biri tutmazsa dosya çalıştırılmaz ve silinir. winget kurulumlarında dosya özetini winget denetler. Açık bildirmek için [SECURITY.md](SECURITY.md) dosyasına bak.

## Kaynaktan derleme

[Rust](https://rustup.rs) ve Visual Studio C++ derleme araçları gerekir.

```powershell
cargo build --release
```

Program `target\release\kurulumcu.exe` olarak oluşur. Yeni program eklemek için [CONTRIBUTING.md](CONTRIBUTING.md) dosyasına bak.

## Lisans

[MIT](LICENSE). Program adları ve markalar sahiplerine aittir. Kurulumcu bu şirketlerle bağlantılı değildir.
