# Portable Pixel unlock for macOS

Copy this whole folder to an Apple Silicon or Intel Mac. It bundles the universal macOS Android Debug Bridge executable and its notices. It uses macOS's built-in Bash and system utilities. No Android SDK, Homebrew, Python, or installation is required on that Mac.

```sh
./unlock.sh --status
./unlock.sh
./unlock.sh --serial 'paired-device-serial' --status
```

Connect the Pixel over USB, or pair and connect Wireless debugging first and supply its ADB serial. The phone must already authorize the computer's ADB key. On a replacement Mac, either approve that Mac using the standard Android prompt or restore your separately protected key backup before starting ADB. This folder contains no ADB key or phone serial. The local unlock script contains the device PIN in plaintext. It has owner-only access and is ignored by Git. Copy the folder privately and keep the script’s permissions when moving it.

The script only submits a PIN if Android reports the current user locked. It submits the PIN embedded in the script once and checks the resulting lock state. It is for the regular Android device PIN. It does not enter a SIM PIN, pattern, or password.

## Mirror the screen

```sh
./mirror.sh
./mirror.sh --serial 'paired-device-serial'
```

The launcher uses the bundled scrcpy 5.1 client for Apple Silicon or Intel and the same bundled ADB as the unlock script. It defaults to the Pixel's built-in display with software encoding and rendering, which fixed the black scrcpy window on this Pixel. Run the unlock script first if you need to leave the lock screen. The default mirror has audio off, independent from the separate call-audio bridge.
