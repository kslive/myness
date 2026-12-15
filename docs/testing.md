# Testing Myness

See [Android tests](../android/README.md#testing) for the emulator, fixture, input and video checks. The commands below target the macOS apps.

Build on an Apple silicon Mac with an active graphical login, the macOS SDK and stable Rust. Run commands from the directory containing Cargo.lock. Keep the display awake for capture measurements. A headless or locked session can stop frame delivery.

## Checks without a second Mac

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
cargo run --locked --example pasteboard
cargo run --locked --release --example codec -- 1920 1200 180
cargo run --locked --release --features qa --bin client -- --exercise-ui
```

The `encrypted_file_session` test runs a real Bridge and client session over loopback with temporary keys and an isolated home directory. It verifies an empty file, a multi-packet file under the same name, byte-for-byte contents and cleanup after an interrupted transfer.

The pasteboard check uses a private, uniquely named board. The codec exercise generates frames locally and reports encoding and decoding separately from network performance. The AppKit exercise uses sample data. It checks navigation, search, warm switches, localizations and intermediate animation frames. The optional `qa` feature is excluded from distribution builds.

## Packaged apps and capture

```sh
cargo run --locked --example package
cargo run --locked --example release -- self-test
bridge="dist/Myness Bridge.app/Contents/MacOS/MynessBridge"
"$bridge" --permissions-status
"$bridge" --probe-window
```

The release self-test checks both packaged roles and exercises signed metadata with a temporary key. It does not publish an update or replace an installation. The permissions command only reads the state of its own process. macOS can attribute a Terminal or SSH invocation to the caller. For the installed GUI process, confirm capture and input using the authenticated check below, then test a frame and an input event.

The window probe needs macOS 14.4 or newer. It attaches a black toolbar outside its own bright synthetic window and uses the Android capture configuration. It changes aspect ratio, checks all four edges for toolbar inclusion or padding, encodes the corrected surfaces and counts decoded frames. It does not capture another app. Look for zero blank edges. The screen refresh rate and system load affect the sample count.

## Paired sessions

Use dedicated test machines or an idle session. The tests below can bring the fixture forward, resize it and briefly change focus. They require a paired client and a running, authorized Bridge on each selected Mac. Pair them through the app first. Keep other remote-control software idle.

1. On each test host, run `cargo run --locked --example package -- --fixture-only`. Move the generated **dist/Myness QA Window.app** to the Applications folder in your home directory. The packager refuses to overwrite an existing fixture. The app displays generated artwork and counts presses, keys and scrolls. It exits after 90 seconds.
2. On the controller, run `cargo run --locked --example check` to check the saved pairings. No new pairing is approved by these tests.
3. Pick one to three paired device numbers. Use `1` for the first Mac or `123` to exercise three at once. Check that the output includes **every** requested device.

```sh
cargo run --locked --release --features qa --bin client -- --exercise-fixtures 123
cargo run --locked --release --features qa --bin client -- --exercise-fixtures 123 --quit
cargo run --locked --release --features qa --bin client -- --exercise-fixtures 123 --quit-isolated
cargo run --locked --example quit_test -- 123
cargo run --locked --release --features qa --bin client -- --exercise-fixtures 123 --cycle
cargo run --locked --release --features qa --bin client -- --exercise-fixtures 123 --reopen
cargo run --locked --example roundtrip -- 123 --launch --audio --lifecycle
```

The client exercise keeps local test windows invisible. It switches languages with video playing, performs 91 AppKit frame changes, checks both final sizes, drops one TCP connection and simulates sleep and wake notifications. It verifies the original window identities after reconnection. These are controlled events. Also test real sleep, screen locking, dragging, Stage Manager and network changes with the release app before shipping.

The `--quit` exercise uses the dedicated fixture only. It tests the library and viewer actions, duplicate suppression, viewer hit regions, verified termination and cleanup. The `--quit-isolated` variant closes one copy at a time and requires viewers on the other Macs to stay live. The app can ask to save or decline to quit. Myness must preserve its decision without resending the request.

The `quit_test` example tries a stale window ID and checks that the original fixture is intact before requesting an ordinary quit. It verifies the result independently. Bridge 2.0.1 uses targeted ⌘Q and Bridge 2.1 or later uses the native request. To exercise special cases, start only the fixture on the test host with one of the flags below, then immediately run the corresponding command on the controller. Replace `1` with that host’s paired index.

| Host command | Controller command | Expected outcome |
| --- | --- | --- |
| `open -g "$HOME/Applications/Myness QA Window.app" --args --decline-once` | `cargo run --locked --example quit_test -- 1 --expect-decline` | The app refuses once. Its original window stays open. Repeat the test without the controller flag to quit it. |
| `open -g "$HOME/Applications/Myness QA Window.app" --args --windowless` | `cargo run --locked --example quit_test -- 1 --windowless` | With Bridge 2.1.2 the fixture exits without a reopen event and stays gone. Older versions leave the windowless app running. |
| `open -g "$HOME/Applications/Myness QA Window.app" --args --hidden` | `cargo run --locked --example quit_test -- 1 --hidden` | With Bridge 2.1 or later the hidden process quits. With 2.0.1 the app stays hidden and receives no shortcut or launch event. |

The `--cycle` exercise opens and closes 12 groups in one process. It checks weak references to the stream objects and the actual AppKit windows, then measures idle memory again. Allow the fixture to quit between tests if it is close to its 90-second limit.

The `--reopen` exercise waits for each test app to exit on its 90-second timer. It reopens each app through its original local viewer and checks that every process ID changed. It then closes the viewers while further launch replies are pending and verifies that the local windows stay closed. This exercise also works with Bridge 2.0.1. Allow up to 155 seconds. Let the test apps exit before running the next check.

The round trip is restricted to the test bundle and window title. It checks video and input delivery, resizes the fixture and reports audio packets. A silent fixture does not establish that playback sounds correct. The optional lifecycle check requires Bridge 2.1 or later. It closes the test window, reopens it, checks rejection of an obsolete window ID and quits the fixture. Remove the test app from each host when done.

## Reading performance measurements

Record the build, machine class, number of active sessions, resolution, quality and sample duration. CPU is process time divided by wall time, so 100% is one core. RSS includes shared mappings. Physical footprint is a separate measurement. Peak RSS is cumulative for that process. Compare repeat runs after warm-up. Decoded frame rate is not display rate, network round-trip time or input-to-photon latency.

## Active Android windows

1. Open a standalone SDK emulator on a test Mac and keep Stage Manager enabled. Verify one tile per running device under the selected Mac. Exclude the toolbar and settings windows.
2. Select a tile with the window in the strip. Verify the SDK path and owner checks with an unbundled Qt process. Run the H.264 and JPEG paths, then hide the window and use the panel to bring it back. Wait for a decoded frame of the selected window.
3. Switch between devices, close one and reuse its title on a new window. An old selector must fail without selecting a sibling or sending input.
4. In a disposable test screen, tap targets near all four corners and the center. Locate the targets in the decoded video. With the emulator toolbar attached, the center of the phone must stay at the horizontal midpoint of the video. Check coordinates in the receiving app at fit and zoom, with a pointer hover during a tap and while switching input between the trackpad and touch.
5. Turn off local control before choosing a hidden window. Check that the panel reports missing permissions. Confirm a denied screen recording grant also fails safely.

## Manual acceptance

- Switch between two Macs with the same app open. Verify the selected window, input destination and file recipient in each session.
- Use disposable content to check explicit copy and paste, a small file in each direction and refusal of a file offer. Keep the clipboard free of secrets during the test.
- With Stage Manager enabled, send a group of Simulator devices to the strip and open Simulator from the library. Verify one menu entry per visible device after activation. Open different devices and verify the chosen window in each viewer.
- Place Finder behind System Settings and click its sidebar and search field in a viewer. The visible app must receive clicks when a background window shares the same rectangle. Avoid editing real settings.
- Open a second document and a save dialog. Confirm the selected window receives input and a covered control does not receive clicks intended for a dialog.
- Toggle app audio on one window and confirm other apps remain silent. Test the dedicated screen mode separately.
- Close a local viewer with Command-W. Confirm the remote app remains open. Use the remote close action on a disposable document and check the save prompt.
- Test English, Russian, the system language and Reduce Motion. Quit and reopen to check saved settings.
- Verify that no personal information, pairing keys, private signing keys, application profiles, host addresses or test recordings are included in a release.
