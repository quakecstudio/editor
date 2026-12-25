# Releasing

This page says how QuakeC Studio is packaged, signed, checked and released (P4-18,
[#129](https://github.com/quakecstudio/editor/issues/129)), and describes the signing it uses (P0-23,
[#23](https://github.com/quakecstudio/editor/issues/23)). Two workflows do it:

- `.github/workflows/release.yml` is started by a tag or by hand. It calls the reusable workflow.
- `.github/workflows/reusable-build.yml`, the reusable workflow, builds, signs and attests every
  package. The attestations are made there so that each names it as the signer, whatever calls it.

On a tag, the Windows executables are signed with Azure Artifact Signing (formerly Trusted Signing),
and so is each MSI around them. A run by hand leaves both unsigned, since Azure trusts only tag runs.

## Making a release

1. Set `version` in the root `Cargo.toml` to the release's, and merge it. The version is
   `YYYY.MM.N`: the year, the month, and the month's release counted from 1, such as `2026.11.1`
   (`docs/conventions.md`).
2. Run [the smoke test](#the-smoke-test) on the merged commit, with the games' installs. Every
   failure it reports is either fixed or already filed in `plan/` before the tag.
3. Push a tag naming it: `v2026.11.1`, or `v2026.11.1-rc1` for a pre-release. The workflow
   fails a tag that does not name the workspace's version.
4. The **release** workflow builds, signs, checks and publishes:
   - A tag with a `-` is published as a pre-release. It reaches none of the package managers.
   - Any other tag is published as a release, which then goes to
     [the package managers](#the-package-managers).

Two things start a dry run:

- a pull request that changes `packaging/` or either release workflow;
- running **release** from the Actions tab (or `gh workflow run release.yml --ref <branch>`).

A dry run does everything but publish. It keeps the packages and `SHA256SUMS` as the run's `release`
artifact. It also writes the package repository's metadata and the Homebrew cask, each into a
checkout of its repository, and commits them there without pushing.

## The packages

| Platform | Package | Made by |
| --- | --- | --- |
| macOS, Apple silicon (arm64) | `quakec-studio-<version>-macos-arm64.pkg`, an installer package signed with the Developer ID Installer identity, notarized and stapled.<br>- It puts `QuakeC Studio.app` in `/Applications`, replacing whatever version is there.<br>- Its `postinstall` script links to the app's `quakec-ide` and `quakec-lsp` in `/usr/local/bin`.<br>- Each executable and the app inside are signed with the hardened runtime, and the app is notarized and stapled | `packaging/macos/package.sh`, with `packaging/macos/Info.plist`, `components.plist` and `scripts/postinstall` (for `pkgbuild`) and `distribution.xml` (for `productbuild`) |
| Windows x64 and arm64 | `quakec-studio-<version>-windows-<arch>.msi`, which installs for every user under Program Files with a Start menu shortcut and the folder on `PATH`.<br>A portable `.zip`.<br>On a tag, the MSI and the executables in both are signed | `packaging/windows/package.sh`, with WiX 5 and `packaging/windows/quakec-studio.wxs` |
| Linux x86_64 and aarch64 | `.deb`, `.rpm`, `.AppImage` and `.flatpak`. The `.rpm` is signed with the key of packages.quakecstudio.com | `packaging/linux/package.sh`, with the desktop entry and icon, `deb/control`, `quakec-studio.spec`, `AppRun.sh` and the Flatpak manifest `com.quakecstudio.QuakeCStudio.yml` beside it. `packaging/linux/sign-rpm.sh` signs the rpm |
| All | `SHA256SUMS`, every package's SHA-256 | the workflow's last job |

Each file a package needs is its own file under `packaging/`, never written out by a script. So it
can be checked and formatted on its own. A script fills in only the version (and the deb's
architecture) with `sed`. The build checks these files:

- the desktop entry, with `desktop-file-validate`;
- the rpm's spec, with `rpmspec -P`;
- the Info.plist, with `plutil -lint`;
- the WiX source, by building it.

What each system's binaries link:

- **Linux, `quakec-ide` and `quakec-lsp`:** these are static musl binaries
  (`<arch>-unknown-linux-musl`), which run on any Linux with no library from the system.
- **Linux, the app and the engine:** these link glibc. winit and wgpu open the display and GPU
  libraries at run time, which a static binary cannot do. Those libraries are libxkbcommon, X11 or
  Wayland, Vulkan or GL, and the GPU's own driver. The deb and rpm require them.
- **Windows:** every executable has the C runtime linked in (`+crt-static`), so none needs the
  Visual C++ Redistributable.
- **macOS:** binaries link only the system's libraries, as every Mac app does.

`quakec-ide` and `quakec-lsp` use mimalloc as their global allocator, faster than musl's own. The app
and the engine keep the system's.

Every package holds the four binaries:

- the desktop app `quakec-studio`;
- the preview host `quakec-engine` beside it, where `qs-engine`'s `locate_host` looks;
- the command line `quakec-ide`;
- the language server `quakec-lsp`.

It also holds two texts:

- `LICENSE`, the GPL-3.0 text;
- `NOTICE` (`packaging/NOTICE.txt`): the copyright, the corresponding-source link, the ported code
  and the non-affiliation notice.

On macOS the preview host is signed as its own executable before the app is, and the app's own
notarization covers both. An MSI's version is three numbers whose first is at most 255, so 2026.11.1
is the MSI's 26.11.1.

The macOS app's `Info.plist` does three things:

- It names the app's icon (`packaging/macos/QuakeCStudio.icns`, the Linux SVG rendered at 16 to 1024
  pixels).
- It gives the text macOS shows when the app first reads a project or game folder on the Desktop, in
  Documents or Downloads, or on a network or removable volume.
- It declares the QuakeC source type (`.qc`, `.qh`) and the map (`.map`) and BSP (`.bsp`) types, so
  Finder names them.

Every package registers those four file types, so the system offers the app under Open With. The app
opens each in its project (`paths.open`, PRJ-1.6), as Zed does. Each system registers them its own
way:

- **macOS:** `CFBundleDocumentTypes` in the Info.plist. The app is the owner of QuakeC source and an
  alternative for maps, BSPs and folders.
- **Linux:** the MIME types of `packaging/linux/com.quakecstudio.QuakeCStudio.xml`, which the desktop
  entry lists and passes as `%F`. The entry does not list `inode/directory`, which can make some
  desktops use the app as their folder browser.
- **Windows:** a ProgID in the MSI for each kind. The app is under each extension's Open With and the
  default for none.

How the files reach the app also differs:

- **macOS** hands them to the running app through the app delegate.
  `apps/desktop/src/open_documents.rs` adds that to winit's delegate, and is the app's one use of
  `unsafe`.
- **Windows and Linux** start the app with the files as its arguments. A launch with paths first
  hands them to the copy already running, over the app's socket, and exits when that copy takes them.
  Zed's launches do the same over a named pipe and a Unix socket.

The Windows `quakec-studio.exe` carries the icon (`packaging/windows/quakec-studio.ico`, the SVG
again) and its version information. `apps/desktop/build.rs` embeds both with winresource.

The Flatpak's sandbox reaches:

- the home directory: projects, and the folders of Steam, GOG and Heroic, their Flatpak clients'
  under `~/.var/app` included;
- `/mnt` and `/media`, read only;
- the GPU, the display and sound;
- the network, for the agent's providers;
- the Secret Service (`org.freedesktop.secrets`), for the keychain.

## The install tests

Before anything is published, each package is installed on a runner that never built the app. It is
checked there with `quakec-ide doctor` (P4-18), called the host check below. This does three things:

- It reports the games it finds.
- It starts the preview host headless on a game and stops it over its bridge.
- It writes, reads back and deletes a keychain entry.

What is checked on each system:

- **macOS, before the install:** the package's signature is checked with
  `pkgutil --check-signature`, `spctl --assess --type install` accepts it and its staple is
  validated.
- **macOS, after `sudo installer -pkg ... -target /`:**
  - `spctl` assesses the app and its staple is validated.
  - Each of its four executables is checked as signed with the hardened runtime.
  - `/usr/local/bin/quakec-lsp` links into the app.
  - `quakec-ide` runs from the `PATH` for the host check.
  - The app's window opens.
- **Windows x64 and arm64:**
  - The MSI installs with `msiexec /qn`.
  - The install folder is on the machine `PATH`.
  - The host check runs, and the app's window opens.
  - The portable zip's host check runs too.
- **Linux x86_64 and aarch64:**
  - The deb installs with `apt` on Ubuntu 24.04. The host check runs, and the window opens under
    Xvfb.
  - `rpm --checksig` checks the rpm's signature against the key packages.quakecstudio.com serves. The
    rpm then installs with `dnf` in a Fedora 41 container, and the host check runs.
  - The AppImage runs its host check.
  - The Flatpak runs every check from inside its sandbox. A Steam folder holding LibreQuake as Quake
    (`packaging/linux/steam`) is found, the host starts on it, and the keychain is reached through
    gnome-keyring.

The game is LibreQuake (`cargo xtask assets fetch`); Quake's data is never used in CI.

## The package managers

A release, which is a tag with no `-`, is also published where a package manager finds it (P4-40).
Three jobs of the release workflow do it. Each runs after the GitHub release is made, so none names a
file that cannot be downloaded yet. The first two also run in the dry run and for a pre-release,
where they do everything but the push.

| Where | Install | Job |
| --- | --- | --- |
| The APT and YUM/DNF repository at [packages.quakecstudio.com](https://packages.quakecstudio.com), kept in [`quakecstudio/packages`](https://github.com/quakecstudio/packages) | `apt-get install quakec-studio` or `dnf install quakec-studio`, after the setup that page gives | **Add to packages.quakecstudio.com** |
| The Homebrew tap [`quakecstudio/homebrew-tap`](https://github.com/quakecstudio/homebrew-tap) | `brew install --cask quakecstudio/tap/quakec-studio` | **Update the Homebrew tap** |
| winget, through [`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs) | `winget install SmokeTurner.QuakeCStudio` | **Submit to winget** |

**The package repository.** `packaging/linux/repository.sh` does these in order:

1. It copies the release's debs and rpms into a checkout of `quakecstudio/packages`. The debs take
   the names Debian gives them (`quakec-studio_<version>_<architecture>.deb`).
2. It writes the metadata again over every package the repository holds:
   - `Packages`, with `dpkg-scanpackages --multiversion`;
   - `Release`, with `apt-ftparchive`, signed as `InRelease` and `Release.gpg`;
   - each architecture's `repodata`, with `createrepo_c`, its `repomd.xml` signed.
3. It checks every signature against `gpg/quakecstudio.asc`, the public key that repository
   publishes. So a key that is not the published one fails in the job and not on a user's machine.

The job commits and pushes with a deploy key. A push made with a deploy key, unlike one made with
`GITHUB_TOKEN`, starts that repository's own workflow. That workflow copies the repository to the S3
bucket behind packages.quakecstudio.com.

APT checks the signed metadata, so a deb carries no signature of its own. dnf checks both the
metadata and each rpm (`gpgcheck=1`, `repo_gpgcheck=1`), which is why the build signs the rpm.

**The release feed.** The same job writes `latest.json` at the root of quakecstudio/packages, from
`packaging/latest.json` with the release's version. It is served as
`https://packages.quakecstudio.com/latest.json`, and holds the release's version and the address of
its release page.

The app's update check reads the feed (P4-19, [`privacy.md`](privacy.md)). It runs from Help, Check
for Updates, and in the background once `updates.check = "daily"`. The app then shows how to update
with what installed it, and installs nothing itself:

| Installed with | The app shows |
| --- | --- |
| Homebrew | `brew upgrade --cask quakec-studio` |
| The MSI, by hand or by winget | `winget upgrade SmokeTurner.QuakeCStudio`, and Download, since Microsoft merges a release in its own time |
| The deb | `sudo apt update && sudo apt install --only-upgrade quakec-studio` |
| The rpm | `sudo dnf upgrade quakec-studio`, or `sudo yum upgrade quakec-studio` where there is no dnf |
| The macOS package, the portable zip, the AppImage, the Flatpak bundle, or no package | Download, which opens the release page in the browser |

Two kinds of run write no new feed:

- a pre-release, so no install is told of one;
- a run for a tag older than the release the feed names, which leaves the feed as it is.

The feed goes out with the debs and rpms, after the GitHub release is made. The cask and the winget
pull request go out in jobs of their own. So for a short while an install may be told of a release
its package manager does not have yet.

**The Homebrew tap.** The cask is `packaging/homebrew/quakec-studio.rb`. The job fills in the version
and the macOS package's SHA-256 from `SHA256SUMS`, checks the result with `ruby -c` and writes it to
`Casks/quakec-studio.rb` in the tap. The cask installs the same signed and notarized `.pkg` the
release publishes. So a change to what the package installs (`packaging/macos/`) is followed by a
change to the cask's `uninstall` and `zap`.

**winget.** The package is `SmokeTurner.QuakeCStudio`, as vouch is `SmokeTurner.Vouch`. Its publisher
is Smoke Turner, LLC, which:

- signs the executables;
- is the MSI's `Manufacturer` (`packaging/windows/quakec-studio.wxs`), the publisher Windows lists
  the app under;
- agrees to Microsoft's contributor license agreement.

The job uses [komac](https://github.com/russellbanks/Komac), fetched by release and checked by
SHA-256. Its steps are those of vouch-sh/vouch's release workflow, which reached them over many
releases:

1. It brings the fork `quakecstudio/winget-pkgs` up to date.
2. It writes the manifests from the release's two MSIs.
3. It takes `ReleaseNotes` out of them. winget expects a field published once in every version after,
   and komac cannot always fill it.
4. It makes every line end with CRLF, which winget-pkgs requires.
5. It pushes the manifests to the fork and opens a pull request against `microsoft/winget-pkgs`.

Microsoft reviews and merges the pull request in its own time, so the job's failure does not fail the
release. The job has no dry run, since nothing of it can run before the release's files are public.

komac updates a package winget already lists. So the first version is submitted by hand, once, by the
account that owns `WINGET_TOKEN`. That account agrees to Microsoft's contributor license agreement in
a comment on that pull request. Until Microsoft merges it the job fails:

```bash
komac new SmokeTurner.QuakeCStudio --version 2026.11.1 \
  --urls https://github.com/quakecstudio/editor/releases/download/v2026.11.1/quakec-studio-2026.11.1-windows-x64.msi \
  https://github.com/quakecstudio/editor/releases/download/v2026.11.1/quakec-studio-2026.11.1-windows-arm64.msi
```

### The publishing secrets

These secrets are repository-level, like the signing secrets.
[`quakecstudio/infra`](https://github.com/quakecstudio/infra) makes and sets each one
(`environments/github/`). Agents never handle their values.

| Secret | What it is | Used by |
| --- | --- | --- |
| `GPG_PRIVATE_KEY` | The private key of packages.quakecstudio.com, armored. It is an Ed25519 key that infra's Terraform generates. Its public half is `gpg/quakecstudio.asc` in `quakecstudio/packages` | `sign-rpm.sh` in the reusable build, `repository.sh` |
| `GPG_PASSPHRASE` | Its passphrase | the same |
| `PACKAGES_DEPLOY_KEY` | An SSH deploy key with write access to `quakecstudio/packages` alone | the checkout that pushes the repository |
| `HOMEBREW_TAP_DEPLOY_KEY` | An SSH deploy key with write access to `quakecstudio/homebrew-tap` alone | the checkout that pushes the cask |
| `WINGET_TOKEN` | A classic personal access token with the `public_repo` and `workflow` scopes, owned by `smoketurnerbot`, which has write access to the fork.<br>`smoketurnerbot` agrees to Microsoft's contributor license agreement on its first pull request, with the comment `@microsoft-github-policy-service agree company="Smoke Turner, LLC"`, as `vouch-bot` did on microsoft/winget-pkgs#366735.<br>komac cannot open the pull request with a fine-grained token. Without `workflow` its `sync-fork` cannot move the fork past upstream commits that change a workflow, as vouch-sh/vouch's release found | `komac` |

Replacing the GPG key means every user has to trust the new public key before their next install or
update. The deploy keys and the GPG key do not expire. The token expires when its owner sets it to.

## The signing secrets

The five Azure secrets and the ten `APPLE_*` ones are **repository-level**, by Justin's choice. So
only a workflow that signs may reference them. `.github/workflows/release.yml` passes each, by name,
to the reusable `.github/workflows/reusable-build.yml`, the one workflow that reads them.

Agents never handle their values. The reusable workflow's first job checks that each is set, and the
two `GPG_*` [publishing secrets](#the-publishing-secrets) with them. It prints no value.

| Secret | What it is | Used by |
| --- | --- | --- |
| `APPLE_APPLICATION_CERTIFICATE_PEM` | The Developer ID Application certificate, PEM | `security import` |
| `APPLE_APPLICATION_KEY_PEM` | Its private key, PEM | `security import` |
| `APPLE_APPLICATION_IDENTITY` | The certificate's SHA-1 fingerprint | `codesign --sign` |
| `APPLE_INSTALLER_CERTIFICATE_PEM` | The Developer ID Installer certificate, PEM | `security import` |
| `APPLE_INSTALLER_KEY_PEM` | Its private key, PEM | `security import` |
| `APPLE_INSTALLER_IDENTITY` | The certificate's SHA-1 fingerprint, which finds the identity's name for `productsign` | `productsign --sign` |
| `APPLE_KEYCHAIN_PASSWORD` | A password for the `build.keychain` the job makes and deletes, and for the PKCS#12 files it imports | `security` |
| `APPLE_NOTARY_KEY_ID` | The App Store Connect API key notarization signs in with | `notarytool` |
| `APPLE_NOTARY_ISSUER_ID` | That key's issuer | `notarytool` |
| `APPLE_NOTARY_KEY` | That key's `.p8` | `notarytool` |
| `AZURE_CLIENT_ID` | The Entra app registration that signs, trusted over OIDC | `aas-sign`, `azure/login` |
| `AZURE_TENANT_ID` | Its tenant | `aas-sign`, `azure/login` |
| `TRUSTED_SIGNING_ENDPOINT` | The Trusted Signing account's regional endpoint | `aas-sign`, `Azure/artifact-signing-action` |
| `TRUSTED_SIGNING_ACCOUNT` | The Trusted Signing account's name | `aas-sign`, `Azure/artifact-signing-action` |
| `CERTIFICATE_PROFILE` | The certificate profile that signs | `aas-sign`, `Azure/artifact-signing-action` |

**Owner and renewal:** every credential is Justin's.

**Apple secrets.** `smoketurner/smoketurner-infra` makes and copies every `APPLE_*` secret above
(`environments/apple/`, then `environments/github/`). App Store Connect lets only the Account Holder
create a Developer ID certificate, so a certificate is made in these steps:

1. The root makes the certificate's private key and CSR.
2. The Account Holder uploads the CSR in Certificates, Identifiers & Profiles.
3. The issued certificate goes back in as a Terraform variable.

Both Developer ID certificates last five years and are renewed the same way. The workflow imports
Apple's Developer ID G2 intermediate beside them, fetched from apple.com and checked against its
SHA-256. The intermediate is valid to 2031-09-17. The notary key is an App Store Connect team API key
with the Developer role. It stays valid until revoked.

**Entra app registration.** `github-actions-release-signing` signs every Smoke Turner project as
Smoke Turner, LLC, through the `vouch-azure-prod` account's `vouch-prod` certificate profile. It uses
federated credentials, not a secret, so nothing expires. `smoketurner/smoketurner-infra` manages this
repository's credential (`environments/azure/code_signing.tf`) and copies the five Azure values into
its secrets (`environments/github/main.tf`).

The credential trusts exactly
`repo:quakecstudio@343029298/editor@1420764495:workflow:release:ref_type:tag`. This is the subject
GitHub issues under the organization's customized OIDC claims:

- `workflow` is the calling workflow's name, `release`, not the reusable one's.
- `ref_type:tag` confines signing to tag runs.

Renaming `release.yml`'s workflow, or signing from a branch, fails Azure's login with AADSTS700213.
The first run of the workflow then named Sign failed so from a branch
([#23](https://github.com/quakecstudio/editor/issues/23)). Such a failure goes to Justin; it is not
worked around.

## Signing

### On macOS

The job does these in order:

1. It checks every secret above is set, builds for Apple silicon (`aarch64-apple-darwin`) and lays
   out the app.
2. It bundles each Developer ID certificate and key into a PKCS#12 file with the system's
   `/usr/bin/openssl`. It imports both into `build.keychain`, which is made the default keychain,
   with `codesign` and `productsign` allowed to use the keys.
3. It signs each executable and then the app with `/usr/bin/codesign --options runtime --timestamp`,
   the identity named by its SHA-1 fingerprint, and verifies it.
4. It stores the notary API key as the `notarytool-profile` keychain profile.
5. It notarizes and staples the app itself, so the app carries its ticket once installed and opens
   offline.
6. It makes the package with `package.sh pkg`, which refuses a payload holding AppleDouble `._`
   files.
7. It signs the package with `productsign` as the Developer ID Installer identity, and notarizes and
   staples it.

It always deletes the keychain.

### On Windows

A tag's run does these in order:

1. It signs the four executables with `skeeto/aas-sign`, which exchanges the job's OIDC token for an
   Azure token itself.
2. It checks each Authenticode signature. The zip and the MSI are made after that.
3. `azure/login` signs in to the Azure CLI over OIDC with the same app registration and no
   subscription (`allow-no-subscriptions`).
4. Microsoft's `Azure/artifact-signing-action` signs each MSI, using that login and no other
   credential. `aas-sign` signs PE files only, while this action signs through SignTool ("You can
   sign all file types that SignTool supports", the
   [Artifact Signing FAQ](https://learn.microsoft.com/azure/artifact-signing/faq)).
5. It checks the MSI's Authenticode signature before the MSI is attested.

The action of step 4 runs on Windows x64 runners only. Both Windows jobs build there, arm64 included.

## Checking an attestation

Every package has a build provenance attestation from `actions/attest`. It is made in the job of
`reusable-build.yml` that built the package and signed with that workflow's OIDC identity. Check a
downloaded package with:

```bash
gh attestation verify quakec-studio-2026.11.1-windows-x64.msi --repo quakecstudio/editor \
  --signer-workflow quakecstudio/editor/.github/workflows/reusable-build.yml
```

## The compatibility list

Every release tag also runs the release workflow's **Regenerate the compatibility list** job
(P4-21, COMP-9). It fetches the conformance corpus, writes
[`docs/compatibility.md`](compatibility.md) with `cargo xtask compatibility`, attaches it to the
run and shows it in the job summary. The job fails when the list on the tagged commit differs
from the one it wrote. In that case, commit the attached list and tag again.

To write the list before tagging, with the corpus fetched (`cargo xtask corpus fetch`):

```bash
cargo xtask compatibility
```

`corpus/compatibility.toml` records what the list cannot measure: why a codebase is not
compared in the compiler differential, and the issues that track each gap.

## The smoke test

`cargo xtask smoke` runs what a modder does, end to end, before a tag. It runs locally only, not
in CI. It builds the release `quakec-ide` and runs these journeys, each over MCP unless named:

- **Generated levels**: `map.generate`, a full `map.compile`, `map.playability`, then
  `preview.play`. A bot whose goal is the exit plays the level twice (`game.find_exit`):
  - with `god`, when it must reach the exit;
  - with no cheats, when the report only records how far it got.
- **Real levels**, for each game whose install `--game` names: id 1.01's e1m1 to e1m2, e1m1 in
  coop with a bot, the rerelease's hip1m1 and mg1, QuakeWorld's dm3 with three bots, and Hexen
  II's demo1 with each class.
- **id's levels**, with a Quake install: every level of id's Quake, from the start map through
  the four episodes and their secret levels to the end map. The same bot plays each with
  `god` and must reach its exit, and then the next level must load. `god` saves the bot from its foes only:
  when it stays in lava for two to four seconds it dies, as it would without. In a level that is not the
  first of its episode the bot has every weapon, as a player that came from the level before may.
  The end map is the one
  exception: the game ends there, so reaching its end is enough. Four levels play at once, each in
  a game of its own, and the 32 take about 40 minutes. `--level e1m3,e2m6` plays only those named.
- **A mod**: QuakeC edited, checked, fixed with a quick fix, undone, played (the edit shows in
  the player's health), committed with git and restored from a checkpoint.
- **A map built by hand**: rooms, a passage, a brush moved, undone, saved, reopened, compiled
  and played from the editor.
- **The command line**: `new`, `build`, `check`, `test`, `doctor` and `run`.
- **An agent over ACP**: a stub agent, built into xtask, is started as the agent panel starts
  one. It reads and writes a file through the client, asks permission, and generates, compiles
  and plays a level through the MCP server it is handed. `--live-agent` also gives Claude Code
  the same kind of task through its ACP adapter. That needs Node and a signed-in `claude`, and
  costs tokens.
- **The sweep**: every command, called once on MCP and once on the command line with the least
  parameters its schema takes. A crash, a lost server or no answer in time fails; a refusal
  passes.

```bash
cargo xtask smoke --game quake=<Quake dir> --game hexen2=<Hexen II dir> [--on-screen] [--live-agent]
```

`--journey`, `--size`, `--seed` and `--level` narrow the run. `--on-screen` also runs one generated level,
the mod, the map, the stub agent and the sweep in the desktop app, whose window opens on the screen: through its
socket, then through `quakec-ide mcp --connect`. Every server and app runs with its home and
data folders in the run's scratch folder, so the run never touches the user's settings.

The run writes `target/smoke/<run>/report.md` and `report.json`, and keeps each failure's files
under `failures/`. It compares the report with the last run's, kept as `smoke/last.json` in the
app's cache folder, and lists each case that passed then and fails now.

## Removing QuakeC Studio from a Mac

The package installs the app and two links, and macOS records them under the package's
identifier. To remove them:

```bash
sudo rm -rf "/Applications/QuakeC Studio.app"
sudo rm -f /usr/local/bin/quakec-ide /usr/local/bin/quakec-lsp
sudo pkgutil --forget com.quakecstudio.QuakeCStudio
```

The app's own files stay where `qs-paths` puts them: settings and data in
`~/Library/Application Support/QuakeC Studio`, its cache in `~/Library/Caches/QuakeC Studio`
and its logs in `~/Library/Logs/QuakeC Studio`. Remove those folders too for a clean slate.
