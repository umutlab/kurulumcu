# Kurulumcu: tasarım

**Amaç:** Format sonrası gereken programları tek arayüzden seçip tek tıkla kurmak, sonra da güncel tutmak. Açık kaynak (MIT), Türkçe, taşınabilir tek `.exe`.

**Kapsam dışı:** Lisanssız yazılım, telemetri, reklam, zamanlanmış görev, komut satırı modu, liste dışa/içe aktarma.

## Yaklaşımlar

| Yaklaşım | Artı | Eksi |
|---|---|---|
| **Rust + egui (seçilen)** | Tek dosya, bağımlılık yok, hızlı açılış | Görünüm Windows'a özgü değil |
| Rust + Tauri | HTML/CSS arayüz | WebView2 gerekir, daha çok bellek |
| Yalnızca komut satırı | En küçük | Tıklayarak seçim yok |

## Kararlar

- Çizim `wgpu` ile yapılır. Ekran kartı sürücüsü olmayan yeni kurulumda DirectX 12 WARP yazılım çizimi kullanılabilir; OpenGL 2+ ise bulunmayabilir.
- C çalışma zamanı statik bağlanır, yeni kurulumda VC++ paketi yoktur.
- Kurulu programlar `winget export` JSON çıktısından okunur (dilden bağımsız).
- Güncellemeler `winget upgrade` tablosundan sağdan sola ayrıştırılır; başlık metnine bakılmaz.
- Katalog derleme sırasında exe'ye gömülür, dışarıdan değiştirilemez.
- Programlar sırayla kurulur; Windows Installer aynı anda iki kuruluma izin vermez.

## Resmi site güvenlik zinciri

1. Yalnızca HTTPS, yönlendirmeler dahil. En çok 10 yönlendirme, 1 GB sınırı.
2. Dosya rastgele adlı yeni bir geçici klasöre, sabit adla yazılır. Sunucunun verdiği ad kullanılmaz.
3. Dosya yazmaya ve silmeye karşı kilitlenir, kilit kurulum bitene kadar tutulur.
4. Authenticode imzası ve iptal durumu `WinVerifyTrust` ile doğrulanır.
5. İmzalayan ad, katalogdaki yayıncıyla birebir karşılaştırılır.
6. Hepsi geçerse çalıştırılır. Aksi halde dosya silinir ve neden gösterilir.
