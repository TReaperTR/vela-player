# Vela

**Rust + GPUI ile yazılmış, cam berraklığında sade bir masaüstü video oynatıcı.**

Vela; büyük MKV/MP4 arşivlerini dönüştürmeden, donanım hızlandırmalı **mpv** motoruyla oynatır. Gömülü ve dış altyazılar, internetten altyazı indirme, ses parçası seçimi, intro atlama, altyazı gecikmesi ve Netflix / Prime Video / Apple TV+ tarzı görünüm profilleri tek yerde toplanır.

![Vela ana sayfa](docs/screenshots/01-ana-sayfa.png)

## Öne çıkanlar

- **Büyük dosyalar için doğrudan oynatma:** 70 GB'lık bir MKV bile kopyalanmaz, dönüştürülmez; mpv dosyayı yerinden, donanım hızlandırmalı olarak açar. `--cache=yes`, 512 MiB ön okuma ve 30 saniyelik tampon ile ağır dosyalarda akıcı gezinme sağlanır.
- **Çoklu ses parçası:** AC-3, DTS, TrueHD, AAC, FLAC ve daha fazlası mpv tarafından doğrudan çalınır. Türkçe/İngilizce tercihine göre varsayılan parça seçilir; oynatma sırasında anında değiştirilir.
- **Altyazı merkezi:**
  - Gömülü metin altyazıları (SRT, ASS/SSA, WebVTT, MP4 metin) listeden seçilebilir.
  - Video ile aynı klasörde duran `.tr.srt`, `.en.forced.vtt` gibi yan altyazılar otomatik bulunur.
  - **OpenSubtitles (Stremio aynası)** üzerinden anahtar gerekmeden Türkçe + İngilizce (veya tüm diller) altyazı aranır, indirilen altyazı kütüphaneye kaydedilir.
  - İsteğe bağlı **OpenSubtitles resmî API** desteği (`OPENSUBTITLES_API_KEY`).
  - **Altyazı gecikmesi:** −5 / −0,5 / −0,1 / +0,1 / +0,5 / +5 sn düğmeleri ve `[` `]` tuşları. Pozitif değer altyazıyı geciktirir, negatif değer erken gösterir.
- **Görünüm profilleri:** Netflix, Prime Video, Apple TV+, Sinema, Yüksek Kontrast ve Sade. Boyut, kontur, gölge, zemin saydamlığı, konum, genişlik, renk, büyük harf ve özel ayarlar canlı önizlemeli olarak değiştirilebilir; seçim kalıcıdır.
- **Intro / kapanış atlama:** MKV bölüm adlarından (`Intro`, `Jenerik`, `Kapanış`…) otomatik işaret çıkarılır. Cinemeta ile eşleştirilen dizi/filmlerde **TheIntroDB** üzerinden çevrim içi intro ve kapanış verisi alınır ve 24 saat önbelleklenir. "İntroyu atla" düğmesi veya `I` tuşu; istenirse otomatik atlama.
- **Metadata eşleştirme:** Stremio'nun açık kataloğu **Cinemeta** ile afiş, arka plan, özet, tür, puan, oyuncular ve bölüm adları çekilir. Eşleştirme yapılan yapımlar için çevrim içi altyazı ve intro verisi de açılır.
- **Klavye odaklı kullanım:** Oynat/duraklat, ileri/geri sarma, ses, sessiz, tam ekran, altyazı aç/kapa, altyazı/ses değiştirme, gecikme, bölüm geçişi ve yüzdeye atlama.
- **Sade cam arayüz:** Yarı saydam koyu paneller, ince ışık kenarları, yumuşak gölgeler ve özgün vektör afişler. İlk açılışta 4 yapımlık özgün bir örnek koleksiyon hazır gelir; tek tıkla kaldırılabilir/geri yüklenebilir.

| Detay ekranı | Oynatıcı |
| --- | --- |
| ![Detay ekranı](docs/screenshots/02-detay.png) | ![Oynatıcı](docs/screenshots/03-oynatici.png) |

## İndir ve çalıştır

