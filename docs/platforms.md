# Native host, dependencies, and packaging

Centola runs as a native `eframe`/`egui` application. It has no webview,
JavaScript runtime, embedded browser, or HTTP server. The backend runs
in-process and every git operation shells out to the `git` CLI.

## Runtime dependency matrix

| Platform | Window/input stack | File dialog | Terminal | Credentials/config |
| --- | --- | --- | --- | --- |
| Linux X11 | winit X11 backend, XKB | `rfd` xdg-portal (default) or GTK fallback | ConPTY equivalent via `portable-pty` (`forkpty`) | POSIX `0600` files in `0700` directories |
| Linux Wayland | winit Wayland backend, `libxkbcommon`; window `app_id` is `dev.centola.Centola` | `rfd` xdg-portal (default) or GTK fallback | `portable-pty` | POSIX permissions |
| Windows | winit Win32 backend | native `rfd` dialog | `portable-pty` ConPTY | ACLs on config and session files |
| macOS | winit AppKit backend | native `rfd` dialog | `portable-pty` | POSIX permissions |

Linux build requirements are the usual eframe/winit set: X11 or Wayland
development headers, `libxkbcommon`, and fontconfig. The default file-dialog
backend uses the XDG desktop portal. Distributions or sessions without a
portal can build the GTK fallback:

```sh
cargo build --release --no-default-features --features gtk-fallback
```

The fallback requires GTK 3 development headers. Packaging builds should
smoke-test that a portal (or the compiled fallback) is present before
declaring the desktop entry usable.

## Agent sandbox

All three agents' `bash` tools run in a container, never on the host. The
reviewer and auditor require the sandbox to start; the coder may fall back to
a structured-tools-only run when the auto-selected Docker runtime cannot start.
The repository's `.git` is mounted read-only in every sandbox except opt-in
main-worktree and conflict-fix coder sessions, so the agent image must include
`git`. Each session gets its own persistent sandbox container
(named `centola-sandbox-<repo-name>-<session-hash>`, where the hash is the same
short hash as the session scratch branch) derived from the Containerfile;
stopping leaves the container in place, so its writable filesystem layer keeps
installed tools and dependency caches across
runs without any `commit` step. Per-repository compiler output also lives in
`.centola-build-cache-<repo-key>` beside the scratch worktrees, so Rust
`CARGO_TARGET_DIR` artifacts survive worktree discard; Clean rebuild removes
these build caches too. The default Containerfile includes
`build-essential` for linking. The container is created on first use and reused
across runs and restarts. Stale config-hash containers are removed when a
repository starts a new configuration, and the Sandboxes section at the bottom
of the sidebar can reload, stop, or remove inactive Centola containers (including
orphans left by a crash).
Running orphaned containers are also stopped at backend startup and on
shutdown. Live sandboxes and open agent session tabs hold cross-process locks,
so cleanup or a startup sweep never stops or removes a container that an
active session still uses, even when the cleanup runs from another Centola
process (CLI or server). Rebuild sandboxes refreshes the image and resets the
containers, reusing cached layers where possible, while Clean rebuild bypasses
the build cache. Progress and build output appear in a dialog. The sandbox runtime is selected automatically unless pinned in
Settings → Sandbox:

- **Docker** on Linux, macOS, and Windows when a working daemon is available.
- **Apple container** on macOS 26+ Apple silicon when the `container` CLI is
  installed and `container system start` has been run.
- **WSL container** (`wslc.exe`) on Windows 11 with WSL 2.9.3+, used only when
  Docker is unavailable on Windows.

Docker keeps the hardening flags compatible with a writable container layer
(PID limit, init, capability defaults). Apple container drops `--pids-limit` in
favour of a `nproc` ulimit. WSL containers use `start`/`stop` and Windows drive
paths for bind mounts. "Share the GPU with the container" in Settings → Sandbox
(off by default) passes the host GPU devices through to Docker and WSL sandbox
containers; Apple container has no GPU device passthrough. "Allow Docker in the
container" in Settings → Sandbox (off by default) mounts the host Docker socket
into Docker sandbox containers so the docker CLI works inside them. The default
sandbox image also includes the Vulkan userspace drivers (`libvulkan1`,
`mesa-vulkan-drivers` with lavapipe, and `vulkan-tools`) so WebGPU works in
Chromium, with or without host GPU passthrough. The default image's entrypoint
starts an `xterm` session on the sandbox display in addition to `openbox` and
`x11vnc`.

