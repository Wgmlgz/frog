# Frog

Frog is a Tauri app for controlling devices on your network. It supports any number of LG webOS TVs, Xiaomi Mi Bedside Lamps, and Yeelight LED Bulb 1S color bulbs. The home screen lists device instances; select one to open its controls, or use **Add device** to scan and set up another. A device is saved only after pairing or local lamp control succeeds.

The app uses Tauri 2, React 19, TypeScript, Vite, Tailwind CSS 4, and TanStack Query. CI builds Windows, Linux, and Apple Silicon macOS.

## Codex on desktop

Open **Codex** in the sidebar to see remaining usage, switch accounts, or stop, launch and restart the local Codex app. **Switch + Relaunch** closes Codex before changing accounts. Save any work in progress first.

Install the CLI with `npm install -g @loongphy/codex-auth`. If Frog cannot find it, set the executable path under **Codex → Settings**. Use **Add** to sign in or import accounts and **Console** for command help and output. The CLI manages account files on this computer. Frog keeps these commands out of its network API and does not sync Codex accounts to peers.

## Architecture

- Rust owns device settings, root SSH, internal webOS Luna calls, audio, and Bluetooth reconnect logic.
- Rust also talks directly to the lamps over the local Xiaomi miIO UDP protocol. It supports power, brightness, color temperature, and RGB color without a Python runtime or a Xiaomi server connection during control.
- Setup scans local miIO devices and probes webOS TVs. Select an unconnected result or enter an IP address to probe a device on another subnet. For a lamp, the wizard can retrieve its token through Xiaomi account sign-in. CAPTCHA characters and email verification codes are entered manually in the wizard. A token obtained elsewhere can also be entered manually. Frog saves the Xiaomi session token in `frog.toml` so the account can be selected for another device; the account password is not saved. An expired session requires another sign-in.
- The bundled `bscpylgtv` Python library is used only for remote-button emulation. Desktop builds run it in a packaged Python sidecar. Android builds run the same bridge in embedded Python through Chaquopy. Both keep the webOS session open between button presses; users do not need to install Python.
- The TV remote’s Power button sends the webOS power command when the TV is reachable. If neither webOS port responds, Frog sends a Wake-on-LAN packet instead. In the TV’s Settings tab, enter the MAC address of its active network interface and the LAN’s IPv4 broadcast address. Enable **TV On With Mobile → Turn On via Wi-Fi** on supported LG TVs. The wake notification confirms packet transmission only.
- All device instances and credentials live in one `frog.toml` in the OS app data directory. Each instance has a stable ID, name, type, and type-specific settings. The TV's SSH private key, webOS pairing key, lamp miIO tokens, and reusable Xiaomi account sessions are included in this TOML. The SSH key is materialized as a short-lived file when a TV command runs.
- On first run, Frog imports the previous TV settings and key plus the previous lamp settings. On Windows it can also import the local lamp token file if no previous lamp settings exist. The original files are left in place as a backup; Frog uses `frog.toml` afterward.
- **Config backup** copies the complete config as gzip-compressed TOML encoded in Base64URL text with the `frog-config-v1:` prefix. **Import from clipboard** accepts this format and plain TOML and replaces the saved configuration. Backups include saved credentials.
- Dishwasher profiles that exactly match a bundled catalog are saved and copied to the clipboard by catalog ID. Frog still accepts full profiles and keeps them in the config when no bundled catalog matches. The local network configuration API exports full profiles for compatibility with older Frog peers.

The TV has already been rooted and paired in this workspace. A new TV is added after the pairing prompt is accepted on the TV. An OpenSSH private key can be pasted during setup or later in Settings; remote buttons work without it, while audio and Bluetooth controls require root SSH. Lamp setup supports `yeelink.light.bslamp1` and `yeelink.light.color4`. Routine lamp control remains local after the token has been retrieved.

## Frog peers

On the receiving device, open **Settings → Frog API** and copy its API token. On the controller, choose **Devices → Add device → Frog**, then enter the device’s name, address, port, and token. Frog verifies the receiving host and saves its peer ID. Its **Status** tab shows battery state when available and the power actions supported by that host. In **Settings**, enter the target’s Ethernet MAC and IPv4 broadcast address to enable Wake-on-LAN from another Frog on the same LAN.

Set up the peers once, then export and import the same configuration across your installations. The export includes saved peer tokens. Each installation keeps its own identity and receiving token separately and labels its own entry **This device**.

