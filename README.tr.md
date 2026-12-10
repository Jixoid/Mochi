[![CI](https://github.com/Jixoid/Mochi/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Jixoid/Mochi/actions/workflows/ci.yml)
[![Lisans](https://img.shields.io/github/license/Jixoid/Mochi)](LICENSE)
![Rust](https://img.shields.io/badge/rust-nightly-orange?logo=rust)

Rust ile geliştirilen bir 3D oyun motoru. Mochi; Vulkan tabanlı bir render katmanını, modüler sahne ve varlık hattını, değiştirilebilir fizik ve 3D ses arka uçlarını, QW script desteğini ve Nimbus ile geliştirilen görsel editörü (**Mochi Studio**) bir araya getirir.

Oynanabilir demolar: [MochiDemos](https://github.com/Jixoid/MochiDemos)

Diğer diller: [en](README.md)

---

## Neler Sunuyor?

- **3D Görüntüleme ve Animasyon:** Yönsel/nokta/spot ışıklar, gölgeler (statik spot gölge haritaları önbelleklenir), ortak derinlik ön geçişi (opak yüzeyler bir kez gölgelendirilir, SSAO aynı derinliği kullanır), Procedural/HDRI Gökyüzü, Split-Sum IBL, Forward+ SSAO, üstel yükseklik sisi, Bloom, histogram tabanlı otomatik pozlama (göz adaptasyonu), ACES/AgX/Reinhard/Neutral tonemapping, color grading, HDR parçacık sistemleri (additive/alpha blend, yumuşak parçacıklar), yapılandırılabilir kenar yumuşatma (MSAA / FXAA / SMAA / TAA / FSR3 + Frame Gen), cross-fade geçişli ve zaman çizelgesi olaylı iskelet animasyonu ve 2D HUD katmanıyla Vulkan tabanlı lineer HDR fiziksel render (PBR); aynı mesh/materyal çizimleri ileri, derinlik ve gölge geçişlerinde otomatik GPU instancing ile birleştirilir.
- **Sahne ve Varlıklar:** Varlık-bileşen (ECS) tabanlı sahne yapısı, glTF/GLB model içe aktarma, okunabilir `.ron` proje/sahne dosyaları ile BC7/ASTC doku sıkıştırmalı derlenmiş ikili varlık/paket hattı (`.masset`, `.mscene`, `.mpak`, VFS).
- **Mochi Studio:** Parçacık önizlemeli canlı 3D viewport, transform gizmo'ları, çoklu bileşen kopyala/yapıştır destekli bileşen denetçisi, varlık tarayıcı (`.hdr` dosyasından tek tıkla HDRI gökyüzü), konsol ve GPU profiler paneli (geçiş bazında GPU süreleri, draw call/instance sayıları, VRAM kullanımı) içeren, Nimbus ile geliştirilmiş görsel editör ve proje yöneticisi.
- **Modüler Fizik, Ses ve Script:**
  - **Fizik (PHI):** `--backend-phi` ile seçilebilen değiştirilebilir arka uçlar — **Baryon** *(varsayılan, saf Rust)*, **Jolt Physics**, **NVIDIA PhysX** ve **Dummy**; ayrıca arka uçtan bağımsız kinematik kapsül `CharacterController` (eğim sınırı, otomatik basamak çıkma, zemine yapışma).
  - **Ses (AHI):** `cpal` tabanlı, platformlar arası 3D konumsal ses çıkışı.
  - **Script:** Sahne, fizik, parçacık, sis/pozlama, HUD ve ses API'leriyle yerleşik **[QW](https://github.com/Jixoid/QW)** script dili desteği.
- **Komut Satırı Araçları:** Yeni proje oluşturmak, varlıkları derlemek (paralel ve artımlı, cargo tarzı ilerleme görünümüyle; dokular varsayılan olarak BC7), sahne çalıştırmak, `.mpak` paketlemek, dışa aktarmak veya Mochi Studio'yu açmak için sade CLI komutları.

---

## Başlangıç

> **Gereksinimler:** Rust araç zinciri, Vulkan destekli GPU/sürücü, **[QW derleyicisi](https://github.com/Jixoid/QW)** (`.qw` proje script'lerini derlemek için zorunludur) ve varsayılan Jolt/PhysX arka uçları için `cmake` + C++ derleyici (`clang++` veya `g++`).

Mochi Studio'yu açmak için:

```bash
mochi studio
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

## Görseller ve Demolar

### Motor ve Editör

![Mochi Studio](images/MochiStudioEditor.png)
*Mochi Studio — 3D viewport, gizmo'lar, hiyerarşi ve bileşen denetçisi.*

![Damaged Helmet](images/DamagedHelmet.png)
*PBR render testi.*

### Demo Oyunlar

![Corridor Loop](images/CorridorLoop.png)
*Corridor Loop — atmosferik birinci şahıs anomali demosu ([MochiDemos](https://github.com/Jixoid/MochiDemos)).*

![Overdrive Arena](images/OverdriveArena.png)
*Overdrive Arena — fizik ve HUD destekli hızlı tempolu arena shooter demosu ([MochiDemos](https://github.com/Jixoid/MochiDemos)).*

---

## Lisans

Bu proje GNU Genel Kamu Lisansı sürüm 3 (GPL-3.0-only) altında lisanslanmıştır.

Telif Hakkı Kadir Aydın.

---

## QAOS

Açık kaynak topluluğu tarafından ❤️ ile geliştirildi.