Sandbox function plugins add optional host-side tools to the coder, reviewer,
and auditor. The Firecrawl plugin exposes `firecrawl_search`, `firecrawl_scrape`,
and `firecrawl_extract`; it requires `Allow network in the container`, defaults
to the cloud URL `https://api.firecrawl.dev`, and takes an API key stored in the
0600 config file; a self-hosted instance on localhost can omit the key.
Enabling it warns that requests and retrieved content can expose sensitive
repository or environment information. The Browser plugin adds `browser_run`,
which launches Chromium inside the session's sandbox container (the default
Containerfile carries a commented Chromium install), drives it over the DevTools
protocol through a `docker exec -i` byte relay (Docker only), and returns
console/page errors, failed requests, the final URL, a DOM snapshot, and an
optional screenshot on the host. Chromium runs headless unless the VNC viewer
is enabled for the sandbox; with VNC enabled it runs on the sandbox X11 display
when a live display exists (the default Containerfile installs `xvfb`,
`openbox`, `x11vnc`, and `xterm` and its `ENTRYPOINT` starts Xvfb on `:99` at
the fixed 1920x1080 resolution, openbox, optional x11vnc, and an `xterm`
session) and opens its window
maximized to the full display, falling back to headless rendering otherwise; it
starts on the first `browser_run` and stops with the container. Plugin
credentials are resolved from current settings at start/resume time and are
never written to session or checkpoint files.

## Host behavior

- One instance per user session; a second launch exits without opening a
  second window.
- The first command-line argument may be a repository path; otherwise the
  last workspace is restored.
- The repository field accepts a path or a `~/`-prefixed path, and the folder
  button opens the native picker.
- Window icons are painted at startup for the window manager, and the same
  crab mark ships as `packaging/linux/centola.svg` for the desktop entry.
  Native `.ico` and `.icns` assets are generated from that SVG by
  `scripts/make-icons.sh`.
- The window is associated with the installed desktop entry on both display
  servers: Wayland uses the `dev.centola.Centola` app id, and X11 uses
  the `centola` executable name (both are covered by `StartupWMClass`), so the
  icon appears in the GNOME overview and dock.
- When no system-wide entry is installed, or when running from an AppImage,
  the app writes a matching per-user entry and icon under `XDG_DATA_HOME` and
  refreshes the desktop/icon caches. This mirrors packaged installs, so the
  overview and dock show the centola mark instead of a generic icon.
- Only `http` and `https` links are handed to the operating system.

## Packaging

| Target | Command | Outputs |
| --- | --- | --- |
| Linux | `scripts/package-linux.sh` | `.deb`, staged tree, AppImage when `appimagetool` is available |
| Windows | `scripts/package-windows.ps1` | portable `.zip`, NSIS installer when `makensis` is available, MSI when WiX `candle`/`light` are available |
| macOS | `scripts/package-macos.sh` | universal `.app` and `.dmg`; signed/notarized when `CODESIGN_IDENTITY`/`NOTARY_PROFILE` are set |

Packaging is deliberately separate from `cargo build`; every script accepts a
`VERSION` override and writes under `dist/`.

### Native assets and platform integration

- `packaging/windows/centola.ico` is embedded into `centola.exe` together with
  version metadata and an application manifest (Per-Monitor V2 DPI awareness,
  long-path support). Release builds use the Windows GUI subsystem, so no
  console window is attached. The NSIS and WiX installers reuse the icon for
  their shortcuts and Add/Remove Programs entry.
- `packaging/macos/centola.icns` is installed at
  `centola.app/Contents/Resources/centola.icns` and referenced by
  `CFBundleIconFile`. The bundle also carries `LICENSE`, and the DMG includes an
  `/Applications` alias.
- Regenerate both icons from `packaging/linux/centola.svg` with
  `scripts/make-icons.sh`. The script needs `rsvg-convert`, `icotool`, and
  `png2icns`; the generated files are committed so CI runners do not need those
  tools.

### GitHub Actions artifacts

The `package` job builds Linux, Windows, and macOS on native runners and uploads
`centola-linux`, `centola-windows`, and `centola-macos`. A tag matching `v*`
publishes the release assets (`.dmg`, `.zip`, `.exe`, `.msi`, `.deb`, AppImage)
through the `release` job.

### Unsigned macOS builds

Without a Developer ID certificate the `.app` is unsigned and not notarized.
Gatekeeper will warn on first launch; users can right-click the app and choose
Open, or remove the quarantine attribute. Release builds should set
`CODESIGN_IDENTITY` (and optionally `NOTARY_PROFILE`) in CI secrets. The build
script signs the app before creating the DMG and, when a notary profile is
provided, submits and staples the DMG.

In GitHub Actions, provide `MACOS_CERTIFICATE` (base64-encoded `.p12`) and
`MACOS_CERTIFICATE_PASSWORD` to import the signing identity, set
`MACOS_CODESIGN_IDENTITY` to the Developer ID name, and optionally provide
`MACOS_NOTARY_PROFILE`, `MACOS_NOTARY_APPLE_ID`, `MACOS_NOTARY_TEAM_ID`, and
`MACOS_NOTARY_PASSWORD` to create and use a `notarytool` keychain profile.
Missing secrets produce an unsigned build rather than failing the workflow.
