<div align="center">

**English** · [Русский](README.ru.md)

<img src="android/app/src/main/res/drawable-nodpi/myness.png" alt="" width="88" />

# Myness

**Your Mac apps on an Android tablet, phone or another Mac.**

Open one window, check a simulator or use the entire desktop over your local network.<br>
Apps keep running on the original Mac. No account or streaming relay required.

[**Android APK**](https://github.com/kslive/myness/releases/download/android-v0.1.5/Myness-Android-arm64.apk) · [**macOS client**](https://github.com/kslive/myness/releases/download/v2.2.4/Myness-mac-arm64.zip) · [**Mac Bridge**](https://github.com/kslive/myness/releases/download/v2.2.4/Myness-Bridge-mac-arm64.zip)

</div>

![Myness on an Android tablet showing a sample Mac, its running apps and three simulator windows](docs/android-tablet.webp)

## What to install

| Device | Download | Requirements |
| --- | --- | --- |
| The Mac you want to control | [Myness Bridge 2.2.4](https://github.com/kslive/myness/releases/download/v2.2.4/Myness-Bridge-mac-arm64.zip) · [SHA-256](https://github.com/kslive/myness/releases/download/v2.2.4/Myness-Bridge-mac-arm64.zip.sha256) | Apple silicon, macOS 14.2+ |
| Android tablet or phone | [Myness 0.1.5 APK](https://github.com/kslive/myness/releases/download/android-v0.1.5/Myness-Android-arm64.apk) · [Release notes](https://github.com/kslive/myness/releases/tag/android-v0.1.5) | ARM64, Android 9+ |
| Another Mac at your desk | [Myness 2.2.4](https://github.com/kslive/myness/releases/download/v2.2.4/Myness-mac-arm64.zip) · [SHA-256](https://github.com/kslive/myness/releases/download/v2.2.4/Myness-mac-arm64.zip.sha256) | Apple silicon, macOS 14.2+ |

**One Mac and a tablet?** Install Bridge on the Mac and the APK on the tablet. For Mac-to-Mac access, use Bridge on the remote Mac and Myness on the other one. Both roles can run on the same Mac.

Unzip the Mac app into **Applications**. The Mac downloads are ad-hoc signed, without Apple notarization. Compare the ZIP with its SHA-256 file before opening it. If macOS blocks launch, see [Apple’s guide](https://support.apple.com/en-us/102445). These builds use manual updates. [Mac release notes](https://github.com/kslive/myness/releases/tag/v2.2.4)

## Android

1. Open **Myness Bridge** on the Mac. Allow local network access, screen recording and Accessibility. Connect both devices to the same private network.
2. Install the APK and open Myness. Allow **Nearby devices** when prompted. Nearby Macs appear automatically. The Android interface currently uses Russian.
3. Choose **Pair New Mac** from the Bridge menu, then select that Mac on Android within three minutes. Compare the code on both screens and confirm if it matches. The pairing is saved.
4. Tap an app, a simulator or **Рабочий стол** (desktop). Use the window selector for up to three live views side by side.

| On a desktop or app window | Gesture |
| --- | --- |
| Click or right-click | Tap with one or two fingers |
| Scroll or drag | Swipe to scroll. Hold briefly, then drag to move or select |
| Zoom or pan | Pinch to zoom. Move two fingers to pan the zoomed view |
| Switch spaces | Swipe with three fingers in desktop view |

A mouse, trackpad or keyboard also works. Tap the signal indicator for live frame rate and latency. Static windows may send few or no frames.

**Updates** · Myness checks GitHub when opened, at most once a day. Use **Настройки → Обновления → Проверить** for an immediate check. Approve the installation in Android. Updating in place preserves paired Macs. Uninstalling clears the device identity.

[Android setup, troubleshooting and builds](android/README.md) · [Security and privacy](SECURITY.md) · [Testing](docs/testing.md) · [Release guide](docs/releases.md) · [Optional Orca panel](https://github.com/kslive/orca-myness)

## Mac to Mac

![Myness app library with three sample Macs](docs/myness-en.webp)

Use Apple silicon Macs on the same private IPv4 network. The app targets macOS 14.2 or newer. The standalone capture diagnostic needs 14.4 or newer. Tested on macOS 26 with Apple silicon.

1. Put **Myness Bridge.app** in Applications on each Mac you want to control. Open it in the signed-in desktop session. On first launch, allow local network access, screen and system audio recording, and Accessibility when macOS asks. Bridge offers a menu bar item and registers for login. You can turn login launch off in its settings.
2. Open **Myness.app** on the Mac at your desk. Allow local network access. Nearby Macs appear under **Macs and Access**. No account, host address or SSH configuration is needed.
3. Select a Mac and compare the pairing code on both screens. Confirm only when the codes match. For an existing installation, use **Pair New Mac** from the Bridge menu to open a three-minute pairing window. A successful pairing survives address changes.
4. Choose a Mac, then an app. If several windows are open, pick the one you need. **Screens** is the separate desktop view. Opening an individual window does not start a desktop video stream.

If the Mac is missing, check that both devices are on the same subnet, local network access is allowed and the router permits multicast and traffic between clients. A locked session or a system prompt may require action on the remote Mac. An app with no normal macOS window may open without producing a stream.

Local builds can lose permissions when the signature changes. On upgrade, Myness and Bridge check the grants that worked previously. If macOS still shows a stale entry, the installed app can clear it and ask again. Approve the request in **System Settings → Privacy & Security** on the affected Mac. For an older build without an access record, remove just the stale entry, add the current app from Applications and reopen it. Pairings are preserved.

## Mac controls

| Gesture | Result |
| --- | --- |
| ⌘1 through ⌘9 | Select a paired Mac in the library |
| ⌘K, then Return | Search and open the first matching app |
| ⌘0 | Return to the library |
| ⌘[ or Escape | Go back from a settings page |
| Close a viewer | Disconnect this local window and leave the remote app running |
| **⏻** on a running app, right-click → **Quit App**, or viewer **…** → **Quit App** | Immediately request an ordinary quit of the app and all its windows on the selected Mac |
| Viewer **…** | Raise or reopen a window, switch windows, show the desktop, or close just one remote window with Bridge 2.1 or later |
| ⌘C or ⌘V in a viewer | Transfer selected text or an image on demand |
| Drop one file on a viewer | Send it to the paired Mac |
| Settings → Language | Follow macOS, use English, or use Russian |

**Quit App** sends a single request. Save and Cancel decisions stay with the remote app. Myness never forces a quit or opens an app to quit it. Bridge 2.1.2 can also quit a running app with no windows. If the app has multiple instances, select a window of the one you want. Finder and session services are excluded. Bridge 2.1.0 uses an existing window to identify the process. Bridge 2.0.1 needs a visible window and sends one ⌘Q to the verified process.

When you open **Simulator**, Bridge brings the running app forward and waits for Stage Manager to settle. Select a device from the refreshed menu if several windows are visible. Hidden helper windows stay out of the list. Myness leaves the booted devices intact when you close a local viewer.

Change the Bridge language independently in its menu bar menu. Device labels, filenames and application titles keep their original spelling. Library history and quality preferences are per device. **Auto** adjusts quality using measured latency. **Sync Window Size** asks the remote app to follow the local window. Some apps enforce a minimum size or aspect ratio. Toggle audio on each viewer separately. Window audio covers the application process, including its other windows. Desktop audio may include other applications.

![Three sample desktops in the Screens tab](docs/screens-en.webp)

_The two Mac screenshots use the built-in preview. The Android screenshot shows the tablet app connected to a test Bridge with sample data._

## Open a running build in Orca

The [Myness panel for Orca](https://github.com/kslive/orca-myness) is optional. Run the full Myness app on the Mac that serves your Orca workspace. The phone or tablet controls a single stream at a time. Desktop Myness can still open separate windows.

1. Pair the source Mac in Myness. To use the controller itself, turn on **Settings → This Mac in Orca** and grant macOS recording and Accessibility permissions when prompted. It starts a local socket inside the app. No second Bridge is needed on that Mac.
2. Install the panel and select the Mac where the build is running. Open iOS Simulator windows appear automatically. Select a tile to try the build. Closing the panel leaves the device running.
3. For projects run by an agent, use the [handoff instructions](https://github.com/kslive/orca-myness/tree/main/skills/myness) on the build Mac. Only active windows are listed.

The direct Bridge connection stays on your LAN. Orca may also allow a paired mobile client to reach the controller via a relay. Review your Orca connection and [access settings](SECURITY.md) before sharing.

### Android Emulator

Use Myness 2.2.4 or later on the controller and the same version of Bridge on a remote build Mac. Pick an already running standalone Android Emulator window on the selected Mac. Selecting a tile can bring that exact window forward from Stage Manager. If the device restarted, select its new tile. An old session cannot move to another device. Myness does not scan virtual device folders or start an emulator.

## Build from source

For the Android client, see [Android build instructions](android/README.md#build-locally). For the macOS client and Bridge, follow the steps below.

Install the Apple command line tools and a current stable Rust toolchain for Apple silicon. The reference build used Rust 1.100.1. From this directory run

```sh
cargo test --locked --all-features --all-targets
cargo run --locked --example package
```

The packager builds both release executables, embeds the English and Russian usage strings, signs the bundles locally, verifies them and creates two ZIP archives under `dist/`. The standalone pair is ready to use on the build Mac. Ad hoc signatures are for local testing. macOS can require renewed permission after rebuilding, and another Mac can reject an unnotarized download. Keep a working copy until the replacement passes the access checks. See [the release guide](docs/releases.md) for distribution.

## How it works

The Mac apps use Rust with native AppKit, QuartzCore, ScreenCaptureKit, VideoToolbox, CoreAudio and Accessibility bindings. A Bonjour advertisement identifies a nearby service. A Noise XX handshake establishes an encrypted connection and authenticates the peer against a pinned key after pairing. Bridge captures a selected window with its own ScreenCaptureKit filter. The hardware video path targets up to 60 frames per second, depending on activity and available resources. Idle windows can produce few or no new frames. No relay server, browser, shell, or third-party streaming client is required.

The controller can reconnect to the original app, process and window after interruption. A replacement window requires your selection. Closing a remote document can present a save dialog. Myness never confirms it for you.

## License and credits

The original Myness code is licensed under [GPL-3.0-or-later](LICENSE). The single-window and input work draws on [OpenUU](https://github.com/onekb/OpenUU/tree/071426bf692d856df6d3a58b9c14827086526403) by onekb. Its [MIT notice](third-party/OpenUU-LICENSE.txt) and the [Rust dependency notices](third-party/NOTICES.txt) are included in both bundles. Apple frameworks are linked from the operating system. See also the [Android dependency notices](third-party/ANDROID-NOTICES.txt).
