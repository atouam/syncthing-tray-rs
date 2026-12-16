# syncthing-tray

A Windows tray companion for Syncthing. Double-click the tray icon with the left mouse button to open the Web UI while Syncthing is running. A single left-click does nothing. Right-click for controls. Hover for transfer rates, connected devices and local folder progress.

The icon stays blue during normal activity. Hover to see syncing progress, scanning, or individual paused folders.

| Icon | Meaning |
| --- | --- |
| Blue | Running |
| Blue with a white-rimmed charcoal pause symbol | All devices or all folders paused |
| Plain gray | Stopped, starting, connecting, restarting or stopping. Hover for the current status. |
| Plain red | Folder error or Web UI unavailable for at least 15 seconds |

Progress is based on bytes needed by this computer across active folders. Pause all devices and Resume all devices affect all peers, including any you previously paused individually.

## Setup

Run **syncthing-tray-setup.exe** from your Windows account. If prompted, quit the running tray first. **Quit** also requests a graceful Syncthing shutdown.

- **Install for me only** is the default for new installs. It uses `%LOCALAPPDATA%\Programs`.
- **Install for all users** uses Program Files. Only the tray package requests administrator approval. Run the wizard normally so it checks your account's folders, registry and PATH even if a different administrator approves.

Setup always creates a **Start menu shortcut**. The **desktop shortcut** is optional and off by default. Both follow the tray installation scope. Uncheck the desktop shortcut on reinstall to remove it if it still points to this copy of the tray.

New installations allow custom folders. Updates reuse the registered scope and folder, preferring the personal copy if both exist. Keep copies in separate folders and uninstall before moving one.

Setup reuses an existing Syncthing. The optional bundled copy installs only for your account, even with a shared tray. Choose a writable folder for automatic updates. The default is `%LOCALAPPDATA%\Programs\Syncthing`. Other accounts need access to their own or a shared copy. Setup leaves services, PATH and startup settings alone.

Uninstalling the tray keeps Syncthing and removes only the tray's own startup registration for the account running the uninstaller.

## Using the tray

Open **Online** for **Stop** and **Restart**. When Syncthing is stopped, the menu shows **Offline** and offers **Start Syncthing** directly. Double-clicking the stopped tray icon does nothing.

During **Starting…**, **Connecting…**, **Stopping…** and **Restarting…**, the menu shows an amber dot and only offers **Settings** and **Quit**. The tray icon stays gray. If Syncthing is running but its API remains unreachable, the menu shows **Connection failed** with a red dot and the tray keeps retrying.

**Rescan all** requests a scan in the background. It is available when the API is online and at least one folder is unpaused.

For portable use, quit any earlier copy and run `syncthing-tray.exe` from a permanent folder. The tray looks for Syncthing in the bundled installer's registered folder, `Program Files\Syncthing`, `%LOCALAPPDATA%\Programs\Syncthing`, then the tray's PATH. It reads `config.xml` from `STHOMEDIR`, `STCONFDIR` or `%LOCALAPPDATA%\Syncthing`, contacts only a loopback API and keeps no separate key file.

The menu follows the Windows app theme when opened. High contrast and unsupported Windows versions use the system default.

Both settings default to off.

- **Start with Windows** applies to the copy you are running. If Windows points to another copy or an old location, the box is unchecked. Check it to switch startup to this copy or to restore startup after disabling it in Task Manager. Opening the menu makes no changes. Unchecking removes only this copy's Run entry and leaves Windows' approval value alone.
- **Start Syncthing automatically** starts Syncthing once at tray launch if no process is detected. The setting is stored as `StartSyncthing` under `HKCU\Software\syncthing-tray`. Syncthing handles crash recovery.

**Stop** keeps the tray running. **Quit** exits the tray after requesting shutdown. If the API is unreachable, the tray exits without forcing Syncthing to stop.

## Build on Windows

Use Rust with the MSVC toolchain and the Windows SDK. Run `cargo build --locked --profile dist` for `target/dist/syncthing-tray.exe` and `cargo test --locked` for unit tests. The ignored integration test requires a disposable Syncthing profile under target/test-profile, a test folder labeled Tray Test, a peer and port 48384. It restarts and stops that profile.

## Package a Windows release

From the repository root, use PowerShell 7 with the Windows SDK, Rust MSVC x64 and Inno Setup 7.

~~~powershell
./scripts/release.ps1
~~~

The command builds the portable tray and a single offline installer. It downloads the latest stable Windows x64 Syncthing ZIP when missing and verifies its SHA-256 against the GitHub release metadata before extracting it. Build intermediates, cached archives and verified digests stay under `target/`. The release files are in **dist/**.

- **syncthing-tray.exe** is the portable tray.
- **syncthing-tray-setup.exe** includes the tray and optional Syncthing.
- **SHA256SUMS** covers both executables.

Pass -Compiler with the full path to ISCC.exe if needed. The script searches target/installer/compiler, PATH and standard Inno Setup 7 locations. To select a version, use the following commands. The second requires a previously verified archive and cached Cargo dependencies.

~~~powershell
./scripts/release.ps1 -SyncthingTag v2.2.0
./scripts/release.ps1 -SyncthingTag v2.2.0 -Offline
~~~

[installer/syncthing.iss](installer/syncthing.iss) builds the visible per-user wizard and owns the optional Syncthing uninstall entry. It checks for Syncthing again after the hidden [tray package](installer/tray.iss) finishes. [installer/common.iss](installer/common.iss) contains shared settings and detection. Distribute only the setup EXE for installation. Each program can be uninstalled independently.

### Silent deployment

~~~powershell
./dist/syncthing-tray-setup.exe /CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
~~~

Specify either /CURRENTUSER or /ALLUSERS for predictable deployments. Without a switch, setup uses the same defaults as the interactive wizard. For a new installation, override the separate directories with /DIR="C:\Apps\Tray" and /ENGINEDIR="C:\Apps\Syncthing". On updates, omit /DIR or specify the registered tray folder. Choose a Syncthing directory writable by the launching account.

Use /MERGETASKS="!engine" for a tray-only install. For SYSTEM deployments use /ALLUSERS /MERGETASKS="!engine". Use /TASKS="engine,desktopicon" for the optional Syncthing install and a desktop shortcut. Existing Syncthing installations are preserved. Setup checks folder access before copying files. If Syncthing installation fails after the tray is installed, rerun setup to finish.

## Artwork

The editable SVG sources and pre-generated Windows ICO files live side by side in [assets](assets/). Rust and Inno Setup use the ICO files directly. Normal builds require no icon generator.

To change an icon, edit its SVG and export the matching ICO before building. Keep the status icons at 32×32 with transparency and preserve the multiple sizes in `logo.ico`. The current ICOs retain the original pixels. Re-exporting can change antialiasing.

The [Syncthing project](https://github.com/syncthing/syncthing/tree/v2.2.0/assets) provides the blue logo, PNG and application icon. The paused SVG adds a white-rimmed pause symbol. The stopped and error variants use the shapes and colors from [Marius Kittler’s Syncthing Tray artwork](https://github.com/Martchus/syncthingtray/blob/db00ba0bda2d31b6bb568d7a229ba695976d8680/syncthingmodel/syncthingicons.cpp). This is an independent companion app.
