# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this project is

`miao`（user-visible name 「喵～」, bundle ID `io.github.kkoshin.miao`）is a macOS proxy client (Rust + GPUI via `gpui-kit`) that bundles the meow-rs/Clash-compatible core. The user pastes a subscription URL once; the app installs a root LaunchDaemon, generates a TUN-mode config, and reads the core's local REST API for the UI. User-facing strings and the README are Simplified Chinese; code comments and docstrings are English.

The workspace has three crates; `miao-app` is the default member, so bare `cargo build` / `cargo run` / `cargo test` only cover it. The GUI binary is named `miao`. Use `-p <crate>` or `--workspace` for everything else.

Pinned toolchain: Rust `1.100.1` (`rust-toolchain.toml`), `gpui-kit = "=0.11.0"`, edition 2024. Building GPUI requires macOS 13+ and a full Xcode 15.2+ (`xcrun metal`); Command Line Tools alone are not enough.

The sibling directory `../meow-headless` is the legacy root-only headless setup this app replaces. It is not part of this workspace. Its sanitized `build-config.rb` is copied into `crates/miao-service/tests/fixtures/build-config.reference.rb` and is the golden reference for config generation.

## Commands

### Develop and run

```bash
make dev-core          # stage target/dev-core/{meow,miaoctl,Country.mmdb}
cargo run              # open the app (managed mode)
cargo run -- --check   # print a headless status summary, no window
```

`make dev-core` does not download anything. It copies the core from `$MIAO_CORE_DIR` or `vendor/core/` (gitignored) and builds a debug `miaoctl`. The app discovers resources via `$MIAO_CORE_DIR`, `Contents/Resources/core`, or `target/dev-core`.

External/debug mode (bypasses managed service): `--api-url <url>`, `--secret <token>`, or `MIAO_API_URL` / `MIAO_API_SECRET`. `RUST_LOG` defaults to `warn,miao_app=info`.

### Tests and checks

```bash
make check      # cargo check --workspace --all-targets
make test       # cargo test --workspace
make fmt        # cargo fmt --all
make clippy     # cargo clippy --workspace --all-targets -- -D warnings

cargo test -p miao-core
cargo test -p miao-service
cargo test -p miao-service --test proxy        # switch policy, cooldown, audit
cargo test -p miao-service --test mcp          # MCP protocol, grant scopes, rules
cargo test -p miao-service --test config       # golden vs Ruby reference builder
cargo test -p miao-service --test service      # prefix install, manifest, upgrade
cargo test -p miao-app --lib                  # theme parsing, region labels

# single test
cargo test -p miao-service --test proxy a_recent_change_is_rate_limited
cargo test -p miao-core quota
```

Tests need neither root nor a real core: `miao-core` and `proxy`/`mcp` tests use `tiny_http` mock meow APIs, and `service` tests use fake core scripts under a temporary `--prefix` (which skips launchctl).

Regenerate the config golden only after intentionally changing the Ruby reference:

```bash
cd crates/miao-service/tests/fixtures
MEOW=1 MEOW_LOG_LEVEL=warning /usr/bin/ruby \
  build-config.reference.rb subscription.sanitized.yaml expected-meow.yaml
```

The Rust test compares YAML semantically, not byte-for-byte.

### Offline config inspection

```bash
cargo run -p miao-service --bin miaoctl -- build-config <subscription.yaml> /tmp/config.yaml
cargo run -p miao-service --bin miaoctl -- validate \
  --core target/dev-core/meow --run-dir target/dev-core --config /tmp/config.yaml
```

### Packaging and visual review

```bash
make bundle      # scripts/package-macos.sh -> dist/Miao.app (ad-hoc signed)
make snapshot    # GPUI Metal offscreen render of the live UI -> /tmp/miao.png
cargo run -p miao-app --features snapshot --example snapshot -- \
  http://127.0.0.1:9090 /tmp/miao.png [group|settings|stopped|about]
```

