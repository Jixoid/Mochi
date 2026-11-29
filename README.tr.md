# Mochi

QAOS çatısı altında Rust ile geliştirilen bir 3D oyun motoru. Mochi; Vulkan tabanlı bir render katmanını, modüler sahne ve varlık yapısını, yerleşik fizik ve ses desteğini ve Nimbus ile geliştirilen görsel editörü (**Mochi Studio**) bir araya getirir.

Diğer diller: [en](README.md)

---

## Neler Sunuyor?

- **3D Görüntüleme:** Yönsel, nokta ve spot ışıklar, gölgeler ve yapılandırılabilir kenar yumuşatma seçenekleriyle Vulkan tabanlı fiziksel render.
- **Sahne ve Varlıklar:** Varlık-bileşen (ECS) tabanlı sahne yapısı, glTF/GLB model içe aktarma ve okunabilir `.ron` proje/sahne dosyaları.
- **Mochi Studio:** Projeleri yönetmek, sahneleri incelemek ve 3D önizleme yapmak için Nimbus ile geliştirilen görsel editör.
- **Fizik, Ses ve Script:** Yerleşik fizik simülasyonu, platformlar arası ses çıkışı ve script desteği.
- **Komut Satırı Araçları:** Yeni proje oluşturmak, model içe aktarmak, sahne çalıştırmak veya editörü açmak için basit CLI komutları.

---

## Başlangıç

Mochi Studio'yu açmak için:

```bash
cargo run -- studio
```

Bir projeyi veya sahneyi çalıştırmak için:

```bash
cargo run -- run proje/yolu
```

Yeni bir proje oluşturmak için:

```bash
cargo run -- init yeni_proje
```

---

## Görseller

![Mochi Studio](images/MochiStudio.png)
*Mochi Studio.*

![Damaged Helmet](images/DamagedHelmet.png)
*PBR render testi.*

---

## Lisans

Bu proje GNU Genel Kamu Lisansı sürüm 3 (GPL3) altında lisanslanmıştır.

Telif Hakkı (c) 2025-2026 Kadir Aydın.

---

## QAOS

Açık kaynak topluluğu tarafından ❤️ ile geliştirildi.
