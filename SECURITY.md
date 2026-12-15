# Security and privacy

## Trust model

A paired Android device or Mac is a remote operator. It can view screens, list and launch applications, request a window or process close, send input, interact with the clipboard and transfer files through Bridge. A capture filter scopes an individual video stream. The pairing grants broader access to the computer. Treat the controller as a trusted interactive desktop session. Only pair devices you own and trust.

Bridge uses ordinary macOS permissions in the signed-in user session. macOS controls permission decisions, locking and authorization dialogs. The Bridge menu can pause access and disconnect active sessions. Use its trusted computer list to revoke a pairing. Removing a Mac from the controller clears the local reference. To revoke access at the source, also remove the controller in Bridge. Shut down Bridge or disable login launch when remote access is no longer needed.

## Connection

- Bonjour advertises `_myness._tcp` with a device class and a stable, truncated fingerprint of the installation public key. Nearby observers can recognize a returning device. Bonjour is a discovery hint.
- Bridge binds to eligible local IPv4 interfaces on an ephemeral port. It checks the source subnet. Networks shared with untrusted clients still need normal firewall controls. No account service or internet relay is used.
- Each installation generates its own static key. Control, video, audio and file data use encrypted Noise XX connections with X25519, AES-GCM and SHA-256. A new pairing requires comparing the transcript code and accepting both prompts. Do not approve unrelated requests. Saved peers are checked against the full public key after the handshake. Reinstallations with different keys require fresh confirmation.
- Keep port forwarding off. A VPN, routed network, restricted client isolation or multicast filtering can prevent discovery. The project is intended for directly attached, trusted networks.

## Optional Orca access

The Orca panel runs a trusted worker on the controller. It asks the helper bundled with Myness to open a paired Mac, using the existing Myness identity and trust store. The panel receives display names, window titles, icons, frames and stream statistics. Treat every client allowed to use this Orca workspace as a potential operator. Remove lost clients in Orca. Revoking a remote Mac in Myness and revoking a mobile pairing in Orca are separate actions.

The default for **This Mac in Orca** is off. When enabled on an unlocked controller, Myness accepts local connections from its helper on a private Unix socket, checks the user and executable paths and restricts local operations. The path checks are not a sandbox against malicious software running under the same account. Disabling the switch ends local sharing. The local endpoint does not expose clipboard, file, audio or pairing commands. Screen access and input still depend on macOS permissions.

A paired phone can reach a workspace via the routes allowed by Orca, including a relay when configured. LAN discovery limits apply to the Bridge connection only. A mobile client on a different network may still receive video and send commands through Orca. Review the mobile connection mode separately when you require LAN-only access.

## Data on disk

On macOS, Myness and Bridge have separate folders under `~/Library/Application Support/`. Each has a private identity file and its own list of trusted public keys. The controller also keeps display names, quality settings, favorite and recent application identifiers, and language preferences. Do not publish, synchronize or include those directories in a bug report. The local user account is part of the trust boundary. Anyone with access to the private key can impersonate the installation.

The app does not record a screen history. A screen preview may stay in memory briefly after leaving its tab. Frame and audio decoding are local. Audio is off by default. Per-app audio can include sounds from other windows of the same process. Desktop audio may include the rest of the system.

Clipboard transfers follow explicit copy, cut and paste gestures. Bridge rejects declared transient and concealed pasteboard types. Some applications omit these tags. Avoid copying secrets during a remote session. Sending a file and accepting a file offer write to `~/Myness Files/`. Each transfer supports a single regular file up to 4 GiB. Keep downloaded files private and check them before opening. Clipboard text is limited to 1 MiB and PNG data to 6 MiB.

### Android

Myness encrypts its device identity with an AES-GCM wrapping key in Android Keystore. Paired public keys, labels and connection hints live in app-private storage. Android backup is disabled. Install updates over the existing app to preserve pairings. If a tablet is lost, revoke its access in Bridge on every paired Mac. Removing the app from a tablet does not revoke the key on a Mac.

Discovery is limited to the local network. The public APK contains no preconfigured machines or invitations. The optional local provisioning helper is for a privately managed device only. Treat an invitation as a secret until it expires. Never share an APK built with one.

### Permission recovery on macOS

When local sharing is enabled, the installed app keeps a private `access-v1.json` in its own Application Support folder. This file records the app role, version, executable digest and two permission states. It also tracks outstanding requests across a system relaunch. It contains no device titles, media or credentials.

The installed GUI checks its canonical location, verifies its bundle and rechecks access before using the system permission reset tool. Recovery is scoped to a previously working service and the bundle identifier for this role. A healthy grant, a fresh install and a downgrade skip recovery. Only a user at the Mac can approve the new system request. Neither peer commands nor the panel can invoke this reset.

The local streaming helper can ask AppKit to show a selected Android window when control is available. The host resolves the panel's opaque selector, checks its SDK process, PID and exact window, and uses single-window capture. A missing target fails closed. No ADB connection, desktop fallback or list of configured emulators is involved.

## Code signing and updates

Local macOS builds have no default update endpoint. Release builds with an explicit public verifier and repository contact GitHub Releases. Requests can reveal the public IP address, product and architecture to the download service. An update carries a signed manifest covering role, version, protocol, size and digest. Installation checks the macOS bundle identity and the existing developer signing requirement. An ad hoc build cannot receive an automatic replacement through this channel. See [the release guide](docs/releases.md).

The Android app checks public GitHub releases over HTTPS on demand and, by default, up to once a day when opened. You can turn off automatic checks in settings. GitHub and its download service can see the connection IP address. These requests omit Bridge keys, labels and session content. Android updates must match the release URL, digest, application ID and installed signing certificate and have a higher version. Installation needs user approval. The Android channel is independent of the macOS update manifests.

## Reporting an issue

Use the repository's private vulnerability reporting channel if available. Include the macOS and Myness versions and a minimal reproduction with dummy windows. Exclude private keys, paired-device files, local paths, IP addresses, clipboard contents and original screen recordings. The project has not undergone a separate external security audit.