The snapshot example uses GPUI's headless Metal renderer, so it needs no Screen Recording permission. It fetches a live snapshot from the API.

`make bundle` only builds the host architecture. CI (`.github/workflows/build-macos.yml`) builds x86_64 natively on `macos-15-intel` and arm64 natively on `macos-15`; GitHub's arm64 hosted pool is often capacity-constrained, so the arm64 job is best-effort (`continue-on-error`) and the package job cross-compiles the arm64 slice on Intel whenever the native artifact is missing. The package job then `lipo`s `miao`, `miaoctl` and the meow core into one universal `Miao.app`, producing zip/DMG and publishing a GitHub Release for `v*` tags. The meow release and `Country.mmdb` are pinned by version and sha256 at the top of the workflow; bump them together. The Intel image retires in Aug 2027, at which point packaging and the x86 cross-compile must move to arm64. `scripts/package-macos.sh` accepts `MIAO_BIN_DIR`, `MIAO_CORE_DIR`, `MIAO_VERSION` and `MIAO_BUILD_NUMBER` so both local and CI packaging share one bundle layout and signing path.

The release profile is size-oriented (`opt-level = "z"`, fat LTO, `codegen-units = 1`, `strip = true`); a cold rebuild takes roughly 12 minutes on the reference Intel Mac. `panic = "abort"` is deliberately **not** set because GPUI uses `catch_unwind` internally. If UI responsiveness matters more than bundle size, raise `opt-level` to `"s"` or `3` and rebuild.

### miaoctl (installed at `/Library/Application Support/miao/bin/miaoctl`)

```bash
cargo run -p miao-service --bin miaoctl -- status --json
cargo run -p miao-service --bin miaoctl -- proxy status --json
cargo run -p miao-service --bin miaoctl -- proxy list --group 节点选择
cargo run -p miao-service --bin miaoctl -- proxy test --group 节点选择
cargo run -p miao-service --bin miaoctl -- proxy switch --region TW --fastest --dry-run --json
cargo run -p miao-service --bin miaoctl -- agent enable --scopes read,test,switch,rules [--duration 1h]
cargo run -p miao-service --bin miaoctl -- agent status
cargo run -p miao-service --bin miaoctl -- agent disable
cargo run -p miao-service --bin miaoctl -- mcp    # stdio MCP server
```

`miaoctl proxy` exit codes: `2` usage/policy rejection, `3` API unreachable. `--json` writes structured errors to stderr. Changing switches have a 2-second cooldown (`--force` bypasses); `--dry-run` and no-op selections do not.

System lifecycle commands (`install`, `upgrade`, `start`, `stop`, `uninstall`, `reconfigure`, `update`) require root unless using `--prefix <dir>`, which implies a staging install and skips launchctl. The app invokes them through the macOS admin prompt; tests and local experimentation should use `--prefix`.

## Architecture

### Crate boundaries

Dependency direction is one-way and intentional:

- **`miao-core`** — no GPUI, no service/root code. Owns the synchronous `MiaoClient` (`ureq`), raw/normalized meow API models (`Snapshot`), quota parsing, region matching (flags/codes/names), the pure selection policy (`selection.rs`), and the UI-independent `Model` reducer + `NodeRow` projection (`state.rs`).
- **`miao-service`** — depends on `miao-core`, no GPUI. Owns config generation (`config.rs`), install/upgrade/service state (`installer.rs`, `service.rs`, `paths.rs`), subscription download/update (`subscription.rs`), admin prompt (`authorize.rs`), shared proxy control (`proxy.rs`), custom DIRECT rules (`rules.rs`), agent grants (`agent.rs`), the MCP server (`mcp.rs`), and the `miaoctl` binary.
- **`miao-app`** — lib + bin `miao`, depends on both. Owns GPUI UI, theme, window/task orchestration (`app.rs`) and `ui/*`. The lib target exists so the offscreen `snapshot` example can render the real view.

Keep domain logic out of `miao-app`: the UI must stay a thin renderer over `miao_core::Model`, and `miaoctl`/MCP/UI must share policy rather than reimplement it.

