<p align="center"><img src="assets/logo.svg" alt="WinRust Offline" width="160"></p>

# WinRust Offline

**A local-first Windows shell forked from [Lemxy/WinRust](https://github.com/Lemxy/WinRust).** The original project and its contributors created the Windows shell, taskbar, file manager, search, Task Manager and supporting tools. This fork adds offline restrictions and taskbar improvements; it is maintained independently and is not an official upstream release.

[简体中文](README.zh.md) · [Original project](https://github.com/Lemxy/WinRust) · [Offline behavior](OFFLINE.zh.md)

The fork retains the upstream Git history and original [MIT](LICENSE-MIT) / [Apache-2.0](LICENSE-APACHE) licenses. Its starting upstream revision is `c46def6e53f3` (version 0.8.1).

## Changes in this fork

- Same-application windows stay grouped. Hovering over a group on either monitor shows selectable live window previews. Separate task buttons remain an optional setting.
- Secondary-monitor Start buttons support the Win+X right-click menu.
- Right-clicking an icon in the hidden-icons panel keeps the panel visible while the application's context menu is open.
- Tray position queries return the actual drawn icon bounds, including after the pointer leaves. Popups keep the last hovered monitor as their anchor; version 4 popup events use the icon center instead of the cursor.
- QQ NT panels on secondary monitors remain masked while their initial asynchronous layout settles. An independent window-event thread covers hidden window reuse; rendering resumes after the target bounds remain stable for at least 120 ms. Ordinary windows recover their original region without being repositioned.
- QQ NT hover panels that clamp themselves to the primary display are anchored to the hovered icon's monitor. Moving from the icon into its panel keeps it open; leaving both closes it after a short grace period. Only a newly shown QQ hover panel is repositioned.
- Native tray hover callbacks allow applications such as QQ/TIM to display their own unread-message popups. WinRust does not read chat contents. Behavior still depends on the application's tray implementation.
- Quick settings includes a playback-device picker beside the volume slider. Volume controls follow the current default device.
- Settings choice buttons receive clicks correctly, and file-manager scrollbars follow the active palette.
- Task Manager supports `Alt+E` to end the selected task and `Delete` when the list has focus. Delete still edits text in the search field; press Down to focus the results. Holding an end-task shortcut triggers it only once.
- Restart and shutdown buttons have been removed from the taskbar's right-hand section.

## Offline behavior

The installer does not check for or download updates. Installation uses only embedded components and removes the legacy `WinRust-update` task. Adjacent `payload` folders cannot override the components inside an installer.

The online mod store, external command/script mods, mod startup commands and mod downloads are disabled. Defender exclusions and disabling VBS/memory integrity are blocked; undoing previously applied changes remains supported.

Installation creates Windows Firewall outbound-block rules for installed WinRust executables. Local indexing, audio, window management and Windows network settings remain available. These rules depend on the firewall being enabled and do not control third-party programs a user launches.

The experimental `plugins/chrome-rs` component has no HTTP transport and accepts local pages only. It is excluded from the installer and has not been build-verified here because its locked dependencies are unavailable in the local cache.

Offline operation cannot guarantee the absence of malware, vulnerabilities or a compromised operating system, dependency or toolchain. Review the source and build your own installer when provenance matters.

## Build

Use Windows x64, the Rust MSVC toolchain and Visual Studio C++ Build Tools with a Windows SDK. Prepare the locked dependency cache once:

```powershell
cargo fetch --locked
cargo fetch --locked --manifest-path plugins/rust-search/Cargo.toml
```

Then build the self-contained installer:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-all.ps1
```

The build scripts use `--locked --offline`. The output is `target\release\plugin-launcher.exe`; all installed components are embedded. Preparing dependencies and GitHub Actions build runners may use the network; the resulting installer has no remote updater.

Unit/integration tests, test fixtures, self-test commands, regression/benchmark tooling and test-only dependencies have been removed from this fork. CI builds the installer without running a test suite.

## Install and update

Run your locally built installer as administrator and select the components you need. It changes Windows shell integration and can replace the taskbar or Explorer shell. Use a local installer again for manual updates; settings are retained.

```powershell
plugin-launcher install topbar --yes --lang en
plugin-launcher update topbar --lang en
plugin-launcher list
```

The installed copy is registered as **WinRust Offline** in Windows Installed apps. To remove it, use that entry, the installer's removal action, or:

```powershell
plugin-launcher rollback --yes
```

The optional `purge` component permanently removes bundled Windows apps. It is not part of the default installation and has no undo for removed apps.

## Upstream and attribution

Original repository: **[Lemxy/WinRust](https://github.com/Lemxy/WinRust)**.

Fork repository: **[skytomato98/WinRust-Offline](https://github.com/skytomato98/WinRust-Offline)**.

The remaining upstream-language documents describe the original project and may mention features disabled in this fork. This README, the Chinese README and the offline-behavior document describe this fork's behavior. Preserve upstream copyright and license notices when redistributing it.
