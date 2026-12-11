# PortableStart

A start menu for a portable Windows drive. One `PortableStart.exe` scans the
drive, shows the apps as tiles, and starts them. Nothing is installed. The
favorites and settings file travels with the drive.

![PortableStart start menu](docs/screenshot.png)

## Features

- App grid with live search: type a name and press Enter to start the top match.
- Favorites tab with pinned apps, sorted alphabetically.
- Categories: All Apps, Rust & Dev, Creative & Art, Tech & Diagnostics.
- Per-tile edit (name, description, category), hide, and **Run as admin** (UAC).
- Dark and light themes, five accent colors, and a custom font.
- **Packages** window: a thin front end for the Scoop copy on the drive.
  Install, remove, update, and search packages.
- One **Terminal tools** tile for console apps (trippy, gping, dust, dua,
  bottom, fastfetch, and more). Console apps stay out of the app grid.
- All paths are relative to the drive root, so the same copy works on `D:`,
  `E:`, or `F:`.

In the Portable start with bundled apps nirsoft apps do trigger Microsoft defender as they are password crackers

## How it finds apps

The launcher walks up from its own exe to the folder that holds `Scoop\` or
`_PortableApps\`, and uses that folder as the drive root. It then scans:

1. `Scoop\apps\<name>\current` (follows the junction).
2. `_PortableApps\<folder>`.
3. Any other folder on the drive root, up to 4 levels deep.
4. Single-file tools (`.exe`) on the drive root.
5. Handwritten entries in `apps.json` and `apps\*.json`.

When two builds of an app exist, the scan keeps one tile. It also drops the
32-bit tool when a matching 64-bit build is present.

## apps.json

Put `apps.json` next to the exe, or put one JSON file per app in an `apps\`
folder. `{root}` becomes the drive root.

```json
{
  "apps": [
    {
      "id": "example",
      "name": "Example",
      "category": "tech",
      "exe": "{root}/_PortableApps/Example/example.exe",
      "args": ["--portable"],
      "env": { "EXAMPLE_HOME": "{root}/_PortableApps/Example/data" },
      "workdir": "{root}/_PortableApps/Example",
      "tags": ["tool"],
      "description": "What this app does"
    }
  ]
}
```

Categories: `rust`, `creative`, `tech`. Use `link` instead of `exe` to open a
page in the browser. Optional `min_os` and `arch` fields skip entries built for
another system.

## Settings

`launcher.json` is created next to the exe. It holds the pinned apps, hidden
apps, edits, theme, accent color, and font. Stored paths have no drive letter.

## Build

Requirements: Windows 10 or 11 and a Rust toolchain. MinGW `windres` embeds
`app.ico` in the exe. Without it, the build still works but keeps the default
icon.

```sh
cargo build --release
```

Output: `target\release\portable_launcher.exe`. Copy it to the drive root as
`PortableStart.exe`.

Keep `app.ico`, `app_icon_64.rgba`, and `donate_434x100.rgba` in the project.
The build reads them.

## Release package

`tools\package_release.ps1` builds the exe and packs the favorite apps from
`release-apps.txt`, the config files, the fonts, and a portable Scoop copy into
a ZIP. It uploads the ZIP to the GitHub release for the tag.

```powershell
powershell -ExecutionPolicy Bypass -File tools\package_release.ps1 -Tag v0.1.0
```

Use `-NoUpload` to make the ZIP without uploading it. The ZIP is split into
parts under 2 GB when it is larger than the GitHub release limit.

The package also holds `OPTIONAL-APPS.md`. It lists the apps that are not in the
ZIP, so users can install them from the launcher's Packages window.

The GitHub Actions workflow builds `PortableStart.exe` when a version tag is
pushed. Run the packaging script to add the full ZIP to that release. The
standalone exe has no Scoop copy next to it, so its Packages search finds
nothing; search and installs need the full ZIP package.

Package search reads the bucket manifests under `Scoop\buckets` directly
(matching app names and shipped binaries, like `scoop search`), so it works
offline and does not depend on PowerShell's table formatting. It falls back
to `scoop search` only when no local bucket is present.

## Tests

```sh
cargo test --release
```

## Support

[![Buy me a beer](tools/donate.svg)](https://www.buymeacoffee.com/vibellm)
