[![CI](https://github.com/Jixoid/Mochi/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Jixoid/Mochi/actions/workflows/ci.yml)
[![Sürüm](https://img.shields.io/github/v/release/Jixoid/Mochi)](https://github.com/Jixoid/Mochi/releases/latest)
[![Lisans](https://img.shields.io/github/license/Jixoid/Mochi)](LICENSE)
![Rust](https://img.shields.io/badge/rust-nightly-orange?logo=rust)

Rust ile geliştirilen bir 3D oyun motoru. Mochi; Vulkan tabanlı bir render katmanını, modüler sahne ve varlık hattını, değiştirilebilir fizik ve 3D ses arka uçlarını, QW script desteğini ve Nimbus ile geliştirilen görsel editörü (**Mochi Studio**) bir araya getirir.

Diğer diller: [en](README.md)

Oynanabilir demolar: [MochiDemos](https://github.com/Jixoid/MochiDemos)

---

## Neler Sunuyor?

- **3D Görüntüleme ve Animasyon:**
  - **PBR ve Işıklandırma:** Vulkan tabanlı lineer HDR PBR, otomatik GPU instancing, ortak derinlik ön geçişi, yönsel/nokta/spot ışıklar, cascaded ve önbellekli spot gölgeler, Procedural/HDRI Gökyüzü ve Split-Sum IBL. Motorun shader kütüphanesini kullanan materyal başına QW yüzey shader'ları ve PBR shader'ının proje genelinde değiştirilmesi (`mochi eject pbr`).
  - **Post-Processing:** Forward+ SSAO, bake gerektirmeyen gerçek zamanlı genel aydınlatma (GI: kamera çevresinde uzaklık alanı kademeleri, bir hacimde voxel cone tracing veya ekran uzayı), yükseklik sisi, ışık huzmeli ve yerel hacimli volümetrik sis, dokuya çizen kameralar (monitör, harita, fotoğraf), histogram otomatik pozlama ve Bloom, Depth of Field, hız tabanlı Motion Blur ile color grading'li ACES/AgX/Reinhard/Neutral tonemapping için değiştirilebilir efekt dosyaları, ayrıca yapılandırılabilir kenar yumuşatma (MSAA / FXAA / SMAA / TAA / FSR3 + Frame Gen).
  - **Özel Shader'lar:** **[QW](https://github.com/Jixoid/QW)** ile Vulkan SPIR-V'ye derlenen `.mpost.ron` dosyalarıyla tanımlanan post efektler (ara ve geçmiş dokulu çok geçişli zincirler, tipli parametreler; sahne, HDR veya tonemap sonrası aşamada) ve materyal başına vertex ve yüzey shader'ları.
  - **2D:** 3D nesnelerle aynı sahnede sprite'lar: ortografik kamera, sprite sheet'ler (`.msprite.ron`: animasyon klipleri, kareleri izleyen noktalar, olaylar), çarpışmalı tilemap'ler (`.mtilemap.ron`), katmanlar, pixel art filtreleme, bloom ile parlama, normal haritalı sprite'larda fiziksel tabanlı ışık ve gölge, elle boyanmış gibi basamaklı tonlar ve paletler, ve imlecin altındaki dünya noktasına script erişimi.
  - **Efektler ve Animasyon:** GPU parçacıkları (HDR, yumuşak, additive veya sıralı alpha-blend; türbülans, sahneyle çarpışma, izler, alt yayıcılar), cross-fade geçişli ve zaman çizelgesi olaylı iskelet animasyonu, animasyon durum makineleri (`.manimgraph.ron`: parametreler, koşullu/çıkış zamanlı geçişler, 1D/2D blend uzayları, maskeli override ve additive katmanlar, klip olayları; QW'den kontrol), zaman çizelgeleri (`.mtimeline.ron`: her bileşen alanı için anahtarlar, sesler ve olaylar), özellik tween'leri (transform, ışık, kamera, materyal, script değişkenleri; 31 easing eğrisi, gecikme, döngü, ping-pong, zincirleme) ve 2D HUD katmanı.
- **Sahne ve Varlıklar:**
  - Varlık-bileşen (ECS) tabanlı sahneler ve glTF/GLB model içe aktarma (modeller pişirme sırasında motorun -Z ileri yönüne çevrilir; `forward: NegZ` modeli olduğu gibi bırakır).
  - Okunabilir `.ron` proje, sahne, prefab ve shader-graph dosyaları (`.mscene.ron`, `.mprefab.ron`, `.mshader.ron`) ile `.qw` GPU shader'ları. Sahneler ve prefab'lar genel varlık ağaçlarıdır: her bileşen (transform ve sahne ayarları dahil) adıyla saklanan bir `#[derive(Component)]` tipidir, prefab örnekleri yüklenirken açılır ve herhangi bir prefab varlığının bileşenlerini geçersiz kılabilir, ekleyip kaldırabilir (veya varlıkları dışarıda bırakabilir), prefab'lar başka prefab'ların varyantı olabilir ve `mochi compile` bileşenleri, değerleri, dosya yollarını ve geçersiz kılma hedeflerini doğrular, sahne ayarlarını da sahnenin tek Environment varlığında tutar.
  - glTF, görsel ve shader dosyalarını olduğu gibi derleyen (isteğe bağlı `.meta.ron` içe aktarma ayarlarıyla), BC7/ASTC doku sıkıştırmalı derlenmiş ikili hat (`.mmesh`, `.mtexture`, `.mmaterial`, `.mscene`, `.mpak`) ve VFS desteği.
- **Mochi Studio:**
  - **Açılış:** Yerel eklentileri yükleyen ve motor shader'larını kaynaktan kullanıcıya özel bir önbelleğe derleyen açılış ekranı (paketlenmiş oyunlar bunları `.mpak` içinde taşır, bu yüzden QW gerekmez).
  - **Viewport ve Çalışma Alanı:** Parçacık önizlemeli canlı 3D viewport, transform gizmo'ları, kalıcı panel (dock) düzeni, 2B görünüm, diskte değişen prefab ve asset'lerin canlı yeniden yüklenmesi, konsol ve GPU profiler (geçiş bazında süreler, draw/instance sayıları, VRAM).
  - **Denetçiler ve Editörler:** Sahne hiyerarşisi ve her kayıtlı bileşeni bileşene özel arayüz kodu olmadan gösteren yansıma (reflection) tabanlı Bileşen Denetçisi (çoklu bileşen kopyala/yapıştır), düğüm tabanlı **PurplePrint Görsel Shader Editörü** (canlı Kaydet & Derle destekli `Post-Process` ve `Object Surface` grafikleri) ve `.mmaterial.ron` için sekmeli **Materyal Editörü**.
  - **Editörde Oynatma:** `F5` oyunu viewport içinde script'leri, fiziği, sesi ve girdisiyle çalıştırır; duraklatma, kare kare ilerleme ve serbest kamera vardır, durdurunca sahne eski haline döner.
  - **2B ve Animasyon Araçları:** Paletli piksel çizimi ve üretilen normal haritaları, sprite sheet ve klip editörü, karo (tilemap) boyama, klip zaman çizelgeli model görüntüleyici, düzenlerken bir modelin üzerinde oynayan animasyon grafiği editörü ve gizmo ile Inspector değişikliklerini anahtar olarak kaydeden zaman çizelgesi, ayrıca script ve shader'lar için, hataları yazarken gösteren, tamamlama, tanıma gitme ve yeniden adlandırma sunan bir kod editörü. Bkz. [Mochi Studio](docs/game/studio.md).
  - **Prefab'lar:** Hiyerarşi prefab örneklerini açılmış gösterir; varlıklarındaki düzenlemeler geçersiz kılma (override) olarak saklanır (denetçide işaretlenir, geri alınabilir); örnekler prefab'a uygulanabilir, sıfırlanabilir, çözülebilir (unpack) veya açılabilir. "Save as Prefab" bir varlığı örneğe dönüştürür, "Extract Materials" bir modelin materyallerini düzenlenebilir `.mmaterial.ron` dosyalarına kopyalar.
  - **Yapay Zekâ Ajanları (MCP):** `mochi studio --mcp`, Claude Code gibi MCP istemcilerinin (`mochi mcp` ile bağlanır) açık sahnedeki varlıkları ve bileşenleri siz çalışırken canlı ve geri alınabilir şekilde listelemesine, oluşturmasına, düzenlemesine ve silmesine, ayrıca piksel çizip karo haritası boyamasına izin verir.
  - **Birlikte Çalışma:** `mochi server`, projeleri aynı anda birden fazla Studio (Mochi Hub'ın Sunucular sekmesinden ya da `mochi studio --server host:port` ile bağlanan) ve MCP istemcisi için barındırır: düzenlemeler herkese canlı yansır, düzenlenen bileşenler kilitlenir ve her kullanıcı yalnızca kendi düzenlemelerini geri alır.
  - **Varlık Tarayıcı:** Yenileme butonlu VFS ağacı, `.hdr` dosyasından tek tıkla gökyüzü içe aktarma, doğrudan editör açma ve projedeki tüm referansları güncelleyen Taşı/Yeniden Adlandır (`mochi mv` ile de). Motorun post efektleri düzenlemek için projeye kopyalanabilir (`mochi eject` ile de).
- **Modüler Fizik, Ses ve Script:**
  - **Fizik (PHI):** `--backend-phi` ile seçilebilen değiştirilebilir arka uçlar — **Baryon** *(varsayılan, saf Rust)*, **Jolt Physics** ve **NVIDIA PhysX**; alt nesnelerdeki collider'lardan oluşan bileşik gövdeler, eklemler (`Spring`, `Distance`, `Fixed`, açı sınırlı `Hinge`); ayrıca arka uçtan bağımsız kinematik kapsül `CharacterController` (eğim sınırı, otomatik basamak çıkma, zemine yapışma).
  - **Navigasyon:** Statik mesh ve collider'lardan Recast/Detour ile pişirilen tile tabanlı navmesh (sahnenin Environment varlığında `Navigation` bileşeni; `mochi compile` veya Studio ile pişirilir); QW'den yol bulma, en yakın nokta, yüzey raycast ve rastgele nokta sorguları; `NavAgent` kalabalık ajanları (yol takibi, yerel kaçınma, ayrılma, frenleyerek varış; varsa Character Controller üzerinden hareket); tile yeniden inşasıyla çalışma zamanında oyulan hareketli `NavObstacle`'lar; atlama ve merdivenler için `OffMeshLink` bağlantıları; Studio görünümünde navmesh çizimi.
  - **Ses (AHI):** `cpal` tabanlı, platformlar arası 3D konumsal ses çıkışı; kilitsiz (lock-free) mikser ve yapılandırılabilir bus hiyerarşisi (`mochi.ron` içinde `audio: (buses: [...])`; ses seviyesi, mute, solo, tepe ölçerler) ve bus başına efektler (filtre, EQ, kompresör, limiter, delay, reverb, distortion). Mesafe zayıflama modelleri ve Doppler destekli `AudioSource`/`AudioListener` sahne bileşenleri, script'ten kontrol edilebilen bus'lar, uzun müzik/ortam sesleri için arka planda çözülen akışlı (streaming) oynatma ve Proje Ayarları'nda bus/efekt düzenleyici.
  - **Girdi:** `mochi.ron` içinde adlandırılan, istenen sayıda tuş, fare düğmesi, oyun kolu düğmesi ve çubuğuyla tetiklenen eylemler; Proje Ayarları'nda düzenlenir, script'ten yeniden atanabilir.
  - **Script:** Sahne, fizik, parçacık, sis/pozlama, HUD (TrueType yazı tipleriyle metin) ve ses API'leriyle ve QW'nin standart kütüphanesiyle yerleşik **[QW](https://github.com/Jixoid/QW)** script dili desteği.
- **Komut Satırı Araçları:** Yeni proje oluşturmak, varlıkları derlemek (paralel ve artımlı, cargo tarzı ilerleme görünümüyle; dokular varsayılan olarak BC7), sahne çalıştırmak, `.mpak` paketlemek, masaüstü ve Android için dışa aktarmak veya Mochi Studio'yu açmak için sade CLI komutları.

---

## Başlangıç

> **Gereksinimler:** Vulkan destekli GPU/sürücü (veya Windows'ta DirectX 12) ve `PATH` üzerinde LLVM'in `ld.lld`'si ile birlikte **[QW derleyicisi](https://github.com/Jixoid/QW/releases)** (`.qw` proje script'lerini ve özel GPU shader'larını derlemek için zorunludur).

Hazır kurulum dosyalarını ve arşivleri [Releases](https://github.com/Jixoid/Mochi/releases) sayfasından indirebilirsiniz (Windows kurulum `.exe`, taşınabilir `.zip`/`.tar.gz` veya Arch Linux AUR `mochi-bin`). Kaynaktan derlemek için [Building](docs/engine/building.md) sayfasına bakın.

Bir projeyi seçmek, oluşturmak ya da bir sunucuya katılmak için Mochi Hub'ı açın (Mochi Studio'yu sizin için başlatır):

```bash
mochi hub
```

Bir projeyi doğrudan çalıştırmak için (isteğe bağlı fizik arka ucu seçimiyle):

```bash
mochi debug proje/yolu
mochi debug proje/yolu --backend-phi jolt
```

Paketlenmiş bir `.mpak` arşivini çalıştırmak için:

```bash
mochi run oyun.mpak
```

Yeni bir proje oluşturmak için:

```bash
mochi init yeni_proje
```

---

## Dokümantasyon

Oyun geliştiricileri ve motor geliştiricileri için rehberler [`docs/`](docs/README.md) klasöründe (İngilizce).
[Getting started](docs/game/getting-started.md) veya [Examples](docs/game/examples.md) sayfasıyla başlayabilirsiniz.

---

## Görseller ve Demolar

### Motor ve Editör

![Mochi Studio](docs/media/MochiStudioEditor.png)
*Mochi Studio — 3D viewport, gizmo'lar, hiyerarşi ve bileşen denetçisi.*

![Mochi Studio Shader Builder](docs/media/MochiStudioShader.png)
*Mochi Studio — düğüm tabanlı PurplePrint Shader Builder (QW ile SPIR-V'ye derlenen `Object Surface` ve `Post-Process` grafikleri).*

![Damaged Helmet](docs/media/DamagedHelmet.png)
*PBR render testi.*

### Demo Oyunlar

![Corridor Loop](docs/media/CorridorLoop.png)
*Corridor Loop — atmosferik birinci şahıs anomali demosu ([MochiDemos](https://github.com/Jixoid/MochiDemos)).*

![Overdrive Arena](docs/media/OverdriveArena.png)
*Overdrive Arena — fizik ve HUD destekli hızlı tempolu arena shooter demosu ([MochiDemos](https://github.com/Jixoid/MochiDemos)).*

---

## Lisans

Bu proje Mozilla Public License Version 2.0 (MPL-2.0) altında lisanslanmıştır.

Telif Hakkı Kadir Aydın.

---

## QAOS

Açık kaynak topluluğu tarafından ❤️ ile geliştirildi.
