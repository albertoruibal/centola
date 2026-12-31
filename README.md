# Centola

Centola is a fully native local git GUI with AI agents.
It is a ground-up Rust implementation: no webview, no JavaScript, no Electron or
Tauri in the desktop app. The `egui`/`eframe` desktop app talks to an in-process
backend that shells out to the `git` CLI, so git behavior stays the same while
the UI and host are native on Linux, Windows, and macOS. An optional local web
interface for the Coder can be enabled in Settings → AI coder and opened in
your own browser.

It supports a commit graph, commit / merge / rebase (interactive and
non-interactive) / cherry-pick / revert, tags, branches and remotes, stash,
file-level conflict resolution, submodules, worktrees, editing files and commit
messages in existing commits, an embedded terminal, multiple repositories in
tabs, and a file editor with search, replace, and git blame.
Its agents provide forge-agnostic (GitLab / GitHub) review of merge
requests, pull requests, individual commits, and branch diffs in the Centola
Reviewer window, a coding-agent harness in the Centola Coder window, and a
read-only security Auditor in the Centola Auditor window.

![Centola: commit graph, branches, and commit details](docs/centola.png)

## Workspace

| Crate | Purpose |
| --- | --- |
| `git-centola-types` | Wire types for commands, events, models, review, and sessions |
| `git-centola-core` | Settings/secrets, paths, process execution, HTTP, and agent protocol primitives |
| `git-centola-git` | Repository operations, history, worktrees, submodules, and diff parsing |
| `git-centola-forge` | GitHub/GitLab detection and forge clients |
| `git-centola-ai` | AI providers, completions, model discovery, and commit messages |
| `git-centola-agent` | Coder, reviewer, and auditor loops, tools, sandbox, skills, and sessions |
| `git-centola-backend` | Command dispatcher, events, repository registry, and watching |
| `git-centola-web` | Isolated HTTPS server, auth, and embedded browser UI for the Coder |
| `git-centola-ui` | `eframe`/`egui` desktop app, dialogs, diff, graph, terminal |
| `git-centola-cli` | Headless `centola-cli` command surface and NDJSON server for automation |
| `git-centola` (root) | Desktop binary (`centola`) |

## Build and run

Requirements are the usual `eframe`/`winit` set: a Rust 1.95+ toolchain, X11 or
Wayland development headers, `libxkbcommon`, and fontconfig on Linux.

```sh
cargo build --release
cargo run
```

Linux distributions or sessions without an XDG desktop portal can build the
GTK file-dialog fallback:

```sh
cargo build --release --no-default-features --features gtk-fallback
```

The first command-line argument may be a repository path; otherwise the last
workspace is restored. Only one instance runs per user session.

## Configuration and data

Centola uses XDG-style paths on every platform.

- Settings and secrets: `~/.config/centola/config.json` (POSIX `0600`,
  Windows ACL equivalent) or the `CENTOLA_AI_API_KEY`,
  `CENTOLA_GITLAB_TOKEN`, `CENTOLA_GITHUB_TOKEN`, and
  `CENTOLA_FIRECRAWL_API_KEY` environment overrides.
- Sessions: `~/.config/centola/sessions/` (`0700` directory, `0600` files,
  Windows ACL equivalent; at most 12 review, 12 coder, and 12 audit sessions
  per repository, plus their shared prompt journals; paused coder checkpoints
  are kept beyond the cap). Each session also keeps a prompt/response
  transcript; coder sessions accept follow-up prompts while running or after
  they finish.
- Skills: each repository may keep its own skills under `.agents/skills/<id>/SKILL.md`
  in its working tree; those take precedence over the global skill store at
  `~/.config/centola/skills/<id>/SKILL.md` (override with `CENTOLA_SKILLS_DIR`).
  Skills use one directory per skill with simple front matter
  (block-scalar and quoted descriptions included; up to 256 KiB per document and
  4096 characters per description). Skills are never injected into prompts. Settings → Plugins turns on the
  `skill_search` and `skill_get` tools for the coder, reviewer, and auditor;
  agents add or edit repository skills with the normal repository file tools
  rather than a dedicated skill-writing function. The Skills entry only appears in the
  sidebar once skills are enabled. The Skills page lists, enables, edits, and
  removes global skills in a table, and its title bar holds New skill, Download skill
  sets (a dialog choosing a known repository or a custom GitHub URL), and
  Reload. New skill and Edit skill open a scrollable popup editor so a
  long SKILL.md never pushes its Save and Cancel buttons out of the window. Downloading skill sets requires container network access in
  Settings → Sandbox.