Existing Computer entries become Frog peers and retain their names, addresses, and Wake-on-LAN settings. Enter the receiving Frog’s API token in each migrated entry. Entries previously configured for SSH use the default Frog API port. The previous pairing codes expire with this update.

### Config sync

Add each participating Frog as a peer, then choose **Turn on sync** under **Settings → Config sync** on each installation. Full config sync requires a current build on each device and uses the same LAN-first connection as the Frog API, with relay fallback.

The newest saved `frog.toml` is replicated byte for byte, including device order, settings, credentials, and account sessions. Frog keeps the previous file as `frog.before-full-sync.toml` before applying a different snapshot. Matching snapshots show the same revision. The sync connection list is kept separately so peers remain reachable even when the shared file does not list the installation that sent it.


### Frog HTTP API

The API starts with Frog on desktop and Android. On Windows, **Settings → Startup → Start the Frog API before sign-in** starts the receiver at boot under your user account. Running `frog.exe --enable-startup` from an elevated terminal enables both Windows startup options.

The receiver listens on TCP port `47921` and accepts connections from the directly connected IPv4 subnet. If prompted, allow Frog through the firewall on the local network. HTTP bearer tokens provide full API access and travel unencrypted. Use them on a trusted LAN. **Replace token** in **Settings → Frog API** invalidates the previous token.

### Headless Frog and the relay

Run `frog --headless DATA_DIRECTORY` to start the same API without opening a window. The Docker image starts headless as UID 10001. Mount a writable volume at `/data` to keep the config, API credentials, and relay settings across deployments.

Frog serves WebSocket relay connections on `/v1/relay` using the standard TCP port `47921`. **Settings → Frog API → Frog relay** lets an installation host the relay or connect to one. Any Frog peer can use the relay. The relay applies connection and circuit limits. A peer using the relay supplies the relay's WebSocket address and its peer ID. For example, a directly published container uses `ws://amogos.pro:47921`. A TLS reverse proxy can serve the same path over `wss://`. The peers authenticate and encrypt the connection end to end using libp2p Noise.

Read or write the instance's relay settings with authenticated `GET /v1/relay/settings` and `PUT /v1/relay/settings`. A headless relay can also be provisioned with `frog-relay.json` in its data directory using `{"mode":"host_relay","address":"ws://HOST:47921"}`. The advertised address must be reachable by its peers. A client uses `{"mode":"use_relay","address":"ws://HOST:47921","peer_id":"RELAY_SERVER_PEER_ID"}`. The headless HTTP API is available on loopback and over authenticated peer streams. Each destination still checks its own API bearer token.

An existing Frog entry can learn the destination's relay peer ID when saved over the LAN, or you can paste that ID into its Settings. In global **Settings**, choose **Run device controls on** and when to use that controller. **Always** uses the selected Frog over the LAN or relay. **Relay only** uses it when the relay is the available route and runs controls locally otherwise. **Never** runs controls locally and keeps the selection. The matching device IDs must be saved on the selected Frog. TOML stores the selected Frog as `device_executor` and the policy as `device_executor_mode` (`always`, `relay_only`, or `never`). Existing configs default to `always`.

The normal app and `POST /v1/operations` run the same operations. Include an executor's Frog UUID to run a host operation there. LAN device controls use the global executor unless the request supplies a specific one. Intelpark gates, media, and account operations go directly to Intelpark from the Frog handling the request. Frog prefers the direct API and uses the configured relay when needed. The destination authenticates the request with its own Frog token. Frog selects the route before it submits a write.

```json
{"operation":"set_lamp_brightness","args":{"deviceId":"YOUR-LAMP-UUID","brightness":50}}
```

Use `/v1/peers/{frog_uuid}/config` to edit the destination's TOML through the same transport, including the `ETag` and `If-Match` workflow. Peer UUIDs identify Frog installations. Relay peer IDs identify their authenticated transport connections.

| Method | Path | Purpose |
| --- | --- | --- |
| GET | `/v1/peer` | Read the receiver’s stable ID, API version, and OS |
| GET | `/v1/devices` | List devices and their API capabilities |
| GET | `/v1/devices/{id}/state` | Read Frog or lamp state |
| POST | `/v1/devices/{id}/actions` | Send a JSON device action |
| GET | `/v1/config` | Export the complete saved configuration as TOML |
| PUT | `/v1/config` | Validate and replace the saved configuration from UTF-8 TOML |

