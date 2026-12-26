# Adreno driver notes

> **Stability:** Evolving

Qualcomm's own Vulkan driver refuses, or crashes on, shaders that are valid SPIR-V. This page lists what we found, so that
nobody has to find it twice.

Everything here was seen on one phone: an Adreno 642L (Snapdragon 778G+) with Vulkan 1.1 and the driver of September 2024
(shader compiler `EV031.35.01.12`). Other Adreno GPUs and drivers may behave differently.

## Rules

- The shaders are right and the driver is wrong: they pass `spirv-val` and run on Mesa's Turnip driver on the same phone.
- Workarounds do not go into the QW compiler. A shader may get one if it stays readable; say in a comment why it is there.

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

[`debug_line.qw`](../../res/shaders/debug_line.qw) and `ViewMatrix` in [`lib/mesh.qw`](../../res/shaders/lib/mesh.qw) are written
around these faults.

## How often it matters

We built 72 pipelines from the engine's shaders without any workaround:

| Driver | Built | Refused | Crashed |
|---|---|---|---|
| Qualcomm | 26 | 26 | 20 |
| Turnip (Mesa) | 72 | 0 | 0 |

## Finding the next one

- Build one pipeline per process: a crash of the driver takes the process with it.
- Read `adb logcat`: the driver writes its reason there, while Vulkan only returns `VK_ERROR_UNKNOWN`.
- Make sure that `spirv-val --target-env vulkan1.3 --scalar-block-layout` accepts the shader. If it does not, the fault is ours.
- Try the same shader on Turnip.
