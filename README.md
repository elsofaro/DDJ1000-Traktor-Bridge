# DDJ-1000 Bridge for Traktor — 1.1

## Download & install

1. Download **[DDJ-1000 Bridge.zip](https://github.com/elsofaro/DDJ1000-Traktor-Bridge/raw/refs/heads/main/DDJ-1000%20Bridge.zip)** and unzip it. ([File page](https://github.com/elsofaro/DDJ1000-Traktor-Bridge/blob/main/DDJ-1000%20Bridge.zip), if you prefer the GitHub download button.) Open `DDJ-1000 Bridge.app`.
2. Download the TSI for your version of Traktor:
   - **[Traktor Pro 3 — DDJ1000-Traktor3-1.1.tsi](https://github.com/elsofaro/DDJ1000-Traktor-Bridge/blob/main/mappings/Traktor%203%20Pro/DDJ1000-Traktor3-1.1.tsi)**
   - **[Traktor Pro 4 — DDJ1000-Traktor4-1.1.tsi](https://github.com/elsofaro/DDJ1000-Traktor-Bridge/blob/main/mappings/Traktor%204%20Pro/DDJ1000-Traktor4-1.1.tsi)**
   
   On the TSI page, click **Download raw file** to save it.
3. In the Bridge app, select Traktor 3 or 4, install QML if needed and start the bridge. Import the matching TSI in Traktor. Follow the illustrated setup instructions below (including the D2 activation and audio routing).

**No Rust, Xcode, Python or FFmpeg installation is required to run the ready-made app.**

An unofficial macOS integration for the Pioneer DJ DDJ-1000 (not DDJ-1000SRT), built with a standalone Rust core and native SwiftUI interface. No Python, FFmpeg or additional runtime packages.

## Supported and tested
- Traktor Pro 3.11.1 and Traktor Pro 4.5.0 (build 7).
- macOS universal app: Apple Silicon (macOS 11+) and Intel (macOS 13+). Both architecture self-tests passed on Apple Silicon, Intel via Rosetta; real Intel hardware has not been tested.
- Confirmed on the physical DDJ-1000: four-deck metadata and waveform, live loading, BPM/tempo, time, key, cue/grid, pad feedback, Track End warning and mappings. Traktor 4 basic controls and GUI verified by the operator. Variable multi-marker grids use saved segment BPMs; unsaved complex grid changes and other versions are not certified.

## Quick start
1. Keep the unpacked folder together: `DDJ-1000 Bridge.app`, `Traktor 3 Pro/` and `Traktor 4 Pro/`.
2. Connect DDJ-1000 over USB and install the official audio driver if needed. Stop any previous bridge instance.
3. Launch the app by double-clicking. Pick the version you use. Click **Check QML**. If required, close Traktor, click **Install QML**, and authorize the one-time file update with the standard macOS dialog. Original QML is backed up.
4. Click **Start Bridge**, then **Open Traktor**. In Preferences → Controller Manager select Add → Pre-mapped → Traktor Kontrol → D2. The D2 is a virtual activation entry; no physical D2 or MIDI ports are needed. Do not duplicate an existing D2. Keep any unrelated controllers.
5. Import the version-specific TSI. Assign both DDJ-1000 Native V1.1 and DDJ-1000 Beat FX V1.1 to DDJ-1000 In-Port and Out-Port. Disable conflicting old DDJ mappings.
6. Audio Setup: DDJ-1000. Output Routing: Internal; Master L/R on Out 0/1 (device channels 1/2), Monitor L/R on Out 2/3 (channels 3/4); Mono off. Output Record unconnected for standard internal recording. Configure four FX Units and mixer FX slots according to the version-specific guide.
7. Confirm QML installed, DDJ connected and live deck data received in the app, then load tracks and test. Stop Bridge before closing it. No terminal needed.

## Features
- All four decks, waveform and beat grid, cover art, tempo/key/time, hot cue markers, loop and end warning.
- Hot Cue, Pad FX, Beat Jump, Beat Loop, Key Shift, Search, Vinyl Mode and Slip/Reverse, Memory + jog grid adjustment and Memory + Browse zoom.
- Beat FX with the closest Traktor effects and native DDJ names on its screen. Exact sound is not identical to Pioneer hardware.
- Separate TSI for Traktor 3 and 4 (FX order differs).

## Build from source
Install Xcode Command Line Tools and Rust with both targets:
```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
./build-macos.sh
```
The build produces `dist/DDJ-1000 Bridge.app`; the app embeds the Rust executable and custom QML patch. Build uses Cargo.lock. Runtime uses no third-party command-line media tools. The repeatable build uses an ad-hoc signature, not Developer ID notarization. Users of downloaded unsigned builds may need to approve opening them via macOS's normal security UI. No system protections should be disabled.

The bridge listens only on 127.0.0.1:18765; TP3 uses /bpm, TP4 /bpm4. No telemetry or remote service. Local collection/cache files are read, not modified. QML install modifies only the selected app's D2.qml after verification and backup.

See THIRD_PARTY_NOTICES.md. This is not an official AlphaTheta or Native Instruments product. The illustrated guides use original photographs of the project owner’s controller, with permission. No vendor application files or music library data are included. Project source code is licensed under [GNU GPL v3.0](LICENSE). Third-party dependencies retain their own licenses (see THIRD_PARTY_NOTICES.md).

## Illustrated user guides

- Traktor Pro 3: [English PDF](docs/Traktor%203%20Pro/DDJ1000-Traktor3-User-Guide-1.1-EN.pdf) · [Русский PDF](docs/Traktor%203%20Pro/DDJ1000-Traktor3-User-Guide-1.1-RU.pdf)
- Traktor Pro 4: [English PDF](docs/Traktor%204%20Pro/DDJ1000-Traktor4-User-Guide-1.1-EN.pdf) · [Русский PDF](docs/Traktor%204%20Pro/DDJ1000-Traktor4-User-Guide-1.1-RU.pdf)

PDF editions are available above. The app download is separate from the version-specific TSI mappings.

## Frequently asked questions / Частые вопросы

**Can I use a Pioneer DDJ-1000 with Traktor Pro 4 or Traktor Pro 3 and make the jog wheel displays work?** Yes. This free, unofficial macOS bridge supplies the jog display with waveform, beatgrid, BPM, playback position, remaining time, key and hot cue information, while the separate TSI handles MIDI mapping. It supports the DDJ-1000, not the DDJ-1000SRT. Tested versions are Traktor Pro 3.11.1 and Pro 4.5.0.

**Do I need Bome MIDI Translator, Python, FFmpeg or Rust to use the ready-made app?** No. Download the ZIP and the appropriate TSI; the GUI includes the bridge. Install its QML once and activate the virtual Traktor Kontrol D2 entry.

**Как подключить Pioneer DDJ-1000 к Traktor Pro 3 или 4, чтобы работали дисплеи на джогах и waveform?** Скачайте приложение для macOS и TSI для нужной версии. Запустите мост, установите QML, добавьте виртуальное устройство Traktor Kontrol D2 и подключите MIDI-порты DDJ-1000 в Controller Manager. Подробные инструкции на русском и английском доступны выше. Физический D2 не требуется.

## Support the project

If this project is useful to you, you can support its development on Boosty. Donations are entirely optional.

<a href="https://boosty.to/elsofaro"><img src="docs/boosty-logo.svg" alt="Support the project on Boosty" width="162"></a>

[boosty.to/elsofaro](https://boosty.to/elsofaro)
