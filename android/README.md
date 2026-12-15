# Myness for Android

Standalone Android client for the Mac Myness Bridge protocol. The client uses Kotlin, Compose, MediaCodec and a Rust library built from the same wire format, keys and encrypted session code as the Mac client. No Orca installation or account is required.

[Download APK](https://github.com/kslive/myness/releases/download/android-v0.1.5/Myness-Android-arm64.apk) · [Get Myness Bridge](https://github.com/kslive/myness/releases/download/v2.2.4/Myness-Bridge-mac-arm64.zip) · [Dependency notices](../third-party/ANDROID-NOTICES.txt)

## Try it

1. Install the ARM64 APK on Android 9 or later. Accept the Nearby devices prompt on Android 17. If you declined it, use the permission screen to open system settings, then return to Myness.
2. On each Mac, run Myness Bridge and grant screen recording and Accessibility permissions if requested. Connect the tablet and the Mac to the same local network. A Mac running only the viewer is not automatically a host.
3. Choose **Pair New Mac** («Подключить новый Mac») in the Bridge menu. For the next three minutes select that Mac on Android. Compare the code on the two screens and confirm only if they match. Repeat per Mac.
4. Choose the desktop, a window or a simulator. Add a second or third pane with the window selector. Use the toolbar for touch input, zoom, keyboard, clipboard, audio and file transfer. Clipboard and file transfer require explicit actions.

Discovery uses `_myness._tcp` over Wi-Fi or Ethernet and filters addresses to directly attached private IPv4 networks. If Android discovery stalls, Myness can ask for the same Bonjour service directly, respecting the local-network permission. Guest-network isolation and some VPNs can prevent communication. A manual hint has the form `<20 hex service ID>-<model>@<IPv4>:<port>`. In «По адресу», paste one hint per line. The first part is the Bonjour instance name and the port is the advertised SRV port. Each address is checked against the local network. A hint grants no access. Myness verifies the service ID and pins the full key on pairing. The last paired endpoint can be reused on the same subnet. Forgetting the Mac removes the hint.

### Input and video

On the Mac desktop and in regular windows, tap to click, use a two-finger tap or a stationary long press for a secondary click, and swipe to scroll. Hold briefly and drag to select text or move objects. A quick second tap followed by a drag also works. Pinch to zoom and pan a zoomed image with two fingers. On the full desktop, a three-finger swipe sends the corresponding macOS Control-arrow shortcut. macOS shortcut settings apply. Simulators keep their direct single-contact input. iOS Simulator can use the two-contact modifier sequence. Hardware touchpads and mice support absolute hover, primary/secondary/middle buttons, drag, scroll on both axes and pinch when Android supplies those events. Gestures reserved by the OS may never reach the app.

The decoder uses asynchronous MediaCodec callbacks and low-latency mode when supported. A separate EGL thread submits frames to a SurfaceView so a busy Compose UI does not hold up video. If decoded frames arrive together, the viewer keeps the newest one while continuing to decode dependent frames. On Android 10 and later the foreground viewer requests low-latency Wi-Fi for the life of each open stream. This can increase power consumption while viewing.

Tap the signal indicator to check the incoming frame rate, output buffer rate, Android processing time, decoder type and network round-trip time. Processing time runs from receipt of a compressed video packet to submission of the image for display. It excludes Mac capture, network transit and panel refresh. The OS may compose fewer buffers than the viewer submits. Unchanged desktops can have low or zero incoming fps. Auto quality takes sustained processing delays or frame loss into account during motion and avoids reacting to a single slow sample. Manual modes keep their selected profile.

During resolution changes the viewer retains the previous image and maps the same scene centre into the new size. An EGL stage tests a tiny downsample of the decoded frame on the video thread. It holds a fully black transition for up to 85 ms so a single blank frame is skipped while a genuinely black scene still appears. If the graphics driver does not support that path the client can fall back to direct MediaCodec rendering.

### Private device provisioning

The ordinary release has no preset keys or invitations. For a personally managed tablet the local helper in `enroll/` can deliver a short-lived single-use invitation in a separately built private APK. The enrolment endpoint accepts one device key, verifies the expected host set and waits for authorization on the managed Macs. This does not disable Bridge authentication or let every device on the network control a Mac. Never publish or reuse an invitation build. Upgrade the installed app in place with a regular APK signed by the same key. Removing the app or clearing its storage removes the tablet's identity.

## Build locally

Requires JDK 17, Android SDK platform 37.0, build tools 36.0.0, Android NDK 27.1.12297006, Cargo and Rust target `aarch64-linux-android`. Set `ANDROID_HOME` if needed.

```sh
cd android
rustup target add aarch64-linux-android
./gradlew :app:testDebugUnitTest :app:assembleDebug
./build-local.sh
```

Debug builds use `io.kslive.myness.debug`. The signed non-debuggable APK is `build/Myness-Android-arm64.apk` (`io.kslive.myness`). Back up the local key and its password from `$XDG_DATA_HOME/myness-android/signing` (defaults to `~/.local/share/myness-android/signing`) privately. Do not commit credentials. To use an existing key with alias `myness`, set `MYNESS_SIGNING_FILE` and `MYNESS_SIGNING_PASSWORD` in the environment.

### Testing

The macOS-only `fixture` hosts synthetic streams on loopback. The Android instrumentation suite requires explicit fixture arguments and two isolated emulators for discovery. The tests exercise pairing, video playback, resuming after backgrounding, input, sound and file transfer. The app does not ship the test bridge.

For motion tests use an isolated Android emulator and the loopback fixture. Pass the ephemeral service ID and port printed by the fixture to the Android instrumentation runner as the `fixture` and `port` arguments. The individual GestureTest cases cover the following scenarios.

- `pointer` and `multi` exercise touch, hardware pointer input, zoom, simultaneous streams and foreground recovery.
- `video` uses `QA_VARY=1 QA_FLASH=1` to alternate formats, inject isolated black frames and hold a real black scene for two seconds.
- `motion` and `sustainedMotion` use `QA_RATE=1 QA_LARGE=1` for moving 2048 × 1280 video at 60 fps. Compare with the video layer in Android SurfaceFlinger TimeStats.
- `tapResponse` also needs `QA_FEEDBACK=1`. It times 24 synthetic taps through the encrypted connection until the corresponding marker changes in an emulator screenshot. This includes readback overhead. Screenshots are recycled in memory.

### Updates

The release build checks the public GitHub releases for `kslive/myness` at most once per day on foreground, with a manual check and an opt-out in settings. Only an Android tag such as `android-v0.1.5` and an asset named `Myness-Android-arm64.apk` are eligible. The update client never uses a vault token, a Bridge identity or private release links.

For a future update, increment both the build number and the three-part version. Keep the same signing key. Build locally and test the upgrade before publishing. Use a separate Android tag and mark the Android release as **not latest** (`--latest=false`) to leave the desktop release channel alone. The local build script only builds and verifies the APK. It never uploads anything.

Before handing the APK to Android, the client validates the release version, GitHub asset URL, size, SHA-256 digest, application ID, non-debuggable flag, signing certificate and increasing version code. The user must approve installation in Android. A sideloaded app may also need permission to install an update from this source. With no public Android release, use a newer APK signed by the same key to update in place.