1. GitHub **Releases** bölümünden ([v1.0.0](https://github.com/TReaperTR/vela-player/releases/tag/v1.0.0)) `Vela-1.0.0-win64.zip` dosyasını indirin.
2. Klasöre çıkarın ve `vela.exe` dosyasını çift tıklayın. Kurulum gerekmez.
3. İlk açılışta örnek koleksiyon yüklenir. Kendi arşiviniz için **Klasör ekle** veya **Dosya ekle** düğmesini kullanın.

> Uygulama imzasız olduğu için Windows SmartScreen ilk çalıştırmada uyarabilir: **Daha fazla bilgi → Yine de çalıştır**.

### Kullanım

- **Kitaplık:** Klasör eklediğinizde alt klasörler taranır; dizi bölümleri `S01E02`, `1x02`, `1. Sezon 2. Bölüm` gibi adlandırmalardan otomatik gruplanır. Filmler ve diziler afişli kartlar hâlinde listelenir.
- **Eşleştirme:** Bir yapımın afiş/özet/bölüm adlarını ve çevrim içi intro/altyazı desteğini açmak için kartına tıklayıp **Cinemeta ile eşleştir** deyin.
- **Oynatma:** Karttaki **Oynat** düğmesi yarım kalan bölümü kaldığı yerden açar. Oynatıcı tam ekran açılır; fareyi oynatınca kontroller görünür, 2,8 saniye sonra kendiliğinden gizlenir.
- **Geri dönüş:** `Esc` önce tam ekrandan çıkarır, ikinci basışta kütüphaneye döner. İlerleme her 5 saniyede ve çıkışta kaydedilir.

## Klavye kısayolları

| Tuş | Ne yapar |
| --- | --- |
| `Boşluk` / `K` | Oynat · duraklat |
| `←` / `→` | 5 sn geri / ileri (`Shift` ile 30 sn) |
| `J` / `L` | 10 sn geri / ileri |
| `↑` / `↓` | Ses + / − |
| `M` | Sessiz |
| `F` | Tam ekran / pencere |
| `C` | Altyazıyı aç / kapat |
| `V` | Sıradaki altyazı (kapatma dahil) |
| `A` | Sıradaki ses parçası |
| `[` / `]` | Altyazıyı 0,25 sn erken / geç göster (`Shift` ile 1 sn) |
| `I` | İntroyu / kapanışı atla |
| `N` / `P` | Sonraki / önceki bölüm |
| `,` / `.` | Hızı azalt / artır |
| `0` – `9` | Videonun %0 – %90 konumuna atla |
| `?` | Kısayol listesini aç / kapat |
| `Esc` | Paneli kapat · tam ekrandan çık · kütüphaneye dön |

## Altyazı kaynakları

### 1. Gömülü ve yan altyazılar
MKV/MP4 içindeki metin altyazıları iki tıkla çıkarılır (ffmpeg ile SRT'ye dönüştürülüp önbelleğe alınır). Görüntü tabanlı **PGS / DVD / DVB** altyazılar metne çevrilemediği için listede soluk görünür; bu biçimler desteklenmez.

Yan altyazılar için dosya adı kuralı: `Film.Adi.2025.1080p.mkv` videosunun yanında `Film.Adi.2025.1080p.tr.srt`, `Film.Adi.2025.1080p.en.forced.vtt` gibi dosyalar.

### 2. OpenSubtitles (Stremio aynası) — varsayılan, anahtarsız
Yapım Cinemeta ile eşleştirildiyse **Altyazı → İnternetten altyazı bul** düğmesi OpenSubtitles'ın Stremio aynasını sorgular. Sonuçlar Türkçe ve İngilizce önceliğiyle listelenir; **İndir** dediğiniz altyazı okunur, biçimi algılanır ve uygulama veri klasörüne kaydedilir.

### 3. OpenSubtitles resmî API (isteğe bağlı)
Kendi API anahtarınızla doğrudan OpenSubtitles REST API'si de kullanılabilir. Anahtarı iki yoldan biriyle verin:

```powershell
# 1) Ortam değişkeni (uygulamayı başlatmadan önce)
setx OPENSUBTITLES_API_KEY "api-anahtariniz"
```

veya kayıt dosyasındaki (`%APPDATA%\Vela\vela-data.json`) `open_subtitles_api_key` alanına yazın. Kayıtlı anahtarı sınamak için **Ayarlar → Bağlantıyı sına** düğmesi kullanılır.

> Not: İnternet bağlantısı bu makinede zaman zaman kesintiliydi. Vela bağlantı kurulamadığında aynı isteği 3 kez dener (HTTP hata yanıtlarını tekrarlamaz), yönlendirmeleri adım adım doğrular ve başarısızlıkta panelde açık bir uyarı gösterir.

## Intro ve kapanış atlama

1. MKV bölüm başlıkları `Intro`, `Opening`, `Jenerik`, `Açılış`, `Kapanış`, `Credits` gibi adlarla etiketliyse işaretler yerel olarak çıkar.
2. Yapım Cinemeta ile eşleştirildiyse TheIntroDB'den dizi/film için intro ve kapanış saniyeleri alınır. Çevrim içi veri varsa aynı türdeki bölüm işaretinin önüne geçer; yoksa yerel bölüm işaretleri kullanılır.
3. İntro aralığındayken sağ altta **İntroyu atla** düğmesi belirir. `I` tuşu veya düğme, oynatıcıyı intronun bitişine atlatır.
4. **Ayarlar → İntroyu otomatik atla** açıksa intro algılandığında kendiliğinden atlanır.

## Ayarlar ve veri konumu

- **Ayarlar** ekranında oynatma tercihleri, tercih edilen diller, altyazı kaynağı ve kütüphane işlemleri bulunur.
- Oynatıcı içindeki **Ayarlar (dişli)** panelinde hız (0,5× – 2×), otomatik intro atlama, otomatik sonraki bölüm ve hızlı altyazı profilleri vardır.
- İlerleme, eşleştirmeler, indirilen altyazılar, intro önbelleği ve ayarlar `%APPDATA%\Vela\vela-data.json` dosyasında tutulur. İndirilen altyazılar `%APPDATA%\Vela\subtitles\` altındadır.
- Bozuk bir kayıt dosyası açılışta `.corrupt-<zaman>.json` olarak yedeklenir ve temiz bir kütüphaneyle devam edilir.

## Kaynak koddan derleme

### Gereksinimler (Windows 10/11 x64)
- [Rust](https://rustup.rs) (stable, MSVC hedefi önerilir)
- Visual Studio Build Tools 2022 — **C++ ile masaüstü geliştirme** iş yükü ve Windows SDK (GPUI'nin DirectX 11 gölgelendiricileri için `fxc.exe` gerekir)
- İsteğe bağlı: Git

```powershell
git clone https://github.com/TReaperTR/vela-player.git
cd vela-player

# mpv + ffmpeg + ffprobe araçlarını indir
powershell -ExecutionPolicy Bypass -File scripts\setup-windows.ps1

# Geliştirme derlemesi
cargo run

# Testler
cargo test

# Sürüm derlemesi + taşınabilir ZIP paketi
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

> Bu depo geliştirilirken makinede MSVC/Windows SDK bulunmadığından derleme **WinLibs MinGW (GNU) + SDK'dan alınan `fxc.exe`** ile yapıldı: `rustup toolchain install stable-x86_64-pc-windows-gnu`, ardından `GPUI_FXC_PATH` ve `PATH` ayarlanır. Standart MSVC kurulumu olan makinelerde ek ayar gerekmez.

### Ortam değişkenleri (test/geliştirme)
- `VELA_DATA_DIR`: Kayıt klasörünü değiştirir (varsayılan `%APPDATA%\Vela`).
- `VELA_RESOURCES_DIR`: `resources` klasörünün yerini belirtir.
- `OPENSUBTITLES_API_KEY`: Resmî OpenSubtitles API anahtarı.

## Mimari

```
src/
  main.rs                 — ince başlatıcı
  lib.rs                  — uygulama kurulumu, pencere başlangıç boyutu
  assets.rs               — resources/ klasöründen varlık yükleyici
  core/
    models.rs             — kalıcı veri ve medya modelleri
    filename.rs           — dosya adı → dizi/film, sezon/bölüm, yıl ayrıştırma
    languages.rs          — Türkçe dil etiketleri ve uzantıdan dil sezgisi
    probe.rs              — ffprobe JSON → MediaProbe
    library.rs            — klasör tarama, koleksiyon/bölüm görünümü, devam listesi
    store.rs              — JSON kayıt, ayar birleştirme, bozuk kayıt kurtarma
    subtitle_styles.rs    — 6 hazır altyazı profili + özel ayar türetme
    subtitles.rs          — SRT/VTT/ASS ayrıştırma, gömülü/yan altyazı, OpenSubtitles arama/indirme
    metadata.rs           — Cinemeta arama/eşleştirme, TheIntroDB intro/kapanış
    http.rs               — IPv4 öncelikli, tekrar denemeli HTTPS aracı
    mpv.rs                — mpv'yi adlandırılmış boru (JSON IPC) ile yönetme
    win.rs                — Windows video yüzeyi, en üstte tutma, DPI yardımcıları
  ui/
    theme.rs              — renkler, cam yüzeyler, çizgi ikonlar
    app.rs                — ana sayfa, kütüphane, ayarlar, detay, eşleştirme
    player.rs             — şeffaf kontrol katmanı, paneller, klavye, altyazı çizimi
resources/
  bin/                    — mpv, ffmpeg, ffprobe (kurulum betiği indirir; depoya girmez)
  demo/                   — özgün örnek koleksiyon (5 video, afişler, manifesto)
  ui/                     — arayüz arka planı
tests/core_tests.rs       — birim ve gerçek medya entegrasyon testleri
examples/network_smoke.rs — isteğe bağlı çevrim içi uçtan uca duman testi
```

### Oynatma nasıl çalışır?
1. GPUI ana pencereyi ve oynatıcı için **şeffaf, en üstte duran** ikinci bir pencereyi çizer.
2. mpv, bu ikinci pencerenin ardındaki siyah, çerçevesiz video yüzeyine (`--wid`) çizer; kontroller, altyazılar ve paneller şeffaf GPUI penceresinde kalır.
3. Kontroller mpv'ye adlandırılmış boru üzerinden JSON komutlarıyla iletilir (`seek`, `pause`, `aid`, `speed`, `volume`, `mute`).
4. Altyazılar video karesine gömülmez; GPUI katmanında istenen profille çizilir. Bu yüzden stil ve gecikme anında değişir.
5. Video sonuna 360 ms kala Vela oynatmayı devralır: ilerlemeyi "tamamlandı" kaydeder, otomatik sonraki bölüm açıksa sıradakine geçer, değilse kütüphaneye döner.

### Testler
```powershell
# Medya entegrasyon testleri için ffmpeg/ffprobe gerekir (bir kez):
powershell -ExecutionPolicy Bypass -File scripts\setup-windows.ps1
cargo test
```
- 5 birim testi (altyazı ayrıştırma sınır durumları, adres ve yönlendirme güvenlik kuralları)
- 31 entegrasyon testi (Türkçe/Unicode dosya adları, dosya adı çözümleme, SRT/VTT/ASS, UTF-16/Windows-1254 kodlama, gecikme, UTF-8 BOM, uzun cue, ffprobe ayrıştırma, örnek MKV'den gerçek gömülü + yan altyazı çıkarma, koleksiyonlar, aralık yılının başlangıcı, intro işaretleri ve önbellek, oynatma bitiş kararı, ayar profilleri, kayıt kurtarma, Cinemeta normalizasyonu)
- İsteğe bağlı çevrim içi duman testi: `cargo run --example network_smoke` (Cinemeta araması/eşleştirmesi, TheIntroDB intro işareti, Stremio aynasından altyazı arama + indirme + ayrıştırma).

[Vela doğrulama kayıtları](docs/EVIDENCE.md) bölümünde test, çevrim içi duman testi ve sürüm paketi kontrollerinin özetleri yer alır.

## Bilinen sınırlar

- Yalnızca **Windows** için paketlenmiştir (video yüzeyi ve en üstte tutma Win32 API'leri kullanır).
- PGS/DVD gibi görüntü tabanlı gömülü altyazılar metne çevrilemediği için oynatıcı içinde gösterilmez.
- ASS/SSA altyazıların konum/renk gibi gömülü stilleri yok sayılır; metin Vela'nın seçtiğiniz görünüm profiliyle çizilir.
- Altyazı gecikmesi izleme oturumu boyunca tutulur; kalıcı kaydedilmez.
- OpenSubtitles'ın Stremio aynası topluluk tarafından sunulan bir hizmettir; erişilemediğinde resmî API anahtarı kullanılabilir.
- Uygulama kod imzası taşımadığı için SmartScreen uyarısı görülebilir.

## Lisans ve teşekkür

Vela kaynak kodu **MIT** lisanslıdır. Çalışma anında kullanılan üçüncü taraf araçlar kendi lisanslarına tabidir: [mpv](https://mpv.io) (GPL), [FFmpeg](https://ffmpeg.org) (LGPL/GPL), [GPUI](https://gpui.rs) (Apache-2.0). Örnek koleksiyondaki tüm görseller, videolar, sesler ve metinler bu proje için özgün üretilmiştir.
