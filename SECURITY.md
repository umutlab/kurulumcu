# Güvenlik

Açıkları herkese açık bir issue olarak yazma. GitHub'da bu deponun **Security** sekmesinden **Report a vulnerability** ile özel olarak bildir.

Özellikle önemli olanlar: imza ya da yayıncı denetimini atlatma, doğrulanan dosyanın çalıştırılmadan önce değiştirilebilmesi, komut satırına argüman sızdırma ve katalogda üreticisine ait olmayan adresler.

## Bilinen sınırlar

- İndirilen dosya kullanıcının geçici klasöründe durur. Bilgisayarda aynı kullanıcıyla **zaten çalışan** bir zararlı yazılım o klasöre dosya ekleyebilir ve yönetici izni alan bir kurulumu kötüye kullanmayı deneyebilir. Dosya kilidi bunu zorlaştırır ama tamamen önlemez.
- Yayıncı denetimi sertifikadaki ada bakar. Aynı yayıncının imzaladığı eski bir dosya da denetimden geçer.

Yalnızca son sürüm desteklenir.
