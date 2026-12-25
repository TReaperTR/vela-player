# Doğrulama kayıtları

Tarih: 25 Aralık 2026 · Sürüm: 1.0.0 · Ortam: Windows 11 Pro x64, AMD RX 6800, %125 ekran ölçeği.

## Otomatik testler

```text
$ cargo test --locked
running 5 tests  (src/core/subtitles.rs birim testleri)                 ... 5 passed; 0 failed
running 31 tests (tests/core_tests.rs entegrasyon testleri)             ... 31 passed; 0 failed
running 0 tests  (doc tests)
```

Kapsam: dosya adı çözümleme, Türkçe/Unicode adlarda güvenli yıl çıkarma, Türkçe slug, SRT/WebVTT/ASS ayrıştırma ve bozuk içerik, UTF-16/Windows-1254 kod çözme, altyazı gecikmesi (+5 sn / −1,5 sn), 30 kısa cue altında kalan uzun cue, ffprobe JSON ayrıştırma, gerçek örnek MKV'den gömülü ve yan altyazı çıkarma (ffmpeg), koleksiyon/bölüm gruplama, devam listesi, "2011–2019" aralığında başlangıç yılı, intro işaretlerinin birleştirilmesi ve önbellek, oynatma bitiş kararı (EOF-durum yarışı ve kısa videolar), büyük İ harfli bölüm adları, 6 altyazı profili + özel ayar, ayar kaydı, UTF-8 BOM toleransı, bozuk/geçersiz kodlu kayıt yedekleme, Cinemeta normalizasyonu, indirme adresi güvenlik kuralları (userinfo/özel IP/port), yönlendirme adımlarının HTTPS/genel ağ doğrulaması, yaygın olmayan dil kodları, örnek koleksiyon bütünlüğü.

Not: GNU/MinGW bağlayıcısı yalnızca bağlantı sırasında `multiple non-default manifests` uyarısı verir (GPUI ile gömülü kaynak manifesti çakışması); işlevi etkilemez. Rust kodunda derleyici uyarısı yoktur.

## Çevrim içi uçtan uca duman testi

`cargo run --example network_smoke` — internet erişiminin açık olduğu bir çalıştırmadan alınan özet:

```text
Cinemeta arama: 7 sonuç
Eşleşme: Game of Thrones (2011–2019) · 73 bölüm kaydı · puan 9.2
Intro işaretleri: [("intro", 445, 544)] · hata: None
Altyazı araması: 59 aday · sağlayıcılar: ["OpenSubtitles (Stremio)"] · notlar: []
  - [Türkçe] 10000000_498955013813654_8406054779926609920_n · stremio
  - [Türkçe] dizimag2.co-fa800aceb414188b8ab53b3a0700597b · stremio
  - [Türkçe] Game of Thrones - 01x01 · stremio
İndirilen altyazı: Türkçe · 10000000_498955013813654_8406054779926609920_n · 84 cue · biçim srt
İlk cue: SubtitleCue { start_ms: 3142, end_ms: 5974, text: "Lannisterlar, Tyrell Hanesi'ne\nsavaş ilan etti." }
ÇEVRİM İÇİ DUMAN TESTİ: PASS
```

Aynı testin ayrı koşularında TheIntroDB 445–544 sn intro işaretini, OpenSubtitles (Stremio aynası) 59 Türkçe/İngilizce adayı döndürdü; indirilen Türkçe altyazı 84 cue olarak ayrıştırıldı. Bu makinedeki ağ erişimi zaman zaman koptuğu için denemeler tekrarlanmıştır; Vela bağlantı kurulamadığında aynı isteği 3 kez dener (HTTP hata yanıtlarını tekrarlamaz), yönlendirmeleri adım adım doğrular ve sonuçsuzlukta panelde açık uyarı gösterir.

## Arayüz ve oynatma kontrolleri (geliştirme derlemesi)

- İlk açılış: 4 yapım / 5 dosyalık örnek koleksiyon otomatik yüklendi; ana sayfa, afiş kartları, detay ekranı ve ayarlar ekranı görsel olarak doğrulandı (`docs/screenshots`).
- Oynatma: `Aurora Protokolü S01E01` mpv ile tam ekran açıldı; H.264 video, 2 ses parçası, 2 gömülü + 1 yan altyazı ve 4 bölüm başlığı (Intro dahil) kullanılabilir durumdaydı.
- Altyazı: gömülü Türkçe altyazı görüntülendi; +1,0 sn gecikme uygulandı ve gecikme göstergesi panel ile alt çubukta göründü; `V` ile yan İngilizce altyazıya geçildi ve metin ekranda doğru görüntülendi.
- Ses: panelden İngilizce parçaya geçildi; seçim ve "şimdi çalan" göstergesi güncellendi.
- İntro: intro aralığında "İntroyu atla" düğmesi belirdi; `I` tuşuyla intro sonuna atlandı.
- Bölüm geçişi: Bölümler panelinden S01B02 seçildi; ikinci bölüm başlığı, süresi ve altyazılarıyla açıldı. Otomatik sonraki bölüm açıkken bölüm sonunda sıradaki bölüme kendiliğinden geçiş ayrı bir koşuda doğrulandı.
- Bitiş: son bölüm bitince mpv kapandı, ilerleme "tamamlandı" olarak kaydedildi ve Vela kütüphaneye döndü.
- Klavye: `?` kısayol paneli, `V` altyazı değiştirme, `I` intro atlama ve `9` / `L` ile konum atlama otomatik girdiyle doğrulandı; oynat/duraklat, ses parçası ve altyazı seçimi fareyle panel düğmelerinden doğrulandı.

## Sürüm paketi

```text
cargo build --release --locked        → Finished `release` profile [optimized]
target\release\vela.exe               → 18,6 MB
dist\Vela-1.0.0-win64.zip             → 136.318.488 bayt (130 MB)
SHA-256                               → B6B86A072DBA1E3F468DB424646D5B653D424B978B11B154DBBFAFB99172695D
GitHub Release                        → https://github.com/TReaperTR/vela-player/releases/tag/v1.0.0
```

Paketlenmiş `dist\Vela\vela.exe`, kullanıcının masaüstünden bağımsız, gizli bir Windows masaüstünde başlatılarak duman testinden geçirildi: süreç ayakta kaldı, `Vela` penceresi oluştu, 5 örnek dosyanın medya bilgileri (H.264, 2 ses, 2 altyazı, 4 bölüm) kaydedildi. Bu paket, ikinci kod incelemesindeki veri yarışı düzeltmelerinden sonra yeniden derlenip GitHub sürümüne yüklendi.