The receiving Frog has device ID `self`. Its state includes the peer ID, OS, available actions, and battery percentage and charging state when available. Desktop hosts expose `sleep`, `shutdown`, and `restart`. The `wake` action is available on saved peers with Wake-on-LAN settings, even if the target host’s API is offline. Lamps support `set_lamp_power` with an `on` boolean.

```sh
export FROG_URL=http://192.168.1.50:47921
# Set FROG_TOKEN to the API token copied from the receiving Frog.
curl --fail-with-body -H "Authorization: Bearer $FROG_TOKEN" "$FROG_URL/v1/devices/self/state"
```

Power results include `accepted`, `unconfirmed`, and `wake_sent`. Check the device before retrying a transition with an uncertain outcome. A bad token returns HTTP 401 and an in-progress local power command returns HTTP 409.

`GET /v1/config` returns `application/toml` and an `ETag`. To change one entry, fetch the current TOML, edit it, and send the whole document back. Pass the returned `ETag` as `If-Match` to avoid replacing a newer config. The write returns `204 No Content` on success or `412 Precondition Failed` if the config changed. The body limit is 2 MiB. The TOML contains saved credentials, just like clipboard export. The receiving Frog’s API token and identity live separately in `frog-api.json`.

```sh
umask 077
curl --fail-with-body -D frog-headers.txt -o frog.toml \
  -H "Authorization: Bearer $FROG_TOKEN" "$FROG_URL/v1/config"
# Edit frog.toml and set FROG_CONFIG_ETAG to the quoted ETag from frog-headers.txt.
curl --fail-with-body -X PUT --data-binary @frog.toml \
  -H "Authorization: Bearer $FROG_TOKEN" -H 'Content-Type: application/toml' \
  -H "If-Match: $FROG_CONFIG_ETAG" "$FROG_URL/v1/config"
```

See the [API coverage table](docs/api-coverage.md) for the remaining UI-only operations.

### Desktop power permissions

Desktop power commands use the account running Frog. On Windows, the account needs the **Shut down the system** user right. On Linux or macOS, a local administrator can grant the Frog account permission for the commands below. Use the entries for the target operating system and replace `froguser` with the username.

Linux (systemd, with `systemctl` at `/usr/bin/systemctl`):

```sudoers
froguser ALL=(root) NOPASSWD: /usr/bin/systemctl --no-ask-password suspend, /usr/bin/systemctl --no-ask-password poweroff, /usr/bin/systemctl --no-ask-password reboot
```

macOS:

```sudoers
froguser ALL=(root) NOPASSWD: /usr/bin/pmset sleepnow, /sbin/shutdown -h now, /sbin/shutdown -r now
```

## Development

Clone with submodules:

```text
git clone --recurse-submodules <repository-url>
```

Install prerequisites: Node.js 22+, Rust, and Python 3.12+. The TV SSH connection uses an embedded Rust client, so no system OpenSSH client is needed. For a development build:

```text
python -m venv tv/.venv
```

Activate `tv/.venv` for your shell, then run:

```text
python -m pip install -e tv/vendor/bscpylgtv pyinstaller
npm ci
npm run sidecar
npm run tauri:dev
```

If using a virtual environment, install the Python packages into that environment. `npm run sidecar` uses `tv/.venv` when it exists and otherwise uses `python` or `python3` from `PATH`.

Checks and packaging:

```text
npm run lint
npm run build
npm run tauri:build
```

The CI workflow in [`.github/workflows/desktop.yml`](.github/workflows/desktop.yml) builds the Python sidecar for each target platform before building its Tauri installer. The older Python local server remains in `tv/` as a setup and troubleshooting tool.

## App updates and releases

Open **Settings → App updates** to check manually or turn automatic checks on or off. Frog caches the latest release manifest for six hours per installation, including across restarts. Manual checks can refresh it once per minute, or after GitHub's cooldown if a request was rate limited. **Download update** selects the installer for the current platform from [GitHub Releases](https://github.com/Wgmlgz/frog/releases) and verifies its size and SHA-256 against the manifest. Android opens the system installer for confirmation. On desktop, open the installer in **Downloads / Frog Updates**. On Linux, replace your existing AppImage with the downloaded one.

[Publish Frog release](.github/workflows/release.yml) builds and publishes the Android ARM64 APK, Windows x64 installer, Linux x64 AppImage, and Apple Silicon macOS disk image on pushes to `main`. Each release increments the previous tag's minor version, so `v0.2.0` is followed by `v0.3.0`. To start a new major, set `version` in [`src-tauri/tauri.conf.json`](src-tauri/tauri.conf.json) to the new major, for example `1.0.0`, and merge it into `main`. The builds and release tag share the generated version.

