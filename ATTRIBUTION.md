# Attribution

Every asset in this repository (images, fonts, sounds, MIDI files and SoundFonts, and Quake
formats such as `.mdl`, `.bsp` and `.wad`: files that cannot carry an SPDX header) has one row
below saying who made it, where it came from and its license. `cargo xtask attribution` fails
when an asset has no row, when a row names a file that is not in the repository, when a path is
listed twice, when the author or source is empty, or when the license is not one of these SPDX
identifiers: `GPL-3.0-or-later`, `GPL-2.0-or-later`, `CC0-1.0`, `CC-BY-4.0`, `CC-BY-SA-4.0`,
`MIT`, `Apache-2.0`, `OFL-1.1`, `ISC`, `LicenseRef-GeneralUser-GS` (the GeneralUser GS
SoundFont's own license), or several of them joined with ` AND ` for a file whose parts differ.
Adding another license is a PR that changes this list and `ASSET_LICENSES` in
`xtask/src/attribution.rs`, after checking that it may be distributed with a GPL-3.0-or-later
program.

Quake's game data (`pak0.pak`, `pak1.pak` and anything taken from them) is never committed and
never listed here.

Format: one row per file, the path in backticks relative to the repository root.

| Path | Author | Source | License |
| --- | --- | --- | --- |
| `docs/design/mockups/01-play-loop.png` | QuakeC Studio contributors | Mockup drawn for this project; source in `docs/design/mockups/source/` | GPL-3.0-or-later |
| `docs/design/mockups/02-paused-inspect.png` | QuakeC Studio contributors | Mockup drawn for this project; source in `docs/design/mockups/source/` | GPL-3.0-or-later |
| `docs/design/mockups/03-inline-edit.png` | QuakeC Studio contributors | Mockup drawn for this project; source in `docs/design/mockups/source/` | GPL-3.0-or-later |
| `docs/design/mockups/04-command-palette.png` | QuakeC Studio contributors | Mockup drawn for this project; source in `docs/design/mockups/source/` | GPL-3.0-or-later |
| `docs/design/mockups/05-map-editor.png` | QuakeC Studio contributors | Mockup drawn for this project; source in `docs/design/mockups/source/` | GPL-3.0-or-later |
| `docs/design/mockups/06-theme-and-chrome.png` | QuakeC Studio contributors | Mockup drawn for this project; source in `docs/design/mockups/source/` | GPL-3.0-or-later |
| `docs/design/mockups/07-play-options.png` | QuakeC Studio contributors | Mockup drawn for this project; source in `docs/design/mockups/source/` | GPL-3.0-or-later |
| `docs/design/mockups/source/assets/engine-scene.svg` | QuakeC Studio contributors | Drawing made for the mockups | GPL-3.0-or-later |
| `docs/design/mockups/source/assets/map-3d.svg` | QuakeC Studio contributors | Drawing made for the mockups | GPL-3.0-or-later |
| `docs/design/mockups/source/assets/map-top.svg` | QuakeC Studio contributors | Drawing made for the mockups | GPL-3.0-or-later |
| `apps/desktop/assets/fonts/IBMPlexSans-Regular.ttf` | IBM Corp. | IBM/plex release `@ibm/plex-sans@1.1.0`, `ibm-plex-sans.zip` (sha256 `fb365d910566e6d199cc2c15579a7dd9a267128e18431a394ed81f1970c69200`); license in `apps/desktop/assets/fonts/IBMPlexSans-OFL.txt` | OFL-1.1 |
| `apps/desktop/assets/fonts/IBMPlexSans-SemiBold.ttf` | IBM Corp. | IBM/plex release `@ibm/plex-sans@1.1.0`, `ibm-plex-sans.zip`; license in `apps/desktop/assets/fonts/IBMPlexSans-OFL.txt` | OFL-1.1 |
| `apps/desktop/assets/fonts/JetBrainsMono-Regular.ttf` | The JetBrains Mono Project Authors | JetBrains/JetBrainsMono release `v2.304`, `JetBrainsMono-2.304.zip` (sha256 `6f6376c6ed2960ea8a963cd7387ec9d76e3f629125bc33d1fdcd7eb7012f7bbf`); license in `apps/desktop/assets/fonts/JetBrainsMono-OFL.txt` | OFL-1.1 |
| `apps/desktop/assets/fonts/NotoSansSC-Regular.otf` | Adobe (the Noto CJK fonts, for Google) | notofonts/noto-cjk at `523d033d6cb47f4a80c58a35753646f5c3608a78` (tag `Sans2.004`), `Sans/SubsetOTF/SC/NotoSansSC-Regular.otf` (sha256 `faa6c9df652116dde789d351359f3d7e5d2285a2b2a1f04a2d7244df706d5ea9`); license in `apps/desktop/assets/fonts/NotoSansCJK-OFL.txt` | OFL-1.1 |
| `apps/desktop/assets/fonts/lucide.ttf` | Lucide Icons and Contributors; Cole Bemis for the icons derived from Feather | lucide-icons/lucide release `1.57.0`, `lucide-font-1.57.0.zip` (sha256 `297023825c613e950345aa2c1b941788538497b7be0fc88d5b0dca23f85bacee`); license in `apps/desktop/assets/fonts/Lucide-LICENSE.txt` | ISC AND MIT |
| `crates/qs-render/assets/charset.tga` | FTE's team and its contributors | fte-team/fteqw at `f937b9d88f71fc4429db5fe56c6a98d922711b2e`, the picture whose bytes `engine/client/lhfont.h` lists: the characters drawn for a game that has none (sha256 `65ad617ae4e2c4765a1af3d1a24c7afa4390ce4b3fe94b16587712f9e2342734`) | GPL-2.0-or-later |
| `crates/qs-render/assets/palette.lmp` | FTE's team and its contributors | fte-team/fteqw at `f937b9d88f71fc4429db5fe56c6a98d922711b2e`, the colours `default_quakepal` of `engine/client/renderer.c` lists: the palette of a game that has none (sha256 `6b20b5bc4ea965ef1852b05670d043ca16148a0ecad4e63028121c8aebc268fe`) | GPL-2.0-or-later |
| `crates/qs-sound/assets/GeneralUser-GS.sf2` | S. Christian Collins | mrbumpy409/GeneralUser-GS at `684543d5e5efaef08d02be50dcda8d552478fa60` (v2.0.3), `GeneralUser-GS.sf2` (sha256 `9575028c7a1f589f5770fccc8cff2734566af40cd26ed836944e9a5152688cfe`); license in `crates/qs-sound/assets/GeneralUser-GS-LICENSE.txt` | LicenseRef-GeneralUser-GS |
| `apps/desktop/assets/icon.png` | QuakeC Studio contributors | `packaging/linux/com.quakecstudio.QuakeCStudio.svg` rendered at 256 pixels with `rsvg-convert`, for the About window (P7-17) | GPL-3.0-or-later |
| `packaging/linux/com.quakecstudio.QuakeCStudio.svg` | QuakeC Studio contributors | Drawn for the app's Linux packages (P4-18), in the ember accent of `docs/design/tokens.toml` | GPL-3.0-or-later |
| `packaging/macos/QuakeCStudio.icns` | QuakeC Studio contributors | `packaging/linux/com.quakecstudio.QuakeCStudio.svg` rendered at 16 to 1024 pixels with `rsvg-convert` and packed with `iconutil -c icns` | GPL-3.0-or-later |
| `packaging/windows/quakec-studio.ico` | QuakeC Studio contributors | `packaging/linux/com.quakecstudio.QuakeCStudio.svg` rendered at 16 to 256 pixels with `rsvg-convert` and packed with ImageMagick | GPL-3.0-or-later |
| `apps/desktop/fixtures/keep/gfx/keep.wad` | QuakeC Studio contributors | Made-up textures generated by `apps/desktop/fixtures/keep/gfx/generate.py` | GPL-3.0-or-later |
| `apps/desktop/fixtures/keep/gfx/palette.lmp` | QuakeC Studio contributors | A made-up palette, not id's, generated by `apps/desktop/fixtures/keep/gfx/generate.py` | GPL-3.0-or-later |
| `apps/desktop/snapshots/command-line.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/game-question.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/next-edit.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-balance.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-budget.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-editor.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/texture-import.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-leak.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-lights.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-panes.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-lit.png` | QuakeC Studio contributors | Rendered by the map view's tests (`apps/desktop/src/map/view/tests.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-textured.png` | QuakeC Studio contributors | Rendered by the map view's tests (`apps/desktop/src/map/view/tests.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-editor-zoom-200.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/shell-contrast.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/shell-light.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/shell-light-contrast.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/shell-zoom-200.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-shapes.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-issues.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-key-choices.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-key-offers.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-logic.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-uv.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/map-view.png` | QuakeC Studio contributors | Rendered by the app's map view test (`apps/desktop/src/map/view/tests.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/new-project.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/new-project-add-ons.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/palette.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/palette-prompt.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/project.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/search.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/play-options.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/shell.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/shell-editor-only.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/shell-left-hidden.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/shell-resized.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `apps/desktop/snapshots/terminal.png` | QuakeC Studio contributors | Rendered by the app's snapshot harness (`apps/desktop/src/snapshots.rs`) | GPL-3.0-or-later |
| `crates/qs-sound/src/ogg/tone-mono.ogg` | QuakeC Studio contributors | A 440 Hz sine, 0.25 s at 22050 Hz mono, generated with `ffmpeg -f lavfi -i sine=frequency=440:sample_rate=22050:duration=0.25 -ac 1 -c:a libvorbis -q:a 0` | GPL-3.0-or-later |
| `crates/qs-sound/src/ogg/tone-stereo.ogg` | QuakeC Studio contributors | A 660 Hz sine, 0.25 s at 44100 Hz stereo, generated with `ffmpeg -f lavfi -i sine=frequency=660:sample_rate=44100:duration=0.25 -ac 2 -c:a libvorbis -q:a 0` | GPL-3.0-or-later |
| `crates/qs-sound/src/ogg/tone-3ch.ogg` | QuakeC Studio contributors | A 330 Hz sine, 0.1 s at 22050 Hz in three channels, generated with `ffmpeg -f lavfi -i sine=frequency=330:sample_rate=22050:duration=0.1 -ac 3 -c:a libvorbis -q:a 0` | GPL-3.0-or-later |
| `crates/qs-mdl/LICENSE-iqm.txt` | Lee Salzman | `iqm/LICENSE` of fte-team/fteqw at `f937b9d88f71fc4429db5fe56c6a98d922711b2e` (sha256 `2912d5bc70c2358af5e3a2690531fce2fc3858c687319bdb09a373b5dfba2f85`), the notice of the IQM exporter the model importers are ported from (ADR-0030); license in `crates/qs-mdl/LICENSE-iqm.txt` | MIT |
| `crates/qc-codegen/LICENSE-gmqcc.txt` | Dale Weiler, Wolfgang Bumiller | `LICENSE` of graphitemaster/gmqcc at `888ad563c7ff825ef049105adc9142e46a7cfb83` (sha256 `4b63d4a51de6388ba4ddf035bc703dcd44cec00defdfe21ba3522f720f3c2fac`), the notice of the compiler the GMQCC dialect's code generation is ported from (L-90); license in `crates/qc-codegen/LICENSE-gmqcc.txt` | MIT |
| `crates/qc-preproc/LICENSE-gmqcc.txt` | Dale Weiler, Wolfgang Bumiller | `LICENSE` of graphitemaster/gmqcc at `888ad563c7ff825ef049105adc9142e46a7cfb83` (sha256 `4b63d4a51de6388ba4ddf035bc703dcd44cec00defdfe21ba3522f720f3c2fac`), the notice of the compiler whose command line and settings file the GMQCC dialect's options are read as (GMQ-34.1, GMQ-35); license in `crates/qc-preproc/LICENSE-gmqcc.txt` | MIT |
| `crates/qc-sema/LICENSE-gmqcc.txt` | Dale Weiler, Wolfgang Bumiller | `LICENSE` of graphitemaster/gmqcc at `888ad563c7ff825ef049105adc9142e46a7cfb83` (sha256 `4b63d4a51de6388ba4ddf035bc703dcd44cec00defdfe21ba3522f720f3c2fac`), the notice of the compiler whose intrinsics and code generation's checks the GMQCC dialect's analysis is ported from (GMQ-33, GMQ-34); license in `crates/qc-sema/LICENSE-gmqcc.txt` | MIT |
| `docs/spec/vectors/fte-server/models/bones.dpm` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
| `docs/spec/vectors/fte-server/models/bones.iqm` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
| `docs/spec/vectors/fte-server/models/bones.psa` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
| `docs/spec/vectors/fte-server/models/bones.psk` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
| `docs/spec/vectors/fte-server/models/bones.zym` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
| `docs/spec/vectors/fte-server/models/kingpin.mdl` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
| `docs/spec/vectors/fte-server/models/life.mdl` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
| `docs/spec/vectors/fte-server/models/quake.mdl` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
| `docs/spec/vectors/fte-server/models/quake2.md2` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
| `docs/spec/vectors/fte-server/models/quake3.md3` | QuakeC Studio contributors | A made-up model, written by `docs/spec/vectors/fte-server/models/make.py` | GPL-3.0-or-later |
