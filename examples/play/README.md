# Flow Play

The interactive showcase for Flow (`@intacht/flow` and `@intacht/flow/base`). Run it from the repository root:

```sh
xqua exec -p flow-command --bin flow -- run examples/play
```

Or with an installed `flow` CLI:

```sh
flow run examples/play
```

The Standard APIs page exercises Flow's file, process, TCP, WebSocket, environment and job APIs. For TCP and WebSocket echo actions, start the local peer script in another terminal:

```sh
python3 examples/play/tools/echo.py
```

The helper uses Python's standard library and binds loopback ports `9876` and `9877`. File actions use a temporary directory inside the host's configured data directory and remove it afterwards. Process actions use `echo` and `cat` on Unix or `cmd.exe` on Windows; the host checks the executable grants in `flow.json`.

On the web, the same Standard APIs use WebAssembly helpers, the app's private browser filesystem, and browser WebSocket connections, while process and TCP actions display typed platform errors.

**Request host exit** calls `process.exit(0)` explicitly. Flow Play denies this capability in `flow.json` and displays the expected permission result so the showcase remains open.

AI Chat uses a local Claude or Codex CLI on desktop when available in `PATH`, and uses a scripted streaming simulation on web and mobile (`flow run examples/play --target web`).
