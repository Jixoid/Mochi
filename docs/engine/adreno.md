# Adreno driver notes

> **Stability:** Evolving

Qualcomm's own Vulkan driver refuses, or crashes on, shaders that are valid SPIR-V. This page lists what we found, so that
nobody has to find it twice.

Everything here was seen on one phone: an Adreno 642L (Snapdragon 778G+) with Vulkan 1.1 and the driver of September 2024
(shader compiler `EV031.35.01.12`). Other Adreno GPUs and drivers may behave differently.

## Rules

- The shaders are right and the driver is wrong: they pass `spirv-val` and run on Mesa's Turnip driver on the same phone.
- Workarounds do not go into the QW compiler, and not into the shaders either.
- A game that has to run on these phones brings [its own driver](#the-driver-in-the-game).

## Known faults

| What the shader does | What the driver does |
|---|---|
| Casts a buffer address to a pointer of another type | Crashes while it compiles the pipeline |
| Passes a buffer address from one function to another | Refuses the pipeline, unless the function is inlined |
| Reads a matrix through an address when the matrix is not in a struct | Crashes |
| Reads a whole struct of 16 to 32 bytes through an address | Refuses the pipeline: `VK_ERROR_UNKNOWN`, "Failed to link shaders" |
| Uses a storage image that starts after descriptor 1023 of its set | Refuses the pipeline: "Integer immediate operand is out of range of (-1024, 1023)" |

The struct fault does not depend on the language, GLSL has it too. Reading the members one by one works, and so does reading
the same struct from a storage buffer:

```
let v = vbuf[i];        // refused
let c = vbuf[i].color;  // works
```

## How often it matters

We built 72 pipelines from the engine's shaders without any workaround:

| Driver | Built | Refused | Crashed |
|---|---|---|---|
| Qualcomm | 26 | 26 | 20 |
| Turnip (Mesa) | 72 | 0 | 0 |

## The driver in the game

`adreno_driver: true` under `export.android` in `mochi.ron` (Studio: *Export → Android*) puts Turnip into the APK, which adds
9 MB. It exists for `arm64-v8a` only.

- `mochi export` downloads it with the [export templates](building.md#export-templates). It is built with
  [`packaging/android/adreno-driver/build.sh`](../../packaging/android/adreno-driver/build.sh), needed only after a change in that folder. The script
  pins the commits of Mesa and of [libadrenotools](https://github.com/bylaws/libadrenotools), which loads a driver without root.
- The engine asks the driver of the system for the name of the GPU first and takes Turnip for Adreno 6xx and 7xx only. Other GPUs,
  and phones where Turnip does not start, keep the driver of the system
  ([`android_driver.rs`](../../crates/mochi_rhi_vulkan/src/manager/device/android_driver.rs)).
- The APK of Studio always brings it ([`build_apk.sh`](../../packaging/android/build_apk.sh) builds it when it is missing). There
  Nimbus draws with it too: the viewport passes images from the engine's device to Nimbus' one, and only the same driver can read
  them. The Hub has no engine in it and keeps the driver of the system.
- The licenses (MIT and BSD-2-Clause) are in the APK, in `assets/licenses`.
- Google Play forbids apps to *download* native code
  ([Device and Network Abuse](https://support.google.com/googleplay/android-developer/answer/16559646)). This driver is part of
  the package, and we found no rule against that, but nobody has published a Mochi game with it yet. libadrenotools goes around the
  linker's limits on system libraries, so an update of Android can break it.

## Finding the next one

- Build one pipeline per process: a crash of the driver takes the process with it.
- Read `adb logcat`: the driver writes its reason there, while Vulkan only returns `VK_ERROR_UNKNOWN`.
- Make sure that `spirv-val --target-env vulkan1.3 --scalar-block-layout` accepts the shader. If it does not, the fault is ours.
- Try the same shader on Turnip.