### Startup and UI data flow

`crates/miao-app/src/main.rs` parses the small CLI, loads `AppSettings`, creates `ServiceController::system()`, discovers bundled resources, installs the embedded theme, and opens the gpui-kit window. Managed mode is the default; external mode exists only for development.

`app_menu::init` binds the app-level actions (About, hide, show all, quit) and the menu bar installed by `app_menu::menus`. The standalone About window (`ui/about.rs`) shows the version, build time and git commit captured by `crates/miao-app/build.rs` at compile time; `assets::MiaoAssets` serves gpui-kit's icon catalog plus the embedded app icon.

Inside `app.rs`, `MiaoApp` owns the client, model, settings, service controller and all foreground task handles:

- **Snapshot polling** is sequential: `/proxies` (required) plus best-effort `/version` and `/configs`, then `/connections` totals; after the whole request completes it waits 3 seconds. A bounded `smol::channel` wakes it immediately for manual refresh or after a switch, so requests never overlap.
- **Service-status polling** runs every 8 seconds and refreshes `ServiceState`, `last-update.json` and `quota.json`.
- **HTTP is synchronous `ureq` executed inside `cx.background_spawn`.** There is deliberately no tokio and no network I/O on the UI thread.
- `Model::apply_snapshot` is the pure reducer. `sync_list` projects `Model::node_rows()` into the virtualized `ListState` delegate; GPUI only renders.
- **Switching** validates through `miao_core::selection`, records `pending_switch`, calls `PUT /proxies/{group}`, applies an optimistic `now`, then requests an immediate snapshot. `reconcile_optimistic_selection` keeps the optimistic value for at most 5 seconds until the server agrees.
- **Latency** normally comes from the snapshot's `delay`/`history`; manual group tests call `/group/{group}/delay` and are allowed only for Selector groups. Explicit results override for 120 seconds; members missing from a test response keep their previous latency.
- **Traffic** speed is derived from cumulative `/connections` totals; a gap over 30 seconds resets the rate. On poll failure the UI keeps the last snapshot, marks traffic unavailable and shows an offline banner.

### Managed core lifecycle

The desktop process never performs privileged work itself. `install_managed_with` writes a user-private request JSON (`~/Library/Application Support/miao/install-request.json`, mode 0600) and invokes the bundled `miaoctl install --request ...` through `run_as_admin` (`osascript` with argv quoting, so no hand-built shell string). The request carries only choices (subscription URL, direct rules, ports, `allow_missing_groups`), never binary paths.

`miaoctl install` then:

1. Builds the config from the subscription and validates it with the real core (`meow -t`).
2. Stops both labels, waits for the API/mixed ports to become free, and creates the root-owned layout.
3. Copies `meow`, `Country.mmdb` and `miaoctl` from the directory of the running `miaoctl` (never from the request), then `chown`s them to `root:wheel`.
4. Writes `config.yaml`, `options.json`, `subscription-url.txt` and the two LaunchDaemon plists.
5. Runs launchctl in the order `enable` → `bootstrap` → `kickstart -k` for the main job, waits up to 60 seconds for `/version`, then bootstraps the subscription job.
6. Writes `manifest.json` (app/core versions, ports) and best-effort `quota.json`.

LaunchDaemons:

- `io.github.kkoshin.miao` runs `miaoctl run --core ... --run-dir ... --config ...`. `run_core` waits until the **physical** IPv4 default route exists (not `lo0`, not `utun*`), then `exec`s the core with `-d <run-dir> -f <config>`. `KeepAlive` restarts the core.
- `io.github.kkoshin.miao.subscription` runs `miaoctl update` every 86,400 seconds (once per day).

`upgrade` replaces binaries but preserves config, options and the subscription URL. `uninstall` removes plists/manifest; `--purge` deletes the run directory. System-path lifecycle commands refuse to run without root.

### Config generation and subscription pipeline

