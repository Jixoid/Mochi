# Working together (mochi-server)

> **Stability:** Evolving

`mochi server` (the `mochi-server` binary) hosts projects so that several people (each in their own Mochi Studio) and AI agents (through
[MCP](mcp.md)) edit the same scenes at the same time. It has no window, so it runs on any machine the others can reach.

## Starting a server

```sh
mochi server --init --project path/to/game   # writes server.ron with that project (default: the current folder
                                             # when it is a project), example users and fresh tokens
mochi server                                 # serves what server.ron lists
```

`mochi server` reads `server.ron` from the current folder if there is one, otherwise from the user config folder
(`~/.config/mochi/server.ron` on Linux, `%APPDATA%\Mochi\config` on Windows), which is also where `--init` writes it;
`-c <file>` names another. The file holds every user's token, so `--init` makes it readable by you only.

`server.ron` lists the address to listen on, the projects (a name and a folder, relative to the file) and the users:

```ron
(
    listen: "0.0.0.0:7270",
    projects: [(name: "game", dir: "game")],
    users: [
        (id: "alice", name: "Alice", kind: Human, role: Editor, token: "<at least 16 characters>"),
        (id: "bob", name: "Bob", kind: Human, role: Viewer, token: "..."),
        (id: "claude", name: "Claude", kind: Agent, role: Editor, token: "..."),
    ],
)
```

The fields are defined in [`crates/mochi_server/src/config.rs`](../../crates/mochi_server/src/config.rs).
`Editor`s change scenes; `Viewer`s only watch. Each user logs in with their token, and every Studio window or MCP
client a user opens is its own session.

On Linux, the packages install a systemd unit, `mochi-server.service`, that serves `/var/lib/mochi-server/server.ron`
(create it with `sudo mochi-server --init -c /var/lib/mochi-server/server.ron` and keep the projects in that folder),
then `sudo systemctl enable --now mochi-server`.

The connection is plain TCP for now: run the server on a network you trust, or reach it through an SSH tunnel
(`ssh -L 7270:localhost:7270 <server>`).

## Connecting Studio

In Mochi Hub (`mochi hub`), open **Servers**, enter the address, the project (only when the server hosts several)
and your token, then **Save and Connect**. Saved servers are listed below the form: **Connect** opens one again,
**Remove** forgets it. From a terminal:

```sh
MOCHI_TOKEN=<token> mochi studio --server <host>:<port> [--project <name>]
```

Without `MOCHI_TOKEN`, Studio and `mochi mcp --server` use the token saved for that address. Studio saves every
server it logs in to. The list is `servers.ron` in the user config folder (`~/.config/mochi` on Linux), readable only
by you.

Studio copies the project's files into the user cache folder and keeps the copy up to date while files change on the
server. The scenes themselves live on the server: every edit goes there and comes back to everyone else.

- The title bar names the others in the scene, the inspector shows who is editing which component of the selected
  entity, and the console lists their edits.
- Undo (Ctrl+Z) steps back only your own edits.
- Save (Ctrl+S) writes the scene on the server.
- Actions that write project files themselves (Save as Prefab, Apply to Prefab, Extract Materials, moving files) are
  not available while connected.

## Without a server

A Studio started without `--server` hosts its project in-process the same way, so `mochi studio --mcp` gives agents
the same tools, locks and per-user undo on a single machine.
