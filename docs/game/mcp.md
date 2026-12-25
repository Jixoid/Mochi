# AI agents in Studio (MCP)

> **Stability:** Evolving

AI agents (Claude Code and other [Model Context Protocol](https://modelcontextprotocol.io) clients) can read and edit
scenes while people work in them. Their edits show up in the viewport, hierarchy and inspector right away and are
tagged in the console with the client's name. Nothing is written to disk until someone saves (`save_scene`, or Ctrl+S
in Studio).

Agents connect to one of two places:

- **A Studio on your machine**, for the scenes it has open. Start it with `--mcp`.
- **A `mochi-server`**, which hosts projects for several people and agents at once. See
  [Working together](collaboration.md).

## Setup with Studio

1. Start Studio with MCP turned on (it is off by default, so no port is opened unless you ask for one):

   ```sh
   mochi studio --mcp path/to/scene.mscene.ron
   ```

   The console shows `MCP server ready on 127.0.0.1:<port>`.

2. Register `mochi mcp` with the client. It connects the client's stdin/stdout to the running Studio. For Claude Code:

   ```sh
   claude mcp add mochi -- mochi mcp
   ```

   With several Studios open, `mochi mcp --project <dir>` picks the one with that project; otherwise it picks the
   newest one.

Studio listens on `127.0.0.1` only, and clients need a token that Studio writes, readable by your user only, to
`~/.local/state/mochi/mcp/` (the state folder of [`UserDirs`](../../crates/mochi_project/src/dirs.rs) on other platforms).
`mochi mcp` reads it for you. A Studio connected to a server (`--server`) does not serve MCP: connect agents to the
server instead.

## Setup with a server

```sh
claude mcp add mochi -e MOCHI_TOKEN=<token> -- mochi mcp --server <host>:<port>
```

The token is the agent's from the server's `server.ron`. Without `MOCHI_TOKEN`, the bridge uses the token saved for
that address in Mochi Hub (see [Working together](collaboration.md#connecting-studio)).

## What clients can do

- **Read:** `list_projects`, `list_scenes`, `scene_info` (who is in the scene, what is locked, unsaved changes),
  `list_entities`, `get_entity`, `get_selection`, `list_components`, `describe_component`, `list_assets`, `read_file`,
  `read_image`, `read_tilemap`, `read_activity` (recent edits, saves and people coming and going).
- **Edit:** `open_scene`, `create_entity`, `create_entities` (many in one step), `delete_entity`, `set_component`, `remove_component`, `set_transform`,
  `rename_entity`, `select_entity`, `save_scene`, `undo`, `redo`.
- **Files and runs**, only in a Studio on your machine, not on a server: `write_file` (scripts, shaders, materials),
  `draw_image`, `make_normal_map` and `paint_tilemap` (pixel art and 2D levels; each gives back a picture of the result),
  `compile` (with the errors of scripts, shaders and scenes) and `run_game`, which runs the saved project in a window
  for some frames and gives back a picture of the last one and the log.
- **Resource:** `mochi://scene/current`, the current scene as text with unsaved edits.

Tools work on the scene the client opened last with `open_scene`, otherwise on the one a person looks at; most take a
`scene` path to name another (and `project` when a server hosts several). Entities are named by the references
`list_entities` returns: the entity's id, or `<instance>/<id>` for an entity of a prefab instance. A name (`Lamp`) or a
path of names (`Corridor/Lamp`) works too when only one entity fits. Component values are
text in the same format as scene files, for example
`set_component(entity, "PointLight", "(intensity: 4.0, color: (1.0, 0.5, 0.2))")`. Only the given fields change unless
`replace` is set. The rules of the inspector still apply: scene settings only on the Environment entity, and entities of
nested prefabs are edited in their own prefab.

The full tool list with argument schemas is in [`crates/mochi_server/src/tools.rs`](../../crates/mochi_server/src/tools.rs).

## Several users

Every person and agent is a separate session with a name (an agent shows as `<client name> (agent)`).

- **Locks.** Changing a component locks that component of that entity for a few seconds; adding, deleting or
  replacing an entity locks the whole entity. Edits that touch something another session holds are refused with who
  holds it; retry later.
- **Undo** steps back the caller's own edits only. An edit that someone else has changed since cannot be undone, and
  the next undo goes on to the one before it.
- **Selection.** `select_entity` shows the others what the agent works on; `get_selection` lists what the others have
  selected.
