# Release guide

[macOS downloads](https://github.com/kslive/myness/releases/tag/v2.2.4) · [Android downloads](https://github.com/kslive/myness/releases/tag/android-v0.1.5)

## Android

Use the [Android build and verification steps](../android/README.md#build-locally). Increase both the version name and code. Use the same private signing key and a clean checkout. Never pass a private invitation to a distribution build. Inspect both the APK and the source tree for local data.

1. Test an in-place upgrade from the previous APK. Verify the app ID, release flags and signing certificate with Android build tools.
2. Stage a stable release from the exact source commit with a separate tag such as `android-v0.1.5`. Attach `Myness-Android-arm64.apk`. Keep that filename unchanged across releases.
3. Compare the uploaded SHA-256 digest and size with the tested build. Publish with `--latest=false` to preserve the Mac channel.
4. Fetch the release and APK without credentials. Verify the public digest again. Check the update on an older Android client and confirm the current version reports no upgrade.

## macOS

There are two independent application archives per Mac version. Build and verify both on Apple silicon. The default local build uses ad hoc signing and keeps the update channel disabled. Copying that build to another Mac can trigger Gatekeeper. Replacing it with a binary that has a different signature can also require the user to grant screen recording and Accessibility again.

The [2.2.4 release](https://github.com/kslive/myness/releases/tag/v2.2.4) follows the manual distribution path. Each ZIP has an adjacent `.sha256` file. For these ad-hoc builds, keep automatic updates disabled, run `cargo run --locked --example release -- self-test`, verify the extracted apps and publish the archives and checksums from the exact tag. State the signing status and platform requirements in the release notes. The self-test's temporary key is never used for distribution.

## Check access after an upgrade

Test the controller with local sharing enabled and the Bridge separately. Start from a working build, quit normally, then upgrade. Verify that working permissions stay on and a stale grant is requested once. Accessibility comes first because approving screen recording can relaunch the app. When both grants are missing, the second prompt waits for Accessibility or a 20-second timeout. Check that opting out of sharing during this interval cancels the second request. A relaunch should resume only an outstanding request. Recheck both the stream and input after granting access. Test a denied request, disabled local sharing, a second copy, an unchanged binary and a rollback as well.

An ad hoc build may require new local consent after replacement. The repair path does not relax signing, update verification or the user's ability to deny access.

## Optional signed macOS update channel

Use a Developer ID Application identity, a public GitHub releases repository and an offline Ed25519 signing seed. Keep the seed separate from code signing credentials and the repository. Create it once in a private directory on the signing machine. The tool refuses to overwrite a file and prints only the **public** verifier.

```sh
install -d -m 700 "$HOME/.myness-signing"
cargo run --locked --example release -- keygen "$HOME/.myness-signing/release.key"
```

Set `MYNESS_OTA_REPO` to the GitHub owner and repository in `owner/repository` form. Set `MYNESS_OTA_VERIFIER` to the base64 public key printed by the tool. Set `MYNESS_CODESIGN_IDENTITY` to the matching Developer ID Application identity in the local Keychain. Supply them through the build environment. The first two values are compiled into the apps. Do not set private signing material in these variables.

## Build and validate

1. Bump the stable semantic version in Cargo.toml, update Cargo.lock and review the diff. The two apps must use compatible protocol versions. A protocol change needs a separate migration path.
2. Run the tests and packaging commands below. The packager verifies the bundles and the designated requirement. It fails on an incomplete channel configuration.
3. For this automatic update channel, submit both signed archives for Apple notarization using your own credentials. Staple the accepted tickets to the app bundles. Recreate both archives with `ditto -c -k --norsrc --keepParent` after stapling. Validate each stapled bundle on a separate Mac. Keep the archive filenames exactly as generated.
4. Sign the final archives and run independent verification. Altering the ZIP after this step invalidates its manifest.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --lib --bins --all-features
cargo run --locked --example package
```

After notarization and final packaging run

```sh
cargo run --locked --example release -- sign "$HOME/.myness-signing/release.key"
cargo run --locked --example release -- verify
```

Publish the following four assets together on a stable release tagged `v<version>` in the configured repository after approval. Keep corresponding sources and notices available with the release. The tool does not upload anything.

| Controller | Host |
| --- | --- |
| Myness-mac-arm64.zip | Myness-Bridge-mac-arm64.zip |
| Myness-mac-arm64.json | Myness-Bridge-mac-arm64.json |

## Delivery and rollback

Both apps check for the latest signed metadata periodically or on request. The archive URL is constructed from the configured repository and the authenticated version. The updater verifies Ed25519, role, protocol, increasing version, length and SHA-256. It stages the result in that app's private Updates folder. A helper waits for the running process to quit, verifies the files again and swaps bundles atomically on the same volume. The existing macOS signing requirement must accept the replacement.

An explicit restart also performs a startup health check with a 22-second deadline. If that check fails, the helper restores the previous bundle. A normal quit without restart verifies the installation and saves a backup. It cannot test the next launch. Keep a recoverable working build and test both paths on non-production Macs before publishing. Release signing credentials and the GitHub channel are operator-managed.

## Offline rehearsal

```sh
cargo run --locked --example package
cargo run --locked --example release -- self-test
```

The rehearsal signs both archive descriptors in memory, extracts and verifies both bundles, rejects a role mismatch and a modified manifest, and discards the temporary key. It works with local builds. It does not exercise a live update server, notarization or an installed Developer ID upgrade.