- Logs: `$XDG_STATE_HOME/centola/log/` (default `~/.local/state/...`).
- Scratch worktrees: `$XDG_STATE_HOME/centola/worktrees/` (default `~/.local/state/...`).
- UI layout: `$XDG_STATE_HOME/centola/ui-state.json`.
- Agent sandbox (coder, reviewer, and auditor bash): all agents share one
  Containerfile, runtime, network setting, shell timeout, GPU sharing, Docker in
  Docker, and worktree root under Settings → Sandbox. A repository can override the shared
  Containerfile with `.agents/Dockerfile.agents` at its root; that image is
  built with the repository root as build context so `COPY` can reference
  repository files. Every sandbox Dockerfile must define an `ENTRYPOINT` that
  keeps the container alive. The effective image is rebuilt with Docker's layer cache
  before each run, and changes recreate only that session's container.
  Settings → AI coder also has an opt-in "Enable VNC viewer tab" switch and an
  on-by-default "Include repository instruction files" switch that adds
  `AGENTS.md`, `CLAUDE.md`, `GEMINI.md`, `.cursorrules`, and similar files from
  the worktree root to the coder system prompt. When the VNC switch is on,
  every coder sandbox starts an x11vnc server on port 5900 and publishes it on
  a unique `127.0.0.1` port; each coder session gets a VNC tab that connects to
  that port with a built-in Rust VNC client (`vnc-rs`) and forwards mouse and
  keyboard input. Port publishing needs container networking, so enabling the
  switch also allows network in the coder sandbox. The sandbox image's own
  `ENTRYPOINT` starts Xvfb on `:99` (1920x1080), a light window manager
  (`openbox`), and (when VNC is enabled) `x11vnc` plus an `xterm` session for an interactive
  terminal; the harness only launches
  Chromium. The image also ships the Vulkan userspace drivers
  (`libvulkan1`, `mesa-vulkan-drivers` with the lavapipe software device, and
  `vulkan-tools`) so WebGPU works in Chromium; enable "Share the GPU with the
  container" to use a host Vulkan device. The image must install `xvfb`,
  `openbox`, `x11vnc`, and `xterm` — the default
  Containerfile does so and defines the entrypoint. Each session has its own
  sandbox container, kept alive while its tab is open (including coder web
  tabs). The
  runtime is selected automatically among Docker, Apple container (macOS 26+
  on Apple silicon, after `container system start`), and WSL containers
  (Windows 11 with WSL 2.9.3+); it can be pinned in Settings → Sandbox. Docker
  is preferred on Windows and WSL is used only when Docker is unavailable. The
  default image includes the Auditor's static scanners. The image is built on
  first use and reused across runs and restarts; use Rebuild sandboxes in
  Settings → Sandbox to refresh it (reusing cached layers) or Clean rebuild to
  bypass the cache. The Sandboxes section at the bottom of the sidebar lists
  Centola sandbox containers in a table and can stop or remove inactive ones
  (including orphans left by a crash); running orphans are stopped at startup
  and shutdown. The rebuild's progress
  and build output appear in a dialog
  with a log. Function plugins can be enabled in Settings → Plugins; the
  Firecrawl plugin adds host-side web search, scrape, and extract tools to all
  three agents, requires container network access, and can expose sensitive
  information to the configured Firecrawl service. The Firecrawl URL defaults
  to `https://api.firecrawl.dev`, and its API key is stored locally and never
  echoed or logged. A self-hosted Firecrawl instance on localhost does not
  require an API key.

