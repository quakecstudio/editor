# qs-update

Says when there is a newer release, and how to get it. It never downloads or installs one.

- **Layer:** L5 commands.
- **Spec sections:** none. [`privacy.md`](../../docs/privacy.md) lists the request that it makes, and
  [`releasing.md`](../../docs/releasing.md) says how the answer is published.

## How it asks

It makes one request, for `https://packages.quakecstudio.com/latest.json`. The request names the app, and says nothing
about you or your computer. The app asks when you run `help.check_for_updates`. It asks by itself, once a day, only
when the setting `updates.check` is `daily`.

## How you update

That depends on how the app was installed. `Install::channel` works it out from the files that are there:

| Channel | How it is known | How to update |
| --- | --- | --- |
| `Homebrew` | macOS, and Homebrew has a folder for the app | `brew upgrade --cask quakec-studio` |
| `MacPackage` | macOS otherwise | Download |
| `Msi` | Windows, and the app is under Program Files | `winget upgrade SmokeTurner.QuakeCStudio`, or download |
| `PortableZip` | Windows otherwise | Download |
| `Flatpak` | `/.flatpak-info` exists | Download |
| `AppImage` | `APPIMAGE` is set | Download |
| `Deb` | The app is under `/usr` but not `/usr/local`, and `dpkg` lists it | `sudo apt update && sudo apt install --only-upgrade quakec-studio` |
| `Rpm` | The app is under `/usr` but not `/usr/local`, and there is an RPM database | `sudo dnf upgrade quakec-studio`, or `yum` where there is no `dnf` |
| `Unpackaged` | None of these: you built it | Download |

## Where things are

| Place | What is there |
| --- | --- |
| `version.rs` | `Version`, such as `2026.12.1`, and which of two is newer |
| `feed.rs` | The request, and checking the answer. A link that is not to one of our release pages is refused |
| `channel.rs` | How the app was installed |
| `state.rs` | When it last asked, kept in `update.json` |
