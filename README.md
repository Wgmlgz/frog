# Frog

Frog is a Tauri app for controlling devices on your network. It supports any number of LG webOS TVs, Xiaomi Mi Bedside Lamps, and Yeelight LED Bulb 1S color bulbs. The home screen lists device instances; select one to open its controls, or use **Add device** to scan and set up another. A device is saved only after pairing or local lamp control succeeds.

The app uses Tauri 2, React 19, TypeScript, Vite, Tailwind CSS 4, and TanStack Query. CI builds Windows, Linux, and Apple Silicon macOS.

## Architecture

- Rust owns device settings, root SSH, internal webOS Luna calls, audio, and Bluetooth reconnect logic.
- Rust also talks directly to the lamps over the local Xiaomi miIO UDP protocol. It supports power, brightness, color temperature, and RGB color without a Python runtime or a Xiaomi server connection during control.
- Setup scans local miIO devices and probes webOS TVs. Select an unconnected result or enter an IP address to probe a device on another subnet. For a lamp, the wizard can retrieve its token through Xiaomi account sign-in. CAPTCHA characters and email verification codes are entered manually in the wizard. A token obtained elsewhere can also be entered manually. Frog saves the Xiaomi session token in `frog.toml` so the account can be selected for another device; the account password is not saved. An expired session requires another sign-in.
- The bundled `bscpylgtv` Python library is used only for remote-button emulation. Desktop builds run it in a packaged Python sidecar. Android builds run the same bridge in embedded Python through Chaquopy. Both keep the webOS session open between button presses; users do not need to install Python.
- All device instances and credentials live in one `frog.toml` in the OS app data directory. Each instance has a stable ID, name, type, and type-specific settings. The TV's SSH private key, webOS pairing key, lamp miIO tokens, and reusable Xiaomi account sessions are included in this TOML. The SSH key is materialized as a short-lived file when a TV command runs.
- On first run, Frog imports the previous TV settings and key plus the previous lamp settings. On Windows it can also import the local lamp token file if no previous lamp settings exist. The original files are left in place as a backup; Frog uses `frog.toml` afterward.
- **Export to clipboard** copies the complete TOML, including secrets. **Import from clipboard** validates it and replaces the current device list. Transfer it privately and clear the clipboard afterward. Device settings views do not return saved secrets to the frontend.

The TV has already been rooted and paired in this workspace. A new TV is added after the pairing prompt is accepted on the TV. An OpenSSH private key can be pasted during setup or later in Settings; remote buttons work without it, while audio and Bluetooth controls require root SSH. Lamp setup supports `yeelink.light.bslamp1` and `yeelink.light.color4`. Routine lamp control remains local after the token has been retrieved.

## Computer power controls

Choose **Devices → Add device → Computer** to add a Windows, Linux (systemd), or macOS target. Frog sends Wake-on-LAN as a UDP broadcast, even when the target is off. Sleep, Shut down, and Restart use either SSH or the target’s Frog LAN API. Desktop and Android controllers support both connection methods.

### Frog LAN API

On the target computer, open **Settings → LAN power API**, select **Enable API**, and copy its token. On the controller, choose **Frog LAN API** as the connection method and enter the target’s host, port, and token. The receiver runs when desktop Frog is open. Use **Settings → Startup → Open Frog at sign-in** to launch the app automatically. On Windows, **Start the LAN power API before sign-in** creates a startup task under your user account so the receiver also runs at the sign-in screen. Run Frog as administrator if Windows denies changing the boot setting. Both startup options are off by default. Power commands run with the account permissions described below. If the system firewall prompts, allow the receiver on the local network.

On Windows, running `frog.exe --enable-startup` from an elevated terminal enables both startup options without opening Frog’s window. Enable the LAN power API separately to give the receiver a token.

The same HTTP endpoints work from other programs. The receiver listens on TCP port `47921` and accepts connections from the directly connected IPv4 subnet. Bearer tokens and requests travel unencrypted, so enable the feature only on a trusted LAN. Disabling the API revokes the token.

| Method | Path | Purpose |
| --- | --- | --- |
| GET | `/v1/status` | Read the receiver’s OS and check authentication |
| POST | `/v1/power/sleep` | Suspend the target |
| POST | `/v1/power/shutdown` | Shut down the target |
| POST | `/v1/power/restart` | Reboot the target |

```sh
export FROG_URL=http://192.168.1.50:47921
# Set FROG_TOKEN to the token copied from the target.
curl --fail-with-body -H "Authorization: Bearer $FROG_TOKEN" "$FROG_URL/v1/status"
curl --fail-with-body -X POST -H "Authorization: Bearer $FROG_TOKEN" "$FROG_URL/v1/power/sleep"
```

Responses are JSON. Power requests return `accepted` when the OS command succeeds or `unconfirmed` when it does not report a result. The link can also drop before a reply during a transition. A bad token returns HTTP 401 and an in-progress power command returns HTTP 409.

### SSH setup