Secrets are never echoed or logged; settings only expose `hasKey` / `hasToken`.
The coder web interface access token is also stored in `config.json` and kept
between restarts; Settings → AI coder lets you set a new token manually or
regenerate it, and Centola generates one when the interface is enabled without
a token. The web interface listens over HTTPS with a self-signed local CA and
leaf certificate generated on first use and stored under
`~/.config/centola/web-tls`, so the certificate stays the same across restarts;
browsers show a certificate warning until that local CA is trusted. The
certificate names `localhost`, the machine hostname (and its `.local` form),
loopback addresses, and the configured bind IP, and the Host header check
accepts those same names — so `https://<hostname>:<port>` works as well as
`https://127.0.0.1:<port>`.

Exclude globs (Settings → General, one glob per line, matched against
repo-relative paths, defaulting to `**/dist/**`, `**/node_modules/**`,
`**/*.lock`, and `**/*.min.js`) are skipped by AI review, AI audit, and the
repository file watcher, so edits inside them do not refresh the git tab.

## Headless automation

The CLI runs a single command against a repository, executes a raw JSON command,
or acts as a long-lived NDJSON server. It shares the exact backend used by the
desktop app.

```sh
# One-shot commands
cargo run -p git-centola-cli -- status /path/to/repo
cargo run -p git-centola-cli -- log /path/to/repo 20

# Raw typed command (same JSON shape as the command enum)
cargo run -p git-centola-cli -- exec '{"type":"log","repo":1,"limit":5}'

# Server: read one CommandEnvelope per stdin line, write one Event per stdout line
cargo run -p git-centola-cli -- serve
```

The server is useful for end-to-end tests: it accepts every command in
`git-centola-types`, emits `command_completed` / `command_failed` plus
`activity_changed`, and exits on `{"type":"shutdown"}`.

## Testing

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- Backend integration tests use deterministic fixture repositories (pinned
  author, committer, date, timezone, and CRLF) and `insta` goldens.
- `crates/git-centola-ui/tests/key_screens.rs` uses `egui_kittest` for headless
  dialog interaction tests and accessibility-tree snapshots.
- `docs/parity.md` is the command/dialog/action coverage matrix and manual
  sign-off record; a conformance test keeps it in sync with `CommandKind::ALL`.
- CI runs format, clippy, tests, and `cargo-deny`/`cargo-audit` on Ubuntu,
  Windows, and macOS; native packaging runs on non-PR pushes.

## Packaging

| Target | Command | Outputs |
| --- | --- | --- |
| Linux | `scripts/package-linux.sh` | `.deb`, staged tree, AppImage when `appimagetool` is available |
| Windows | `scripts/package-windows.ps1` | portable `.zip`, NSIS installer, MSI when WiX is available |
| macOS | `scripts/package-macos.sh` | universal `.app` and `.dmg`; signed/notarized when `CODESIGN_IDENTITY` / `NOTARY_PROFILE` are set |

Packaging is separate from `cargo build` and writes under `dist/`. See
`docs/platforms.md` for the runtime dependency matrix and unsigned macOS notes.

Native platform icons live at `packaging/windows/centola.ico` and
`packaging/macos/centola.icns`; regenerate them from the SVG mark with
`scripts/make-icons.sh` (requires `rsvg-convert`, `icotool`, and `png2icns`).
Windows release binaries use the GUI subsystem, embed the icon and version
metadata, and ship portable zip, NSIS, and WiX installers. macOS bundles include
the icon and `LICENSE`; the DMG contains an `/Applications` alias.

GitHub Actions runs checks on all three platforms for pushes and pull requests,
packages them on non-PR pushes, and the `v*` tag workflow publishes the `.dmg`,
`.zip`, `.exe`, `.msi`, `.deb`, and AppImage assets to a GitHub Release. macOS signing and notarization are opt-in
through the `MACOS_CERTIFICATE`, `MACOS_CERTIFICATE_PASSWORD`,
`MACOS_CODESIGN_IDENTITY`, `MACOS_NOTARY_PROFILE`, and `MACOS_NOTARY_*` secrets.

## License

Centola is released under the MIT License. See `LICENSE`.
