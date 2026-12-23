# Syncthing Tray

A lightweight, native Windows system tray app for [Syncthing](https://syncthing.net/), written in Rust.

![Screenshot](assets/screenshot.png)

## Features

- Sync progress, transfer speeds and connected devices
- Quick access to the Web UI and synced folders
- Start, stop and restart Syncthing
- Pause or resume all devices, rescan all folders
- Optional startup at sign-in
- Light and dark theme

| Icon | Status |
| :---: | --- |
| <img src="assets/logo.svg" width="24" height="24" alt="Blue"> | Up to date or scanning |
| <img src="assets/syncing.svg" width="24" height="24" alt="Blue with arrows"> | Syncing |
| <img src="assets/paused.svg" width="24" height="24" alt="Blue with pause"> | Paused |
| <img src="assets/stopped.svg" width="24" height="24" alt="Gray"> | Stopped or connecting |
| <img src="assets/error.svg" width="24" height="24" alt="Red"> | Error |

## Install

Download from [Releases](https://github.com/atouam/syncthing-tray-rs/releases/latest):

- `syncthing-tray-setup.exe`: installer, downloads Syncthing if you don't have it. No admin rights needed.
- `syncthing-tray.exe`: no installation, requires Syncthing.

## Build

```sh
cargo build --release
```

## License

[MIT](LICENSE). The logo and icons are based on the [Syncthing](https://github.com/syncthing/syncthing) logo (MPL 2.0). Not affiliated with the Syncthing project.