`miao-service/src/config.rs` is a Rust port of the old Ruby builder:

- Parses a Clash-format subscription with `serde-saphyr` and forces runtime settings: `mode: rule`, mixed/API ports (default 7890/9090), external controller `127.0.0.1:{api_port}`, `allow-lan: false`, IPv6, unified delay, TUN (`lwip`, auto-route), fake-IP DNS, `profile.store-selected`.
- Filters subscription metadata pseudo-nodes (`剩余流量`, `套餐到期`) everywhere.
- Tunes the `自动选择` group and injects `{region}-自动` `url-test` groups for regions with at least two matching nodes, prepending them to the primary group (`节点选择`).
- Prepends custom DIRECT rules and removes duplicates. `allow_missing_groups` lets third-party subscriptions keep their own group names; the app passes `true` at install time.
- The install, reconfigure and subscription-update paths validate the generated YAML with the actual core before writing or hot-reloading it. The offline `build-config` command only emits YAML and does not validate it.

The daily updater reads the **root-owned** `subscription-url.txt`, downloads with a Clash-Verge user agent, IPv4-first DNS ordering, four attempts with backoff and an 8 MiB cap, then builds/validates. If the generated config is unchanged it skips `PUT /configs`; otherwise it cold-reloads (brief connection drop) and atomically replaces `config.yaml`. `last-update.json` records success/change/error. Quota comes from the `subscription-userinfo` response header into `quota.json`; the snapshot can also carry quota info nodes, and the sidebar falls back to `quota.json` when it does not.

### Shared selection policy, CLI and MCP

`miao-core/src/selection.rs` is the single policy used by the UI, `miaoctl proxy` and MCP:

- Only Selector groups accept manual choices; URLTest/Fallback/LoadBalance groups are deliberately read-only.
- Subscription info nodes are never selectable, and the target must be an actual member of the group.
- Region queries accept codes (`TW`), Chinese names (`台湾`) and English names; ambiguous matches are rejected unless `--fastest` is used.
- `--fastest` requires latency data; run `miaoctl proxy test` first if needed.

`miao-service/src/proxy.rs` implements status/listing/testing/switching/verification on top of that policy. It verifies a switch by re-reading the snapshot (up to 4 attempts, 150 ms apart), applies the 2-second cooldown, and appends an entry to `~/Library/Application Support/miao/agent-audit.jsonl` (rotated at 2 MiB). `MIAO_AGENT` names the caller for CLI audit entries.

Agent access is opt-in through `~/Library/Application Support/miao/agent.json` (scopes `read`, `test`, `switch`, `rules`; optional expiry). The MCP server re-reads this file on **every** tool call, so revoking in the settings window takes effect immediately. `miaoctl mcp` speaks newline-delimited JSON-RPC 2.0 over stdio: only protocol messages may go to stdout, diagnostics must go to stderr. It exposes `proxy_status`, `proxy_list`, `proxy_test`, `proxy_switch`, `proxy_audit`, `rules_list`, `rules_add`, `rules_remove`, `rules_apply`. Grant checks are safe defaults, not a sandbox: direct calls to `127.0.0.1:9090` still bypass them.

Custom DIRECT rules are stored in the user's `settings.json` (`custom_direct_rules`). Adding/removing through MCP only saves by default; `apply=true` or `rules_apply` runs `miaoctl reconfigure` as admin, which rebuilds and hot-reloads the config.

### Storage layout

System, root-owned (`/Library/Application Support/miao/`):

```text
bin/{meow,miaoctl}
Country.mmdb
config.yaml  options.json  subscription-url.txt
manifest.json  last-update.json  quota.json
log/{miao.log,update.log}
tmp/
```

LaunchDaemons: `/Library/LaunchDaemons/io.github.kkoshin.miao.plist` and `io.github.kkoshin.miao.subscription.plist`.

Per-user (`~/Library/Application Support/miao/`):

