# Writing docs

> **Stability:** Stable

## Layout

```
docs/
  README.md   index and stability tags
  game/       for people making games with Mochi
  engine/     for people working on the engine itself
  media/      README screenshots and logo.png
```

Put a page under `game/` when its reader uses the engine (CLI, Studio, project files, QW scripts), and under `engine/`
when its reader changes the Rust code. A topic can have a page in both: `game/` explains how to use it, `engine/` explains
how it works.

Every new page must be linked from [docs/README.md](../README.md).

## Stability tags

Start each page with a stability line right under the title:

```markdown
> **Stability:** Evolving
```

The tags are defined in [docs/README.md](../README.md#stability-tags). Pick them by how often the content changes:

- **Stable:** the layering rules, the asset pipeline flow, CLI workflow. Write these out in full.
- **Evolving:** component lists, `mochi.ron` and scene fields, render pass order. Explain the ideas and show a short
  example, then link to the source for the full list.
- **Volatile:** QW API signatures, binary format layouts, internal structs. Give an overview and link to the source.

## Link to the source of truth, don't copy it

Copied field lists and signatures go stale without anyone noticing. Link to the file that defines them:

| Topic | Source of truth |
|---|---|
| QW scripting API | [`crates/mochi_script/src/mochi.qw`](../../crates/mochi_script/src/mochi.qw) |
| `mochi.ron` | [`crates/mochi_project/src/config.rs`](../../crates/mochi_project/src/config.rs) |
| Scene and prefab files | [`crates/mochi_files/src/document.rs`](../../crates/mochi_files/src/document.rs), instances: [`crates/mochi_files/src/prefab.rs`](../../crates/mochi_files/src/prefab.rs); components: the `#[derive(Component)]` types each crate registers ([`crates/mochi_asset/src/components.rs`](../../crates/mochi_asset/src/components.rs)) |
| Asset files and import settings | [`crates/mochi_files/src/asset_path.rs`](../../crates/mochi_files/src/asset_path.rs), [`crates/mochi_files/src/import/mod.rs`](../../crates/mochi_files/src/import/mod.rs), [`crates/mochi_files/src/mmaterial.rs`](../../crates/mochi_files/src/mmaterial.rs) |
| Post effects | [`crates/mochi_files/src/mpost.rs`](../../crates/mochi_files/src/mpost.rs) |
| Animation graphs | [`crates/mochi_files/src/manimgraph.rs`](../../crates/mochi_files/src/manimgraph.rs) |
| Timelines | [`crates/mochi_files/src/mtimeline.rs`](../../crates/mochi_files/src/mtimeline.rs) |
| Sprite sheets | [`crates/mochi_files/src/msprite.rs`](../../crates/mochi_files/src/msprite.rs) |
| Tilemaps | [`crates/mochi_files/src/mtilemap.rs`](../../crates/mochi_files/src/mtilemap.rs) |
| CLI flags | [`crates/mochi_cli/src/main.rs`](../../crates/mochi_cli/src/main.rs) or `mochi <command> --help` |
| Working samples | [`examples/`](../../examples) |

Rules for links:

- Use relative links to files and folders. Don't link to line numbers: they move with every edit.
- Short examples are fine (a few lines of RON or QW to show the idea). Say where the full definition lives.
- Prefer linking to a sample in `examples/` over writing a long example in the page.

## Link check

`cargo self-test` checks every relative link in `docs/**/*.md` and the root `*.md` files: the target file or folder must
exist, and a `#anchor` into a Markdown file must match one of its headings (GitHub style). External `http(s)://` links
are not checked. Links inside code blocks and inline code are ignored.

## Style

- English, plain Markdown that renders on GitHub.
- Short sentences, active voice, second person ("you").
- One topic per page. If a section grows past a screen or two, give it its own page.
- When a user-facing feature changes, update the docs and both `README.md` and `README.tr.md` in the same change.
