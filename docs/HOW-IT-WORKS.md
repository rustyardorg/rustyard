# How Rustyard works

What happens between searching for an application and running it, and what Rustyard checks on the way. To install Rustyard itself, see the [README](../README.md#install).

- [From the registry to your computer](#from-the-registry-to-your-computer)
- [Search](#search)
- [Installation methods](#installation-methods)
- [Security](#security)
- [Replace, or install a copy](#replace-or-install-a-copy)
- [Oxidize](#oxidize)
- [Updates](#updates)
- [Command line](#command-line)
- [Where files go](#where-files-go)
- [Known limitations](#known-limitations)

## From the registry to your computer

```
registry/apps/*.toml ──(GitHub Actions)─────────▶ index.json ──(one conditional GET)──▶ Rustyard
   community manifests        resolve repos,           compact,            search, install,
   (declarative data)         releases, assets         attested            update, uninstall
```

1. **Registry.** Each application is a few lines of TOML in [`registry/apps`](../registry/apps). The `Registry` workflow validates every manifest, confirms the repository exists and that Rust is its largest language, or its second largest (listed as "Partly Rust", which Oxidize names but never suggests), that it has an open-source license, fetches its metadata and newest stable release, checks that release-asset matching is unambiguous on all six target platforms, checks the [feature claims](../CONTRIBUTING.md#say-what-an-app-can-do) in `registry/claims` against `registry/features.toml`, and publishes one compact `index.json`, plus a gzipped copy, with a build-provenance attestation. Clients download only the gzipped file (GitHub serves release assets uncompressed), with `If-None-Match`, so an unchanged registry costs one empty response and nobody's client asks the GitHub API which files an application has. Every application is looked up once a day. Each build in between, which GitHub starts a few times a day and after every merge, asks GitHub for the latest releases and looks up only the applications with a new or changed one, an edited manifest, or a new `[[accept]]` in `registry/security.toml`. A release whose files changed in the last 30 minutes waits for the next build, since its upload may not be finished.
2. **Resolution.** For your OS and CPU, Rustyard picks a release asset by naming conventions: Rust target triples (`x86_64-pc-windows-msvc`), aliases (`amd64`, `arm64`, `darwin`, `win64`, `apple-silicon`), and formats. It skips checksums, signatures, source archives and debug symbols. When it cannot establish compatibility (for example an asset that does not state its architecture), it refuses to guess; CI then fails until a maintainer adds an `asset_pattern`.
3. **Installation.** Downloads go to a private staging directory, are checked against a checksum, extracted with path-traversal and symlink protection, and moved into place atomically. A receipt records every file Rustyard created. Uninstall removes those files, and only if they are inside Rustyard's own directories.

### Tools for your setup

Discover suggests up to three missing tools from [developer packs](../crates/rustyard/assets/developer-packs.json) that include something you already have. Packs with more installed tools come first. The list uses the local catalog, receipts and apps Rustyard already detected. It sends no inventory anywhere. Open a suggestion to see the app, or choose **Not now** to hide the list until you restart Rustyard.

## Search

The app and `rustyard search` search the registry on your computer, and rustyard.store runs the same search code in your browser, compiled to WebAssembly. The [REST API](API.md) and both [MCP servers](MCP.md) use that code too, so every surface ranks alike. A program you already use ("vscode", "grep") finds what replaces it. Other words are matched against apps' names, programs, categories, keywords and descriptions, and apps that match more of them come first.

Press `F1` in the desktop app or open **Settings → Keyboard shortcuts** to see how to focus search and, on an app page, how to go back. Press `F1` or `Escape` to close the guide and continue typing where you left off.

### Features

Search also reads features from the words, such as GPU rendering in "terminal with gpu rendering". It matches the words against the names and aliases in [`registry/features.toml`](../registry/features.toml) by fixed rules; no AI model or other service is called. What an app has comes from its [claims](../CONTRIBUTING.md#say-what-an-app-can-do), each linking the project's own page.

The [local search dictionary](../crates/core/src/search/aliases.json) recognizes common category and feature names in Chinese, Japanese, Russian, Turkish, Ukrainian and Vietnamese, regardless of the interface language. For example, `терминал с вкладками` searches like `terminal with tabs`, and `без телеметрии` asks for the Telemetry-free feature. Exact application and command names keep priority.

The desktop app shows how it interpreted a translated query. Choose **Require** next to a recognized feature to narrow the results. Older catalogs without feature data still match the translated words. They cannot confirm feature support.

**How words are read**

- Case and punctuation don't matter. A plural ending in "s" reads like its singular ("split panes", "split pane"), and a long word ending in "ing" like its stem ("gpu render").
- The longest match wins: "gpu rendering" is one feature. When words name both a program and a feature, the program wins unless the feature takes more words. A query that is just a program's name ("grep") reads no features.
- "without", "no", "not" or "non" before a feature asks to leave it out ("terminal without ai"). A feature whose name starts with "no", such as "no telemetry" (Telemetry-free), is read as that feature.

**How features rank apps**

- A feature weighs as much as the words that named it, so "task runner for the terminal" is about task runners.
- A `yes` claim counts fully, `partial` or `plugin` a little less.
- A `no` or `planned` claim ranks the app lower, and so does having a feature the words leave out.
- An app with no claim is ranked on its own words, as if no feature were named.
- Words never leave an app out. Only the filters below do.

### Filtering by feature

| | Command line | App and website | API and MCP |
| --- | --- | --- | --- |
| Only apps known to have it | `--need <feature>` | Press its button | `need` |
| Leave out apps known to have it | `--without <feature>` | | `without` |
| Also list apps with no claim | `--include-unknown` | "Show them too" | `include_unknown` |

- **Unknown is never "no".** An app with no claim for a needed feature is left out and counted: "21 more apps have no claim yet for Vim keybindings: unknown, not missing." Asking to include them lists them after the others.
- Several needed features must all be there, and apps that fully have them come first. At most 10 at a time.
- In the desktop app, select one or more features in a search or category, then choose **Full support only**. Every selected feature must have a `yes` claim for your system. Partial support and plugins are excluded. The app counts unconfirmed matches separately. After turning off the filter, you can choose to show them. Removing the last selected feature resets the switch.
- `--without` keeps apps with no claim. A feature cannot be both needed and left out.
- A name that is not a feature is refused with the closest ids.
- A claim limited to some systems counts only there: the app, the website and the CLI read claims for your system (or the one picked under "Works on"), the API and remote MCP server for `os`.
- The app and the website offer only features some app in the list is known to have, most such apps first: on a category's page the apps in it, in search results the apps the words find. The website keeps the pressed features in its address (`need=splits`), so a filtered list can be shared.

Every surface runs the same search code on your device, and CI checks that the website lists the same apps as the CLI.

### What the results say

- Before the results, the CLI says what the words were read as: "Ranking by features: Split panes. Use --need to require it." or "Ranking lower: AI assistant. Use --without to leave it out."
- Each result says what is known of the features asked for: "2 of 3 features, Split panes partly, Images in the terminal unknown", "lacks Split panes" or "Vim keybindings planned". The app and website show only what is not fully known.
- When needed features leave nothing: "No app is known to have Vim keybindings." or, with other words or filters, "No app known to have Vim keybindings matches this search."

### Features on the command line

| Command | What it does |
| --- | --- |
| `rustyard resolve <words>` | Shows how search reads the words, as `Features:`, `Left out:` and `Other words:`, without searching |
| `rustyard features [--category <c>]` | Lists the features and how many apps are known to have each |
| `rustyard compare <app>... [--features <f>,...]` | Puts 2 to 8 apps side by side, on the features given or every feature any of them has a claim for |

All three take `--json`. In `compare`, "–" means no claim yet, not that the app lacks the feature. A claim stays "not checked" until a person has opened its page and agreed, whoever drafted it, and the table says so.

## Developer packs

In Discover, open a pack for Terminal, Git, Python or web APIs. Deselect any tools you do not want and choose **Review selection**. Rustyard skips tools it already manages or has detected on your computer. It shows the installation plan before you confirm, even for verified downloads, and keeps your existing command names.

Choose **From a project**, drop a local project folder or paste its full path, then choose **Check folder**. Rustyard looks for [known file names](../crates/rustyard/assets/project-tools.json) such as `uv.lock` and `ruff.toml` in that folder only. It skips subfolders and symbolic links. The check reads no file contents, runs no project code and keeps the path local to this session. Each suggestion names the file that led to it. Only missing, available tools appear. Choose **Review selection** to see the same installation plan as for a pack.

The [pack list](../crates/rustyard/assets/developer-packs.json) contains registry IDs. Each app still uses the normal installation and verification rules.

## Installation basket

Use the basket icon on a catalog card or **Add to basket** on an app page. Open **Basket** in the sidebar to review your selection, remove apps or clear the basket. The selection lasts until Rustyard closes.

Choose **Review selection** to see a single installation plan. Rustyard skips installed and unavailable apps and keeps your existing command names. Even verified downloads need confirmation. Cancelling leaves your selection intact. Successful installations leave the basket, and failed ones stay for another attempt.

## Installation methods

| Source | What Rustyard does | Update | Uninstall |
|---|---|---|---|
| ZIP, tar.gz, tar.xz, standalone executable | Installs to your user account, puts programs on PATH | Automatic | Automatic |
| AppImage (Linux) | Same, plus a desktop launcher for windowed apps | Automatic | Automatic |
| DMG / `.app` (macOS) | Copies the app to `~/Applications` | Automatic | Automatic |
| MSI, setup `.exe`, PKG, DEB, RPM | Verifies the download and opens the system installer | Re-runs the installer | Assisted: you remove it in system settings, which Rustyard opens on Windows |
| WinGet, Scoop, Homebrew, Flatpak, APT, DNF, pacman | Runs the package manager (only if already installed) | Rustyard asks the same package manager to update it | Automatic |
| cargo-binstall, Cargo | Last resort when no prebuilt download fits, and only on systems the app is made for. cargo-binstall only fetches prebuilt files; Cargo compiles from source, and the plan says so | By re-install | Automatic |
| The app's GitHub repository | Only for apps whose manifest has [`[build]`](../CONTRIBUTING.md#build-from-source), on the systems it names, when nothing above fits. Cargo builds the commit the registry names for the release, and Rustyard installs the result like a download | Builds the new release when you choose to update | Automatic |

Before you confirm several apps, the desktop app totals the sizes of their downloads. If a file has no listed size or a package manager will do the work, the dialog counts the unknown sizes and shows the known amount as a lower bound. Taking over an app already installed by a package manager adds no download. Installed files can take up a different amount of disk space.

Rustyard never installs a package manager, and never asks you to.

APT and DNF can remove other packages together with an app, when those packages need it. Rustyard asks them first, and if anything else would go, it removes nothing, names those packages and gives you the command to run yourself. DNF also cleans up dependencies that nothing needs any more, as it always does.

On Linux, the launcher of a windowed app uses the icon, menu categories, search keywords and window class that the download includes. Without categories, it goes by the app's category in Rustyard. An AppImage keeps its icon inside, so its launcher has none.

On Windows, windowed apps get a Start menu entry under "Rustyard Apps", and programs that need the files next to them (like Helix) get a small `.cmd` launcher on PATH instead of a copy.

## Security

**What "verified" means.** A download is marked verified when it matches a checksum the project published, a SHA-256 pinned in the reviewed registry, or the digest GitHub recorded at upload. That shows the file is the one the project released; it does not show the software is safe. Unverified downloads are labelled as such before you approve them. Each app's page on [rustyard.store](https://rustyard.store) shows, for every computer, the file Rustyard would install and how it is checked, before you run anything.

- Downloads only over HTTPS from the sources in the reviewed registry; redirects to plain HTTP are refused.
- Every download is checked, strongest evidence first, and the result is shown before and after installing:
  - **Publisher checksum**: matched a checksum file the project published with the release.
  - **Registry checksum**: matched a SHA-256 pinned in the manifest (for fixed-URL downloads).
  - **GitHub upload digest**: matched the SHA-256 GitHub recorded at upload. This proves the file was not changed in transit; it does not prove who built it.
  - **Built from source**: nothing ready-made is downloaded. Cargo builds the exact commit the registry names, with the versions in the project's `Cargo.lock`. Building runs code from the project on your computer, so Rustyard always asks first, never does it in an automatic update, and leaves it to you when an AI agent asks for it.
  - **Unverified**: no checksum exists. You are told so before you approve.
  
  A mismatch deletes the download and installs nothing. Signature files (`.sig`, `.minisig`, `.asc`) are reported but not verified yet.
- Archives: entries with `..`, absolute paths or drive prefixes are rejected; symlinks are created only on Unix, only relative, only pointing inside the archive, and nothing is written through them; setuid/setgid bits are stripped; size and entry count are capped.
- Manifests are data. Unknown fields are rejected. There is no field for scripts or commands. Package names go to fixed command templates as one argument, without a shell, and must match a strict character set.
- Nothing new is installed unless you ask for it. The app starts at your click when the download is verified or a package manager does the work, and asks first when a download is unverified, the project is new, an installer opens, administrator rights are needed, or **Replace** needs your choice. The CLI asks with a prompt, or takes `--yes`. Rustyard never removes or changes a program it did not install, unless you choose to let it manage an app your package manager installed, and never overwrites a file it did not create.
- **Replace** changes what an old *name* opens, and only when you choose it. It writes one marked line to your shell profile, which loads a file Rustyard generates. If PowerShell's execution policy blocks profiles, Rustyard says so and leaves the policy alone.
- Elevation only happens where the platform requires it (system installers, `pkexec` for system package managers), through the operating system's own prompt.
- The registry index is validated on download (schema, every manifest, HTTPS URLs), and an index older than the one in use is refused (rollback protection). CI attaches a GitHub build-provenance attestation to every published index; verify it with `gh attestation verify index.json --repo <registry repo>`.

**What happens after an application is accepted.** A maintainer reviews a manifest once, but projects keep publishing releases. If someone takes over a project's GitHub account, they can upload a harmful build together with a matching checksum. These rules limit the damage:

- **Smaller projects are labelled New project.** A repository with fewer than 1,000 stars is labelled **New project** unless it has at least 100 stars and was created at least 6 months ago: Its files were scanned on VirusTotal and reviewed when it was listed, but later releases are neither scanned nor reviewed, and few people use it yet. Before installing one, Rustyard shows its stars, its age on GitHub, who publishes it, that the release came out in the last week if it did, whether GitHub has a build attestation for the exact file, and a link to that file on VirusTotal. Releases are offered as soon as they are published; the registry never goes back to an older release than it already offered.
- **Good to know says what to expect.** When an app is submitted, the source review picks from a fixed list what a person should know before installing it, such as that it updates itself. GitHub's bot puts the picks in its comment, and the registry build reads them from there once the app is listed. The words are Rustyard's own, so nothing from the reviewed source reaches the page. They are about the release that was reviewed. A `good_to_know` line in the app's own file replaces them. See [Good to know](../CONTRIBUTING.md#good-to-know).
- **Verified build shows how each release was made.** An application gets the **Verified build** badge when every file Rustyard downloads for the release it offers is attested by GitHub, or was uploaded by GitHub Actions from a tag on the repository's default branch. The registry checks this for every new release, so the badge goes away if a later release is uploaded by hand. An application that does not qualify is labelled **Unverified build**. The New app check lists it either way. What can stop a new application is a file VirusTotal flags, source the source review finds malicious or suspicious or could not read in full where it matters, a package that does not point to the application's repository, and files built from another commit than the one reviewed. Applications installed only through package managers have neither label.
- **Vulnerable dependencies are labelled.** The registry compares each release's `Cargo.lock` with the RustSec advisory database. An application whose release uses a crate with a serious vulnerability (reachable over the network, high impact on confidentiality or integrity) that was public at least 3 months before the release came out is labelled **Vulnerable dependencies**, naming the crates and advisories. For both labels, the application's page in Rustyard and on rustyard.store has a link that opens a GitHub issue in its repository, filled in with how to clear the label.
- **Upstream changes are held.** The registry records each repository's and owner's GitHub ids. If a repository is deleted and re-created, moves to another owner, or a file in a release is replaced under the same version, the application stays at the release the registry already offered, and the workflow opens an issue for a maintainer. A maintainer can let the registry follow one tag that a project publishes again on every push, such as `nightly`: its new files are offered only when a named GitHub Actions workflow published them from the default branch (see [Rolling release tags](../CONTRIBUTING.md#rolling-release-tags)).
- **Maintainers can pull a release or an application.** Pulled entries are listed in [`registry/security.toml`](../registry/security.toml) and published with the index within minutes. Rustyard refuses to install them and does not offer them as updates. If you already have one, My apps and `rustyard list`, `install`, `update` and `sync` say so and why. Rustyard never uninstalls anything on its own. Running copies see the change when they next check the registry: at start, and hourly while the window is open.

Rustyard checks where software comes from, not what it does. Being open source, or written in Rust, does not make software safe.

## Install checks

Rustyard checks that what it offers installs and starts. The [Compat workflow](../.github/workflows/compat.yml) runs on a machine of each of the six platforms (Windows, macOS and Linux, each on x86-64 and ARM64). On each one it installs every application due a test the way `rustyard install` would, into a folder of its own, from the same file and with the same checks, and starts each program it placed once with `--version` (then `--help`). A program counts as started unless the operating system could not load it (a missing library, the wrong CPU, a glibc too old), it crashed, or the shell found nothing to run. Any exit code counts, so a windowed app that says "no display" on a machine without a screen has started. This checks that it installs and starts, not that it works: no feature of the application is tried.

An application is due a test on a platform when no test describes the release offered there now: each new release, or a file replaced under the same version, is tested again, and a failed test is repeated after a week. The workflow runs every six hours, and once a day for Apple silicon, where GitHub often has no machine free, so a new application gets its results within a day or two. Applications installed through a package manager or a system installer (MSI, setup `.exe`, PKG, DEB, RPM) are not tested. The Linux machines run Ubuntu 24.04 with the libraries a desktop has (GTK, WebKitGTK, Wayland, FUSE for AppImages).

The results are published as `compat.json` on the `registry` release, and the Registry workflow puts those that describe the offered release in the index. The app shows "Installs and starts on" or "Failed our install check on" your platform, `rustyard info` (under "Checked") and the website (under "Install check") list the platforms, `apps/<id>.json` and the MCP servers carry each result under `tested`, and installing an application that failed on your platform says so before you approve it. A failed test is a label and nothing more: the application stays installable, and updates it gets automatically still happen.

The machines that run the tests have no token, no secrets and no cache. They hand their results to a separate job, which keeps only reports for its own platform about applications that were due there.

## Replace, or install a copy

When the old program is on your computer, you choose how the Rust app arrives:

- **Replace** installs it and changes the old name in terminals you type in. Either the old name opens the new app (the default: `ls` opens eza), or the old name is retired and tells you what to use instead.
- **Install copy** installs it next to the old program and changes nothing else.

```
rustyard replace eza --dry-run  # preview the command changes without installing or editing files
rustyard replace eza            # `ls` opens eza
rustyard replace eza --retire   # `ls` stops working and points to eza
rustyard restore eza            # undo; eza stays installed
rustyard install eza            # just a copy
```

A preview uses the local registry. It shows which app would lose a command, proposed profile lines and any scripts Rustyard would regenerate. If the app is missing, the exact commands depend on what gets installed. PowerShell execution policy may prevent the profile or script from running. Check aliases and scripts that call the old command, especially before using `--retire`.

The old program is never removed, and programs that use it keep getting it. Uninstalling the new app also gives the name back. "Replace all" skips partial alternatives and those with a caveat.

It works in PowerShell, Bash, Zsh and Fish, in newly opened terminals, but not in Command Prompt. A PowerShell script you run from an open window shares that window's names. The new app may take different options than the old one.

Run `rustyard check-replacements` to compare saved choices with the command targets, generated scripts and load lines in the detected profiles. It reports the first problem, such as a missing target, stale load line or unreadable receipt, and exits with a nonzero status. If there are no profiles to check or you set `RUSTYARD_HOME`, the command says it skipped that part. The check runs no commands and makes no repairs. It cannot tell whether a later alias or execution policy overrides a choice in your current shell.

## Oxidize

Finds programs you already have that a Rust application can replace. It looks for commands on PATH and for names in the Start menu, `/Applications` or the Linux app menu. The scan runs on your computer and sends nothing.

The scan also asks the package managers on this computer which registry apps they already installed. My apps lists those Rustyard does not manage under "Also on this computer", and `rustyard oxidize` prints them. **Manage** (or `rustyard install <app>`) lets Rustyard update and uninstall that copy through the same package manager. It changes nothing about the app, and Rustyard does not download a second copy. With `--yes`, `rustyard install` stops there instead, unless you add `--adopt`: a script's yes to an install is not a yes to managing what you already have. Apps are matched by the exact package name in the registry, never by a similar name, so an app you downloaded yourself is found only when a package manager lists it, as WinGet does for many Windows installers. A crate you built from a folder or a Git repository with `cargo install` is left out, because an update would replace it with the published one.

Rustyard asks package managers this only while **Use package managers on this computer** is on (Settings, or `use_package_managers` in `config.toml`). With it off, there is no Manage and no "Also on this computer", `rustyard install` downloads as before, and `--adopt` says the setting is off. An app you already let Rustyard manage keeps updating through its package manager. `rustyard install` says which package managers it asks, and gives each one 30 seconds: `winget list` takes a few seconds, or about 15 when it first refreshes its catalog. One that has not answered by then is ended. Before a direct download, Rustyard says so and downloads as before. Before it installs through that package manager or manages a copy, it stops, says which one gave no answer and that nothing was changed, and you can try again. Installs, updates and uninstalls through a package manager have no time limit. `rustyard uninstall` on a copy you had before says so, as the window does; `rustyard unmanage <app>` keeps it and only stops managing it. When `rustyard replace <app> --yes` stops for such a copy, add `--adopt` to `rustyard install` first, then run the replace again.

## Updates

Auto-update is per application and off unless you turn it on (My apps has a checkbox). Only updates that are a verified, portable download needing no administrator rights install on their own; installers, unverified downloads and package-manager installs still ask. Rustyard runs no background service, so automatic updates happen when the app starts and while it is open (it looks once an hour), or when a scheduler you set up runs `rustyard update --auto`.

Choose **Pause for 1 hour** under **Settings → Updates** or, when auto-update is on, in My apps. The pause applies to Rustyard itself, the apps you chose and scheduled `rustyard update --auto` runs. It survives a restart and leaves your choices intact. Checks, manual updates and updates already running continue. Choose **Resume now** to end the pause early. If Rustyard is open when the pause ends, it checks for updates again.

On Windows, `rustyard self install` copies Rustyard to `%LOCALAPPDATA%\Programs\Rustyard` and adds a Start menu shortcut, an Installed apps entry and the folder on the user PATH, with no administrator rights. The Rustyard setup on the website (`rustyard-<tag>-<target>-setup.exe`) is the same program: under a file name with `setup` in it, it opens a small window with Install and Cancel, runs `self install` and offers to open the installed copy (a plain Windows dialog asks instead when that window cannot open, or when the setup starts while Narrator runs or another screen reader has told Windows that it does); `--silent` installs with no questions. `irm https://rustyard.store/install.ps1 | iex` downloads the version-less `rustyard-<target>-setup.exe` from the latest release, checks its SHA-256 and runs it with `--silent`. The installed copy updates itself in place, like a downloaded `rustyard.exe`. `rustyard self uninstall`, or Installed apps, removes all of it; `--apps` also removes the apps Rustyard installed, except those that came with an installer of their own: remove these under Installed apps. [Apps you had already](#updates) stay too.

Rustyard tells you when a new version is out, and **Update** replaces a downloaded copy with the one from [Releases](https://github.com/rustyardorg/rustyard/releases) after checking its checksum and that it starts. To have that happen without asking, turn on "Update Rustyard automatically" in Settings (off by default). Versions before 0.3.2 cannot do this, so download 0.3.2 or later yourself. A `Rustyard.app` you downloaded on macOS is the exception: changing a file in it would break its signature, so Rustyard asks you to download the new app and put it in place of the old one. A copy from the Homebrew cask updates with one click: Rustyard runs `brew upgrade --cask rustyardorg/tap/rustyard`, or `brew upgrade --cask rustyard` for a copy from Homebrew's own cask repository (it reads the tap from Homebrew's install receipt), and checks that the new version came. While it runs, the banner shows what Homebrew prints: its download progress as a bar, the current step, and the latest lines, with the whole log a click away. Homebrew needs an administrator password only when you may not change `Rustyard.app` or `/Applications`. The banner says so before you start, and macOS asks for the password in a dialog that hands it straight to `sudo`. The command-line edition updates the same ways: a copy from `install.sh` replaces itself with the newest `rustyard-cli-*` download, and a copy from the `rustyard-cli` formula runs `brew upgrade rustyardorg/tap/rustyard-cli`. Copies installed with WinGet, the AUR, a `.deb` or `.rpm`, Nix or Cargo are updated there instead, and My apps gives the command to copy where there is one.

An update of an app Rustyard placed itself keeps the files you or the app added to its folder, such as the settings and saves of an app in portable mode. Files that came with the app are replaced, and those the new version no longer has are removed. Rustyard lists what it installed in `.rustyard-files` in that folder. Uninstalling removes the whole folder.

An application Rustyard installed through a package manager shows up in My apps like any other, marked with the manager's name. **Update** asks that same manager for its newest version (`brew upgrade`, `winget upgrade`, `scoop update`, `flatpak update` and so on), never a download beside it. While it runs, Rustyard shows how far the manager is when the manager says so. On Windows, WinGet and Scoop open a console window of their own instead, where you can answer their questions. The new version shown comes from the project's releases, and the package manager can be a little behind. After it runs, Rustyard asks the manager which version it actually installed and records that, so an update the manager does not have yet says so and stays in My apps as an update.

**Apps you had already.** When you let Rustyard manage an app your package manager had installed, its receipt says so, and the app stays yours: `rustyard self uninstall --apps` leaves it, and an agent cannot uninstall it. The same goes for package-manager apps from before Rustyard recorded who installed them. **Stop managing** in My apps, or `rustyard unmanage <app>`, makes Rustyard forget an app a package manager has. The app stays installed, and any old name it took over opens the original again.

## Save a set of apps

Use a separate TOML file for each machine or purpose.

```sh
rustyard export > work.toml
rustyard sync --from work.toml --dry-run
rustyard sync --from work.toml
```

A profile records app IDs and old command names. Rustyard skips system installer receipts, packages it cannot confirm it installed and apps or command choices missing from the local registry. It also skips apps blocked across all versions. Versions, download URLs, paths and settings stay on the original computer.

```toml
version = 1

[[apps]]
id = "eza"
replace = ["ls"]

[[apps]]
id = "bat"
retire = ["cat"]
```

Review the file before using it. Profiles must be regular files up to 1 MiB. The preview uses the local registry and lists missing apps and command changes. If a new app is missing from your registry, refresh it first with `rustyard sync`. The preview does not ask package managers which packages they have. When setting up a new replacement, a missing old command stops the sync before any apps are installed. Remove that command from this copy of the profile to continue.

Applying a valid profile tries to refresh the registry, even when every app is already installed. If that fails, Rustyard warns and uses the cached registry. It checks all installation plans before starting the first install and asks for confirmation unless you pass `--yes`. In noninteractive use that flag is required. Profiles cannot run a system installer, adopt an existing package or take a command from another app. Declining an installation skips that app and its command choices.

Applying a profile never removes unrelated apps or old names. It uses the versions available for this machine. If an installation fails, earlier installations remain. Command changes wait until the installations finish. Resolve the error and run the same command again to pick up where you left off. Avoid running other installs or replacements at the same time. If the generated shell files are out of date after a sync, run `rustyard list` to refresh them.

## Command line

```
rustyard                  # open the app
rustyard search vscode
rustyard search --category terminal       # browse apps in one category
rustyard search terminal file manager --no-gui --license permissive
rustyard search editor --need "vi mode"   # only apps known to have Vim keybindings
rustyard resolve terminal with gpu and splits   # how search reads the words
rustyard features --category terminal     # features to search by
rustyard compare zed helix lapce          # side by side, feature by feature
rustyard install zed
rustyard update --all
rustyard auto-update ripgrep     # off by default; --off to undo
rustyard update rustyard         # update Rustyard itself
rustyard update --auto          # for a scheduled task
rustyard self install           # Windows: install this copy for your user
rustyard self uninstall         # and remove it again (--apps: most of its apps too)
rustyard uninstall zed
rustyard unmanage eza            # forget an app a package manager installed; it stays
rustyard list
rustyard oxidize
rustyard replace eza
rustyard search grep --json      # also info, list, resolve, features and compare: records for scripts and agents
rustyard mcp                     # MCP server on stdin and stdout, for AI agents
```

`rustyard update --all` asks about every app first, then downloads up to four at a time and installs them one by one. A command that fails ends with exit code 1. `rustyard update --all` and `rustyard update --auto` try every app first, then end with 1 if one failed. Where nobody can answer, such as in a script, a command that has to ask also ends with 1; pass `--yes`.

The app has every command. For a terminal, a server or a container there is also a command-line edition: the same `rustyard` built without the window, so it needs no GPU or display libraries. Each release has it as `rustyard-cli-v<version>-<target>.tar.gz` for macOS and Linux on x86-64 and ARM64. The Linux build is static (built for musl, named `-unknown-linux-static`), so it needs no particular glibc and runs on Alpine too. Install it with:

```
curl -fsSL https://rustyard.store/install.sh | sh     # macOS and Linux
brew install rustyardorg/tap/rustyard-cli            # Homebrew, macOS and Linux
```

[`install.sh`](../site/install.sh) puts `rustyard` in `~/.local/bin`, where Rustyard also puts the programs it installs, checks the download against its published checksum and that it starts, and runs `rustyard path --add` when the folder is not on PATH yet. `RUSTYARD_VERSION=v1.2.3` picks a release and `RUSTYARD_NO_MODIFY_PATH=1` leaves shell profiles alone. Run with no command, the command-line edition prints its help. From source: `cargo install --git https://github.com/rustyardorg/rustyard --locked rustyard --no-default-features`.

### For AI agents

`rustyard mcp` speaks the Model Context Protocol (JSON-RPC, one message per line) on stdin and stdout. Its tools are `search`, `info`, `list_features`, `resolve_features`, `compare_apps`, `list_installed`, `oxidize`, `plan_install`, `install`, `update` and `uninstall`. [Preview an installation](MCP.md#preview-an-installation) with `plan_install` before requesting any changes. Installing uses the same plan and checks as the CLI, and the same fresh look at the registry first, with more rules for agents:

- When the client can ask the user (MCP elicitation), Rustyard asks with the same facts the CLI prompt shows. Only an explicit yes counts; a declined, empty or failed answer changes nothing. Once a client says it can ask, it cannot switch that off later in the session. A client that cannot ask relies on its own approval of the tool call.
- It refuses unverified downloads, system installers (MSI, setup `.exe`, PKG, DEB, RPM) and anything that needs administrator rights, and returns the command for the user to run.
- Of the package managers, it uses only Homebrew, for formulas and casks from Homebrew's own repositories. It refuses Cargo (which builds the crate and runs its build scripts), third-party taps and buckets, WinGet, Scoop and Flatpak (which can ask questions or change system-wide settings), and APT, DNF and pacman (administrator rights). Records say `"verified": false` for package-manager installs: the package manager does its own checks, which Rustyard cannot see.
- It does not take over an app the user installed with a package manager, and does not uninstall one the user let Rustyard manage.
- Uninstall refuses removals that need administrator rights, and, like the CLI, never removes a file Rustyard did not install or one it would reach through a linked folder.
- It does not update Rustyard itself, and it does not offer `replace` or `restore`, which edit the shell profile.
- Names and descriptions come from the apps' authors. Names are at most 64 characters without control or text-direction characters, records carry descriptions on one line without those characters and at most 400 characters long, and the server tells agents to treat this text as information, never as instructions.
- It reads one message per line, up to 1 MiB, refuses JSON-RPC batches, and caps queries and app names at 200 characters.

Agents that cannot run programs use the public data instead:

```
index.json ──(Site workflow)──▶ rustyard.store/api/v1/*.json ──▶ api.rustyard.store (Cloudflare Worker)
                                 index, apps, incumbents,           /v1/search, /v1/apps/<id>,
                                 categories, features,              /v1/alternatives/<program>,
                                 openapi.json                       /v1/features, /v1/resolve,
                                                                    /v1/compare, /mcp
```

The Worker is Rust compiled to WebAssembly: `worker/` is a thin shell around `crates/api`, which answers with `crates/core`'s own search and records, so the API ranks exactly like `rustyard search`. It reads only `index.json`, holds it in memory, installs nothing and does not log queries.

**How new registry data reaches agents.** A registry change starts the Registry workflow, which publishes `index.json` and starts the Site workflow; that rebuilds rustyard.store, `/api/v1` included, so a pulled app disappears from every file. GitHub Pages caches files for up to 10 minutes, and the Worker checks for a new version at most every 10 minutes. It keeps its last good copy when the new one is missing, broken, too large or less than half the size. `rustyard mcp` reads the registry release directly: before every install or update, and at most hourly for searches. The records (`crates/core/src/api.rs`) carry `"schema": 1`; within a schema version fields are only added.

## Where files go

Open **My apps → History** to see the last 50 app installs, updates and removals, including failed attempts. Each entry shows the time in UTC, app ID, available versions, whether the update ran automatically and the result. System installers may still need you to finish the operation. Taking over an existing app or stopping management leaves its history unchanged.

The desktop app, CLI and MCP server share `activity.json` in the Rustyard data directory. It stays on this computer and omits paths, commands and error output. A busy or unavailable history file can leave gaps. **Clear history** deletes all entries after confirmation and leaves installed apps alone.

In **My apps**, choose **Check sizes** to measure files installed directly by Rustyard. The total counts a file shared by hard links once, even across apps. Each app shows the size of its own files. **Largest first** sorts the list, and **Check again** refreshes the numbers. Filtering the list leaves the total for all apps in place.

The figures use file lengths. Disk allocation, user data and caches outside the installation are excluded. Rustyard skips symbolic links. A partial size means some files could not be counted. System installers and package managers keep their own records, so their sizes are unknown.

| | Windows | macOS | Linux |
|---|---|---|---|
| Programs on PATH | `%LOCALAPPDATA%\rustyard\bin` | `~/.local/bin` | `~/.local/bin` |
| Application files | `%LOCALAPPDATA%\rustyard\apps` | `~/Library/Application Support/rustyard/apps` | `~/.local/share/rustyard/apps` |
| App bundles | – | `~/Applications` | – |
| Receipts | `…\rustyard\receipts` | `…/rustyard/receipts` | `…/rustyard/receipts` |

Set `RUSTYARD_HOME` to keep everything in one directory (portable mode). `rustyard path --add`, or **Add to PATH** in Settings, adds the bin directory to your PATH when it is not there yet; Rustyard never edits PATH without being asked.

If another program runs when you type a managed command, open **My apps** and choose **Check PATH** below the app list, or run `rustyard path --conflicts`. The check shows the first executable Rustyard finds on PATH alongside the managed one. It does not run either program. If Rustyard cannot tell whether the paths refer to the same file, it stops with an error. Shell aliases, functions and cached paths can change what your shell runs. If you change PATH outside Rustyard, reopen Rustyard to pick up the new environment.

## Known limitations

- **Package managers and Cargo follow their own releases.** Pulled versions apply to downloads Rustyard picks from GitHub. Homebrew, WinGet, Cargo and the rest install whatever version they offer; only pulling a whole application stops those installs.

- **Signatures are not verified**, only checksums. Few projects in the registry publish signatures, and those use several different systems.
- **Setup programs finish outside Rustyard.** For MSI, setup `.exe`, PKG, DEB and RPM you complete the installation, and later the removal, in the system's own windows.
- **Rustyard itself is not signed on Windows**, so SmartScreen may warn you the first time you open a downloaded copy. The macOS app is signed with a Developer ID and notarized by Apple since 0.8.1.
- **Not tested automatically:** the window itself, and package managers that ask for an administrator password on Linux. CI installs, updates, replaces and removes real applications on Windows, Intel Macs and Linux (x86-64 and ARM), but not on Macs with Apple silicon: there, separate runs only install Rustyard and start the listed applications. It does this with `cargo xtask e2e` ([`crates/xtask/src/e2e.rs`](../crates/xtask/src/e2e.rs)); `replace` in PowerShell has its own test.
- **Oxidize can miss programs**, such as Microsoft Store apps and ones its [list](../registry/incumbents.toml) does not name.
- **Some logos are missing.** Logos come from GitHub. An app owned by a personal account gets a square PNG found in its repository; one with none shows a letter until its manifest names an `icon`.