```text
settings.json             # custom_direct_rules + cached subscription URL for the settings window
agent.json                # MCP grant
agent-audit.jsonl         # append-only audit trail
install-request.json      # app -> root installer request
reconfigure-options.json  # app -> miaoctl reconfigure
```

Defaults: API `127.0.0.1:9090`, mixed proxy `7890`, TUN/fake-IP. Ports are stored in `manifest.json`/`options.json`; there is currently no UI for ports, system proxy, or TUN toggles.

## Invariants and gotchas

- **Automatic groups stay read-only.** Do not add manual pinning or group testing for URLTest/Fallback/LoadBalance; it would clear the kernel's manual-pin state and silently change routing.
- **Filter info nodes everywhere**: groups, search, node lists and switch targets.
- **Do not duplicate switching policy.** UI, `miaoctl` and MCP must all route through `miao_core::selection` and `miao_service::proxy`.
- **launchctl order matters.** `bootstrap` fails with an I/O error for a disabled label, so always `enable` first. `start` deliberately stops labels before bootstrapping.
- **Root daemons must own their binaries.** After `fs::copy`, the installer `chown`s to `root:wheel`; without it, macOS can preserve a user-writable owner and a root daemon would execute it.
- **Stop jobs before replacing binaries**, and wait for the configured API/mixed ports (default 9090/7890) to be free. Installation tolerates a 60-second core startup window and reports the log tail on failure.
- **Subscription downloads prefer IPv4 and retry** because some networks complete the TCP/TLS handshake over IPv6 but never deliver data. Do not "simplify" the resolver or retries away.
- **No tokio.** `ureq` is synchronous and must stay on GPUI background tasks; never call it from the render thread.
- **GPUI's `svg()` paints an alpha mask tinted by `text_color`**, not the file's own colors. Multicolor artwork such as the app icon must use `img()` with an embedded PNG through `assets::MiaoAssets`.
- **Menu actions dispatch inside the target window's update.** A global `App::on_action` listener must `cx.defer` before touching a window (a nested `window.update` fails with "window not found") or opening another window.
- **Version pins are load-bearing.** `gpui-kit` is exact-pinned and the toolchain is fixed; after any bump, run `cargo test --workspace`, `cargo run -- --check` and `make snapshot` before trusting the UI.
- **macOS-only code paths.** `osascript`, `launchctl`, `ifconfig`, `route` and TUN handling are macOS-specific; do not assume portability.
- **`vendor/core/` and `dist/` are gitignored.** Packaging needs `MIAO_CORE_DIR`, `vendor/core/` or an existing `target/dev-core`; the app/package scripts do not fetch the core.
- **Packaging is ad-hoc signed.** Public distribution still needs Developer ID and notarization; the universal app is built by GitHub Actions, while local `make bundle` only builds the host architecture (`docs/DEVELOPMENT.md` known limitation).
- **Tests must not require root.** Use `--prefix`, `--skip-launchctl`, fake core executables and `MIAO_SETTINGS_PATH` for isolation.
- **Privacy/product constraints:** don't display `/connections` targets or browsing history; the settings window may show the installed subscription address (root-owned file first, user-cached mirror as fallback), but don't surface it elsewhere; don't render emoji flags (use `HK`/`TW`/`JP` badges); quota is a subscription-refresh snapshot, not live usage, and unknown quota text is shown verbatim.

## Where changes go

- New agent/CLI proxy capability: policy in `miao-core/src/selection.rs`, operation and audit in `miao-service/src/proxy.rs`, then expose it through `miaoctl proxy` and `ToolKind` in `mcp.rs`.
- Config or subscription behavior: `miao-service/src/config.rs` / `subscription.rs`; update `tests/config.rs`, the sanitized fixture and golden output together.
- UI work: `crates/miao-app/src/{app.rs,ui/*}`; keep state transitions in `miao_core::Model` and business logic in `miao-service`.
- Install/launchd changes: `installer.rs`, `service.rs`, `paths.rs`; verify with `--prefix` tests and re-check ownership, launchctl ordering and port cleanup.
