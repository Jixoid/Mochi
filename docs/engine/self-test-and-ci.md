# Self-test & CI

> **Stability:** Evolving

`cargo self-test` is the gate every change must pass before it is committed. CI runs the same command, so a green local
self-test means a green CI. The source is
[`crates/mochi_self_test/src/main.rs`](../../crates/mochi_self_test/src/main.rs).

## Stages

The stages run in order and stop at the first failure.

| # | Stage | Notes |
|---|---|---|
| 1 | Clippy, default features | `-D warnings`, all targets |
| 2 | Clippy, `--all-features` | `-D warnings`, all targets |
| 3 | Tests, default features | `cargo test --workspace` |
| 4 | Tests, `--all-features` | |
| 5 | Android check | `mochi_studio` and `mochi_runtime` for `arm64-v8a`. Skipped without the target, `cargo-ndk` or the SDK/NDK. |
| 6 | Windows check | `mochi_cli`, `mochi_studio`, `mochi_runtime`. Uses `cargo-xwin` off Windows; without it only `mochi_rhi_directx` is checked. Skipped without the target. |
| 7 | `cargo deny` | Licenses and banned crates ([`deny.toml`](../../deny.toml)) |
| 8 | `cargo audit` | Security advisories |
| 9 | Shader sync | Every `res/shaders/*.qw` has a valid `.spv` and `.dxil`, and no compiled file is orphaned. If `spirv-val`, `qw` or `dxc` are installed, they are used for deeper checks. |
| 10 | Docs links | Relative links in `docs/**/*.md` and the root `*.md` files point to existing files and headings. See [Writing docs](writing-docs.md#link-check). |

Stages that need missing tools print `Skipped` and pass, so a minimal machine can still run self-test. CI has the tools
for the stages that matter on each platform.

## CI

[`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) runs `cargo self-test` on every push to `main` and every
pull request, on Linux and Windows. Each job installs the system packages, `cargo-deny`, `cargo-audit` and the latest QW
release before running it.

## Releases

[`.github/workflows/release.yml`](../../.github/workflows/release.yml) runs on `v*` tags or manual `workflow_dispatch`.
It builds `mochi` and `mochi-studio` on Linux (`.tar.gz` with `.desktop` entry and icon) and Windows (portable `.zip`
and Inno Setup `.exe` installer), generates `SHA256SUMS.txt` and publishes a GitHub Release.