1. Enable the target’s SSH server. On macOS, turn on **System Settings → General → Sharing → Remote Login**.
2. Create a dedicated Ed25519 key with `ssh-keygen -t ed25519 -f frog-computer` and leave the passphrase blank. Authorize the contents of `frog-computer.pub` for the target SSH user. This typically goes in `~/.ssh/authorized_keys`. Windows OpenSSH uses `%ProgramData%\ssh\administrators_authorized_keys` for administrator accounts with the default server configuration. Paste the dedicated private key into Frog.
3. On the target, run `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` on Linux or macOS, or `ssh-keygen -lf "$env:ProgramData\ssh\ssh_host_ed25519_key.pub"` in Windows PowerShell. Paste the `SHA256:…` fingerprint into Frog. Save the device and use **Check SSH connection** to verify authentication and the selected operating system.
4. For Wake, enter the wired network adapter’s MAC and an IPv4 broadcast address for the target’s LAN. If the computer supports Wake-on-LAN, enable it in the firmware and OS. On macOS, enable **Wake for network access** and test from sleep. Wake from full shutdown depends on the hardware and firmware. On Windows, use a full shutdown to test and check Fast Startup if waking from the Start menu’s Shut down fails.

The account running the desktop receiver or accepting the SSH connection needs permission to run the power commands. On Windows, use an account with the **Shut down the system** user right. On Linux and macOS, a local administrator can use `visudo` to grant passwordless sudo for the exact commands below. Replace `froguser` with the SSH username and use only entries for the target operating system.

Linux (systemd, with `systemctl` at `/usr/bin/systemctl`):

```sudoers
froguser ALL=(root) NOPASSWD: /usr/bin/systemctl --no-ask-password suspend, /usr/bin/systemctl --no-ask-password poweroff, /usr/bin/systemctl --no-ask-password reboot
```

macOS:

```sudoers
froguser ALL=(root) NOPASSWD: /usr/bin/pmset sleepnow, /sbin/shutdown -h now, /sbin/shutdown -r now
```

Frog stores the dedicated SSH key or the target API token in the controller config. Transferring the config to another Frog instance also transfers those controller credentials. The receiving instance’s own token is managed separately.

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

`android:prepare` generates the Tauri Android project and stages only the shared remote bridge and vendored `bscpylgtv` package for Chaquopy. Run it once after cloning; the build scripts refresh the staged Python files each time. The installable ARM64 debug APK is written to `src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`. `npm run android:build:apk` builds a release APK, and `npm run android:build:aab` builds an Android App Bundle for ARM64 and x86_64.

For local release builds, put the four Android signing values listed above in the project root's `.env` file. The build script reads that file and generates the keystore and Gradle signing configuration under `src-tauri/gen/android/`. Git ignores both locations. See [Tauri's Android signing guide](https://v2.tauri.app/distribute/sign/android/) for keystore creation and distribution steps.

The app requests local network access on Android versions that require it. The phone and devices must be on a reachable local network. TV remote buttons use webOS pairing; TV audio and Bluetooth features additionally need the TV's root SSH key. You can transfer existing device settings using Frog's clipboard export and import controls. An APK build verifies packaging; pairing, discovery, lamp control, and TV controls should also be checked on a physical Android device on the same network.

The Android launcher includes a 1×1 **All lights** widget. Add it from the launcher's widget picker. Its white state means all configured lamps are on; dark means they are off or mixed. Tapping turns all lamps off when all are on, and turns them all on otherwise. The widget needs the same local network access as lamp control in the app, and shows **Offline** if it cannot read or change the lamps. It refreshes after lamp or settings changes in Frog and on the launcher's periodic widget update.

Other Android widgets are **One lamp** (1×1), **TV power** (2×1), **TV volume** (2×1), **TV output** (2×1), **TV audio** (2×2), and **TV quick controls** (2×2). Adding one opens a device picker so each instance controls the selected lamp or TV. On the TV power widget, the power button switches the TV off through the paired webOS remote or wakes it with Wake-on-LAN; tapping the larger name/status area opens Frog. TV volume has minus and plus buttons, TV output switches between speakers and headphones, TV audio combines volume and output controls, and TV quick controls combines power and output switching. TV audio widgets require the root SSH key already used by the app, while TV wake requires a correct MAC and broadcast address and Wake-on-LAN enabled on the TV. Widget network operations run in Android background work.

### Pixel Watch / Wear OS

Run `npm run wear:build:debug` to build the separate watch APK at `wear/build/outputs/apk/debug/wear-debug.apk`. Install it on a paired Wear OS watch and install the current debug Android APK on the phone. Both use the same application ID and Gradle debug signing key, as required by the Wear OS Data Layer. For release builds, `npm run wear:build:release` uses the same signing values from `.env` as the phone APK.

The watch app provides All lights, TV power, speaker/headphone output, volume, and individual lamp controls. Its Tile provides All lights, TV power, and audio output switching. The phone executes commands through its existing Android widget backend, so it must be connected to the watch and able to reach the devices. Add the Frog Tile from the watch's Tile picker after installation.

