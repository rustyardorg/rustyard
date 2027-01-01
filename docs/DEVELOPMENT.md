# Development

Details for working on Rustyard's code. Start with [CONTRIBUTING.md](../CONTRIBUTING.md#work-on-rustyard) for the build commands and rules.

## Repository layout

| Path | What it is |
| --- | --- |
| `crates/core` | Registry, search, file matching and the install engine, plus `rustyard-registry`, the tool CI uses to build the index, and `rustyard-site`, which builds rustyard.store. Shared by everything below. |
| `crates/rustyard` | The CLI, the desktop app (iced) and the local MCP server |
| `crates/api` | Everything api.rustyard.store answers: REST endpoints and the remote MCP server |
| `crates/site-web` | What rustyard.store runs in the browser (search, filters, theme, downloads), compiled to WebAssembly |
| `crates/app-check` | The source review in the New app check: cargo-deny, and Claude reading a submitted app's source |
| `crates/xtask` | Project tasks, below |
| `worker` | The Cloudflare Worker around `crates/api` ([worker/README.md](../worker/README.md)) |
| `link-worker` | The Cloudflare Worker that gives contributors their Discord role ([link-worker/README.md](../link-worker/README.md)) |
| `votes-worker` | The Cloudflare Worker behind App Requests: votes, new requests and counts of searches that find nothing ([votes-worker/README.md](../votes-worker/README.md)) |
| `registry` | App manifests, the programs they replace, and pulled releases |
| `site` | rustyard.store's stylesheet, pictures, fonts, the OpenAPI file and `theme.js`, which sets a picked theme before the page is drawn |
| `packaging` | The AUR package and the `.deb` and `.rpm` builds ([packaging/README.md](../packaging/README.md)) |

The commands of `rustyard-registry`, `rustyard-compat` and `app-check`: [CI-TOOLS.md](CI-TOOLS.md).

`cargo xtask` tasks:

- `set-version <version>`: semantic-release runs it for each release.
- `comments [<path>...]`: finds [comments](#comments) that the code should replace, in the whole repository or in the paths you name.
- `packages`: builds the `.deb` and `.rpm` ([packaging/README.md](../packaging/README.md#linux-packages)).
- `e2e <path-to-rustyard>`: installs, updates and removes real apps with a built Rustyard. Set `RUSTYARD_HOME` to keep it away from your own installs.
- `gui-preview` renders [desktop scenarios](#desktop-previews) without a window or screen capture.
- `macos-app`: builds the macOS app bundle, below.
- `merge-thanks <number>`: prints the comment that thanks a merged pull request's author with their [crew level and stamps](../CONTRIBUTING.md#crew-levels-and-stamps). The Thanks workflow posts it.
- `site-web`: builds the website's browser code as WebAssembly: `site` for every page, and `home`, with the search, for the front page.

## Desktop previews

From the workspace root, use the pinned toolchain and a populated Cargo cache. On a fresh checkout run `cargo fetch --locked` first. The preview test runs offline. Set `CARGO_NET_OFFLINE=true` to run the outer Cargo command offline too.

### Capture one screen

```sh
cargo xtask gui-preview --list --json
cargo xtask gui-preview --screen settings --locale ja --json
cargo xtask gui-preview --screen search --query "text editor" --locale en --json
cargo xtask gui-preview --screen feature-support --locale en --step "click:Full support only" --size 860x560 --doctor --json
cargo xtask gui-preview --screen card --app bat --step scroll:400 --locale zh-CN --json
cargo xtask gui-preview --screen card --app bat --locale en --step f1 --step escape --json
cargo xtask gui-preview --screen settings --locale en --step click:Language --json
cargo xtask gui-preview --screen settings --locale ja --step click:English --json
cargo xtask gui-preview --screen discover --size 860x560 --locale en --step scroll:670 --step 'click:From a project' --step 'click:Check folder' --doctor --json
cargo xtask gui-preview --screen batch --step cancel --json
cargo xtask gui-preview --screen path-conflicts --size 860x560 --doctor --json
cargo xtask gui-preview --screen history --locale ru --size 860x560 --doctor --json
```

For agents, `--json` reserves stdout for a single JSON object. The initial frame and each step have their own PNG and metadata file. Read `png` and `metadata` for the final frame, `frames` for the sequence and `events` for the trace. On failure the command exits nonzero and returns `ok: false`, an error and paths to the last frame when available.

Use `--list` for identifiers from the embedded catalog. `--locale` sets the simulated system language, just like `--system`. The search and card defaults are `grep` and `ripgrep`. Each run starts with fresh fixtures. Setup is a read-only Windows preview.

Repeat `--step` to build a sequence. Use `click:LABEL` for a unique visible text or `at:X,Y` for a logical point from `state.actions` in the previous frame. For example, two controls can have the same System label. Use `scroll:400` to scroll down or `scroll:-400` to scroll up, `back` to leave a card, and `cancel` to click the dialog's Cancel button. A clickable label may initiate a blocked action. The driver rejects messages such as opening a URL, installing software or changing the system.

The **From a project** preview supplies a synthetic folder with `uv.lock`, `ruff.toml` and `justfile`. It never checks a real project folder.

In Settings, click the Language label to inspect the dropdown. A direct click on a hidden language name such as `click:English` opens the dropdown first. While the menu is open, clicks and captures by label target only its options. The driver scrolls the requested option into view when the list is long.

### Preview a local app manifest

```sh
cargo xtask gui-preview --screen card --manifest registry/apps/ripgrep.toml --locale en --size 860x560 --doctor --json
```

Pass a regular TOML file up to 1 MiB. Relative paths start at the workspace root. The file name
sets the app ID, so an explicit `id` must match it. Use `--manifest` only with `--screen card`
and leave out `--app`. The usual manifest parser checks the file. The full registry checks still
apply when you submit it.

The card shows the local name, description, notices and alternatives, even for an ID already
in the bundled catalog. It skips icon downloads, release data and install actions. The preview
leaves the catalog and input file unchanged. Run with `--app ripgrep` to see the bundled card again.
Read `manifest` in the JSON report and `state.manifest` in card metadata for the file name, ID,
whether the ID already exists (`replaces_bundled`) and which fields are unknown.

### Smart Capture

```sh
cargo xtask gui-preview --screen settings --locale en --capture "Made by" --parent 1 --json
cargo xtask gui-preview --screen settings --locale en --capture System --occurrence 2 --padding 3 --json
```

`--capture` selects an exact label after all steps. The driver tries to scroll an offscreen label into view.
Use `--occurrence` to disambiguate matches in layout order, starting at 1. Use `--parent 1` for the
enclosing widget or a higher level for a larger group. Padding is in logical pixels and defaults to 6.
Read `capture.png` in the JSON response for the crop and `png` for its full frame. The crop's `pixels`
are the source rectangle in physical pixels, in x, y, width, height order.

### Run a scenario

```sh
cargo xtask gui-preview --scenario language-switch --system ru-RU --theme dark --size 860x560 --scale 1.5 --out target/gui-preview
cargo xtask gui-preview --scenario batch-cancel
cargo xtask gui-preview --scenario all --matrix
```

Each invocation prints a new run directory. Open a PNG to see the iced view. Its JSON lists the logical window size, scale, theme, selected and resolved languages, screen, query, item count, visible text rectangles, scroll offsets and clickable labels found by hit testing. Points and rectangles use logical pixels. A text overflow warning means the paragraph needs more room than its layout box. Check the image because the text can extend into padding. The locator rejects missing or ambiguous visible labels.

The default scenario scrolls the catalog, enters a search through the text input and opens a fixture card. In Settings it dismisses an empty language search with Escape, searches by native name and locale code, and selects results by click and Enter. It replays the choices on the card to check that navigation and the query survive, then reloads the saved config with an English system locale and clicks System. The batch scenario checks all 21 selected IDs before clicking Cancel.

`events.jsonl` distinguishes widget events from messages sent directly to the model. The driver uses Tiny-Skia, the embedded index, fixture plans and an isolated, temporary profile. It skips startup probes, restricts messages before update, and processes only widget operations from the iced task queue. The desktop app and CLI have no preview switch. Native Windows dialogs, assistive technology and GPU rendering still need separate checks.

To compare two runs, pass the first run directory as `--compare <directory>` with the same options on the same host. This compares the saved state, text and geometry for each frame and the complete frame list. It never writes to the reference. Only compare PNG pixels with matching fonts, platform and renderer. A complete run has a `success.json` with frame names and elapsed milliseconds.

### Visual Diff

```powershell
$baseline = cargo xtask gui-preview --screen settings --locale en --json | ConvertFrom-Json
cargo xtask gui-preview --screen settings --locale ru --diff $baseline.directory --json
```

Give `--diff` the first run's `directory` to compare matching frames or its `png` to compare just the
final frame. Use the same dimensions, fonts and platform. Each differing frame gets a highlighted
PNG. Read `diff.changed_frames` and `diff.frames` in the JSON response or open `diff.json` for pixel
counts, percentages and bounding rectangles in physical pixels. The reference stays untouched.

The default comparison is exact. With `--tolerance 3`, a pixel changes when any RGBA channel differs
by more than 3 on the 0–255 scale. Add `--fail-on-diff` for a nonzero exit after the report is saved.

To exercise the error path, use `--scenario missing-button`, `--scenario blocked-action` or `--scenario timeout --timeout-ms 50`. Each should exit with an error and print the last frame path.

The matrix renders nine desktop views in English, Simplified Chinese, Japanese, Russian and Turkish at 1180×780 and 860×560, both themes and 100% and 150% scale. That produces 360 images. Windows adds 20 setup images at 480×360 for a total of 380. Use the same fonts as the desktop app for Chinese and Japanese, including Noto Sans CJK SC and JP on Linux. CI checks the JSON response and language switching on Windows. Select `gui_matrix` when running CI manually to download the full set from the workflow artifacts.

### Layout Doctor

```sh
cargo xtask gui-preview --screen card --locale en --doctor --json
cargo xtask gui-preview --scenario all --matrix --doctor --json
```

`--doctor` writes `doctor.json` and an annotated PNG for each frame with findings. In the JSON response,
read `doctor.issues` for the count and `doctor.frames` for the text, rectangles and image paths.
Orange marks a paragraph larger than its box, pink marks intersecting visible labels and blue marks
text crossing the window edge. Normal scrolling and labels behind an open dialog are excluded.
Inspect the marked frames before changing the layout. Bounds can include empty space.
Add `--fail-on-issues` to exit nonzero after writing the full report. The optional Windows matrix
includes these reports in its artifacts.

## Comments

Rust and CSS files have no comments, with the exceptions below. Agents and people copy what a codebase already does, so one comment that excuses a workaround becomes many, and nobody updates them when the code changes. When code needs explaining, change the code: a better name, a smaller function, a type or a test.

`cargo xtask comments` finds the rest, and the Comments workflow runs it on every pull request. It allows:

- `// EXTERNAL: <fact>`, for what something outside this repository forces on the code: an operating system, a browser, a crate, a protocol, a service, or a version of Rustyard that people already have. Say what forces it, not what the code does.

  ```rust
  // EXTERNAL: Windows refuses to rename a folder while a file in it is open.
  ```

- `// SAFETY: <reason>`, for why an `unsafe` block is sound.
- `///` on public items of the library crates, for a contract the name and types do not show.
- `///` on types that derive `Parser`, `Args`, `Subcommand`, `ValueEnum` or `JsonSchema`: they become the `--help` text or a schema.

The check cannot tell whether an `EXTERNAL` comment is true. In review, ask whether we could change the thing it describes. If we could, change it and delete the comment.

## Desktop text

Use the active `I18n` in the desktop app and Windows setup. Put the whole message in
[`crates/rustyard/locales`](../crates/rustyard/locales). Add the key to `en.toml`, and to the
other languages you can translate well. A language without the key, or with an empty text for it, shows
the English text until someone translates it. A translation keeps the named placeholders of the English
text and can reorder them. If you change the placeholders in English, update the translations or remove them.
For example, use `t.settings_version(VERSION)` for the version. Read app names, counts, paths and
other changing values from the registry or runtime state. Use IDs or enums for decisions so a
translation change cannot change behavior.

```sh
cargo test -p xtask --test desktop_i18n
```

It runs in the workspace tests in CI. It checks common desktop widgets and helpers for
literal text, including inside iced layout macros. It also checks calls to catalog methods for
hardcoded values such as a version, count or path. Symbols, known brand names and test fixtures can
stay in Rust. Review new helpers and text passed across functions by hand. Add new text-bearing
widget arguments to [the check](../crates/xtask/tests/desktop_i18n.rs) with a failing example.
The build stops on unknown keys and wrong placeholders, and lists the missing translations as warnings.

## The API and WebAssembly

`crates/core/src/api.rs` defines the JSON that `--json`, `rustyard mcp`, rustyard.store/api/v1 and the Worker return. Other people's programs read it, so within `api::SCHEMA` fields are only added, never renamed or removed. Update `site/openapi.json` in the same change.

The Worker compiles `crates/core` to WebAssembly, so core must keep building with no network client and no processes:

```
cargo check -p rustyard-core --lib --no-default-features --target wasm32-unknown-unknown
```

The Worker workflow checks it.

## Dependencies

| Crate | Why |
| --- | --- |
| `iced` | The native UI. It draws with the GPU (wgpu) and falls back to software rendering (tiny-skia); the GPU costs about 200 MB, mostly driver memory ([PERFORMANCE.md](PERFORMANCE.md)). |
| `reqwest` with rustls | HTTPS |
| `serde`, `serde_json`, `toml` | Index, manifests, receipts |
| `clap` | The CLI |
| `sha2` | Checksums |
| `zip`, `tar`, `flate2`, `lzma-rust2` | Archives, in pure Rust |
| `dirs` | Platform folders |
| `image` | Logos, PNG and JPEG only |
| `frizbee` | Search that forgives typos |
| `libc` | A terminal for package managers to draw their progress on, and file permission checks, macOS and Linux only |
| `windows` | Start menu shortcuts, the user PATH and the entry in Installed apps, Windows only |

Tokio is not a direct dependency: background work in the app runs on short-lived threads.

## macOS app bundle

```
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release -p rustyard --target aarch64-apple-darwin
cargo build --release -p rustyard --target x86_64-apple-darwin
cargo xtask macos-app v0.3.1 target/aarch64-apple-darwin/release/rustyard target/x86_64-apple-darwin/release/rustyard dist
```

The bundle is universal and ad-hoc signed. To sign it with a Developer ID, set `MACOS_SIGN_IDENTITY` to that identity in your keychain. The task then also notarizes and staples it when it has credentials: `NOTARY_PROFILE` (from `xcrun notarytool store-credentials`), or an App Store Connect API key in `NOTARY_KEY_PATH`, `NOTARY_KEY_ID` and `NOTARY_ISSUER_ID`.

The Release workflow takes these from the `MACOS_CERTIFICATE_P12` (base64), `MACOS_CERTIFICATE_PASSWORD`, `APPLE_API_KEY_P8`, `APPLE_API_KEY_ID` and `APPLE_API_ISSUER_ID` secrets, and ad-hoc signs when they are missing.

## Releases

Once a day the Semantic Release workflow runs semantic-release on the titles of the pull requests merged since the last release ([CONTRIBUTING.md](../CONTRIBUTING.md#pull-request-titles)). To release an urgent fix at once, start the workflow by hand: Actions, Semantic Release, Run workflow. It releases nothing while the newest CI run that finished on `main` is red, and its summary then links that run; the `ignore_ci` option releases anyway. That run can be older than the commit being released: the workflow does not wait for a newer CI run, but its summary links one that has no result. When something is merged while it runs, it starts again from the new `main`.

It commits the new version to `Cargo.toml`, `server.json`, `Cargo.lock` and the lock files of `worker` and `votes-worker`, tags it, builds, signs and publishes the binaries, attaches the `.deb` and `.rpm`, updates the Homebrew cask, publishes `rustyard-bin` to the AUR, submits the version to WinGet and publishes `server.json` to the official MCP Registry.

### The embedded index

Every binary contains a registry index, so that a first start without a network shows the catalogue. `crates/core/build.rs` embeds the committed `registry/index.json`, which tests, development builds and builds from source use. To embed another one, set `RUSTYARD_INDEX` to its absolute path when building.

The Release workflow downloads the published index once and gives it to every build, so all binaries of a release embed the same one. It first checks that:

- the Registry workflow on `main` built it (`gh attestation verify`),
- it is newer than the committed index and lists at least as many apps,
- the version being released can read it. Rustyard would not start with an index it cannot read.

If the download or a check fails, the release embeds the committed index and the run shows a warning.