Before the first release, set these GitHub Actions repository secrets:

- `ANDROID_KEYSTORE_BASE64` is the base64-encoded keystore file.
- `ANDROID_KEYSTORE_PASSWORD` is the keystore password.
- `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD` identify and unlock the signing key.

Keep using the same key for each APK release so Android can upgrade Frog in place. If the installed APK was signed with a different key, export the controller config from Settings, uninstall the old APK, then install the first release and import the config. Android may ask you to allow installs from Frog before showing the installation prompt.

GitHub creates the release tag from the exact commit that built the installers. If a newer push changes workflow files while an older build is running, the older run skips publishing and lets the newer run publish.

## Android

Install Android Studio with SDK platform 37, Android SDK command-line tools, NDK 28.2.13676358, JDK 17 or newer, and host Python 3.12. Set `ANDROID_HOME`, `NDK_HOME`, and `JAVA_HOME` to those installations. If Chaquopy cannot find Python 3.12 on `PATH`, set `FROG_BUILD_PYTHON` to its executable path. Install the Rust targets you plan to package:

```text
rustup target add aarch64-linux-android x86_64-linux-android
npm ci
npm run android:prepare
npm run android:build:debug
```

`android:prepare` generates the Tauri Android project and stages the shared remote bridge and vendored `bscpylgtv` package for Chaquopy. Run it once after cloning. The build scripts refresh the staged Python files each time. The installable ARM64 debug APK is written to `src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`. `npm run android:build:apk` builds a release APK, and `npm run android:build:aab` builds an Android App Bundle for ARM64 and x86_64.

The phone APK bundles the optional [Pixel Call Server](pixel-calls/README.md#add-the-pixel-to-frog). Building its audio helper requires Android SDK Platform 36 and Build Tools 36.0.0.

For local release builds, put the four Android signing values listed above in the project root's `.env` file. The build script reads that file and generates the keystore and Gradle signing configuration under `src-tauri/gen/android/`. Git ignores both locations. See [Tauri's Android signing guide](https://v2.tauri.app/distribute/sign/android/) for keystore creation and distribution steps.

The app requests local network access on Android versions that require it. The phone and devices must be on a reachable local network. TV remote buttons use webOS pairing; TV audio and Bluetooth features additionally need the TV's root SSH key. You can transfer existing device settings using Frog's clipboard export and import controls. An APK build verifies packaging; pairing, discovery, lamp control, and TV controls should also be checked on a physical Android device on the same network.

The Android launcher includes a 1×1 **All lights** widget. Add it from the launcher's widget picker. Its white state means all configured lamps are on; dark means they are off or mixed. Tapping turns all lamps off when all are on, and turns them all on otherwise. The widget needs the same local network access as lamp control in the app, and shows **Offline** if it cannot read or change the lamps. It refreshes after lamp or settings changes in Frog and on the launcher's periodic widget update.

Other Android widgets are **One lamp** (1×1), **TV power** (2×1), **TV volume** (2×1), **TV output** (2×1), **TV audio** (2×2), and **TV quick controls** (2×2). Adding one opens a device picker so each instance controls the selected lamp or TV. On the TV power widget, the power button switches the TV off through the paired webOS remote or wakes it with Wake-on-LAN; tapping the larger name/status area opens Frog. TV volume has minus and plus buttons, TV output switches between speakers and headphones, TV audio combines volume and output controls, and TV quick controls combines power and output switching. TV audio widgets require the root SSH key already used by the app, while TV wake requires a correct MAC and broadcast address and Wake-on-LAN enabled on the TV. Widget network operations run in Android background work.

### Pixel Watch / Wear OS

Run `npm run wear:build:debug` to build the separate watch APK at `wear/build/outputs/apk/debug/wear-debug.apk`. Install it on a paired Wear OS watch and install the current debug Android APK on the phone. Both use the same application ID and Gradle debug signing key, as required by the Wear OS Data Layer. For release builds, `npm run wear:build:release` uses the same signing values from `.env` as the phone APK.

The watch app provides All lights, TV power, speaker/headphone output, volume, and individual lamp controls. Its Tile provides All lights, TV power, and audio output switching. The phone executes commands through its existing Android widget backend, so it must be connected to the watch and able to reach the devices. Add the Frog Tile from the watch's Tile picker after installation.

