# Self-test & CI

> **Stability:** Evolving

`cargo self-test` is the gate every change must pass before it is committed. CI runs the same command, so a green local
self-test means a green CI. The source is
[`crates/mochi_self_test/src/main.rs`](../../crates/mochi_self_test/src/main.rs).

## Stages

The stages run in order and stop at the first failure.

| # | Stage | Notes |
|---|---|---|
| 1 | Crate layers | Every crate's normal `mochi*` dependencies stay in its layer or below, and only `mochi_core` names a concrete backend ([layers](architecture.md#layers)). A new crate must be added to `LAYERS` in [`crates/mochi_self_test/src/main.rs`](../../crates/mochi_self_test/src/main.rs). |
| 2 | Clippy, default features | `-D warnings`, all targets |
| 3 | Clippy, `--all-features` | `-D warnings`, all targets |
| 4 | Tests, default features | `cargo test --workspace` |
| 5 | Tests, `--all-features` | |
| 6 | `cargo deny` | Licenses and banned crates ([`deny.toml`](../../deny.toml)) |
| 7 | `cargo audit` | Security advisories |
| 8 | Engine shaders compile | Every `res/shaders/*.qw` compiles to valid SPIR-V and DXIL, and no compiled `.spv`/`.dxil` is left in the repo. If `spirv-val` is installed, every SPIR-V output is validated. |
| 9 | Docs links | Relative links in `docs/**/*.md` and the root `*.md` files point to existing files and headings. See [Writing docs](writing-docs.md#link-check). |

Stages that need missing tools print `Skipped` and pass, so a minimal machine can still run self-test. CI has the tools
for the stages that matter on each platform.

## Automated runs and frame captures

`mochi debug` and `mochi run` read these environment variables ([`runner.rs`](../../crates/mochi_core/src/runner.rs)) when
built with the `dev_hooks` feature, which the root crate turns on by default ([features](building.md#other-features)):

| Variable | Effect |
|---|---|
| `MOCHI_TEST_EXIT_FRAMES=<n>` | Exit after `n` frames. |
| `MOCHI_TEST_CAPTURE=<file.png>` | Step the game with a fixed 1/60 s and save frame `n` (default 60) as a PNG instead of presenting it. |
| `MOCHI_TEST_AA=<mode>` | Force an anti-aliasing mode (the [`AntiAliasingMode`](../../crates/mochi_rendering/src/aa.rs) number) and ignore the scripts' AA requests. |
| `MOCHI_TEST_FRAME_GEN=1` | Turn frame generation on. A capture then saves a generated frame. |
| `MOCHI_TEST_VK_MISSING=<name,...>` | Report these Vulkan features as missing, to see what a weaker GPU (a phone) says, for example `runtimeDescriptorArray`. The names are in [`features.rs`](../../crates/mochi_rhi_vulkan/src/manager/device/features.rs). |

A capture goes through the same frame code as the window, so captures before and after a renderer change can be
compared pixel by pixel. Physics scenes differ slightly from run to run; other scenes are nearly identical.

## CI

[`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) runs `cargo self-test` on every push to `main` and every
pull request, on Linux and Windows. Each job installs the system packages, `cargo-deny`, `cargo-audit` and the latest QW
release before running it.

## Releases

[`.github/workflows/release.yml`](../../.github/workflows/release.yml) runs on `v*` tags or manual `workflow_dispatch`.
It builds `mochi`, `mochi-studio` and `mochi-server` on Linux (`.tar.gz` with `.desktop` entry, icon and the `mochi-server.service` systemd unit) and Windows (portable `.zip`
and Inno Setup `.exe` installer), generates `SHA256SUMS.txt` and publishes a GitHub Release.
