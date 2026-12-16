# Pixel 7 recovery with a broken display

This procedure worked on a Pixel 7 running Android 15, using a Mac and a direct USB data cable. USB debugging was already enabled. The Mac could see the phone in `adb devices -l`, but Android initially reported it as `unauthorized`.

## Keep this Mac authorized

On December 16, 2026, the Mac's existing ADB key pair was copied and verified byte for byte. The private backup is at:

```text
~/.android/pixel7-adb-backup.JdlWCY/adbkey
~/.android/pixel7-adb-backup.JdlWCY/adbkey.pub
```

The backup directory is mode `0700` and both copies are mode `0600`. Store the private key outside this repository. ADB normally uses `~/.android/adbkey` and its matching public key. If those files are ever lost, restore both backup files to their original names before starting ADB. Preserve any newer key pair separately before restoring an older one.

Android initially authorized the Mac for the current connection. While that connection was active, we matched the Mac public key fingerprint against Android's last received fingerprint, then used the permission-checked Android 15 ADB service to save that same public key. We verified that the file-backed `user_keys` list reported by `dumpsys adb` contained it. This is the device-side trust that the Mac backup alone cannot provide. Android still applies its ADB authorization timeout and can forget trust after a reset or explicit revocation. [Android ADB authorization logic](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android15-release/services/core/java/com/android/server/adb/AdbDebuggingManager.java)

## Normal connection and mirroring

```sh
adb devices -l
scrcpy -d --no-audio
```

Here, `device` in the ADB listing means the Mac is authorized. If `adb` is missing from PATH on this Mac, it is at `~/Library/Android/sdk/platform-tools/adb`. The session used the official Apple Silicon build of scrcpy. [scrcpy macOS releases](https://github.com/Genymobile/scrcpy/blob/master/doc/macos.md)

## Wireless control from this Mac

On December 16, 2026, Wireless debugging was enabled again with USB still connected. The Pixel accepted this Mac's existing key over TLS at `192.168.31.244:46573`. A separate Mac ADB server on port 5039 let the existing USB mirror keep running.

```sh
pixel-unlock/bin/adb -P 5039 --one-device frog-unused start-server
pixel-unlock/bin/adb -P 5039 connect 192.168.31.244:46573
ADB_SERVER_SOCKET=tcp:localhost:5039 pixel-unlock/mirror.sh --serial 192.168.31.244:46573
```

Replace the phone address and port with the values shown in Android's Wireless debugging page if they change. To discover the current endpoint on a network that permits multicast, run `pixel-unlock/bin/adb -P 5039 mdns services`. The port 5039 is local to the Mac. Android can turn off Wireless debugging when the phone leaves its trusted Wi-Fi network. Keep USB debugging enabled for recovery and preserve the Google Photos screenshot path below. [Android Wireless debugging](https://developer.android.com/tools/adb#connect-to-a-device-over-wi-fi)

## Repeat the recovery if Android asks for approval again

Check the USB product ID first if `adb devices -l` is empty. The Pixel can appear as `18d1:4ee1`, which is file transfer mode without an ADB interface. The saved PIN and USB keyboard still worked in that mode, but the reconnect command and approval tap could not enable debugging. Use Android's **Developer options → USB debugging** to expose the interface first. The approval sequence below applies once ADB lists the Pixel. [Google USB product IDs](https://usb-ids.gowdy.us/read/UD/18d1)

### When USB debugging itself is off

Google Photos provided visual feedback on this Pixel because its Screenshots folder was already syncing. Unlock with the USB keyboard and use **Meta+I** to reopen Settings at its last page. Use **Print Screen** to take a screenshot. Swipe Home, open Photos, and read the synced screenshot from another device. Repeat this after each navigation step. With this file-transfer USB mode, use the Pixel's current product ID `0x4ee1` in both HID helpers.

On this device, **System** was immediately above **About phone** in Settings. Scroll down in System to **Developer options**, then scroll to **USB debugging**. Tap the switch, capture the confirmation, return to Settings, and tap **OK**. In the successful screenshot, OK was about `0.83,0.60` in portrait coordinates. The Pixel re-enumerated as `18d1:4ee7` and ADB immediately recognized the previously saved Mac key. The HID helper may report a disconnect as Android changes USB modes, so check `adb devices -l` afterward.

1. Connect the Pixel by USB. Confirm that there is exactly one Android phone attached and that ADB sees it as `unauthorized`.
2. Run the keyboard helper with `Sleep Pause Pause Wake Space Pause Backspace Backspace Backspace Backspace`, followed by the device PIN as separate digit arguments and then `Enter`. The helper sends real USB keyboard input via Android Open Accessory. Enter the PIN only at execution time and keep it out of saved notes and scripts.
3. Listen for the quiet unlock sound. A screenshot shutter can also happen on the lock screen, so use the unlock sound as the cue.
4. Refresh the unauthorized USB transport from the Mac, then check for the new transport ID.

   ```sh
   adb -d reconnect offline
   adb devices -l
   ```

   The successful reset created a fresh USB session without anyone unplugging the cable.
5. With the phone upright, send the following tap and check ADB again.

   ```sh
   python3 usb_digitizer.py 0.83,0.61
   adb devices -l
   ```

   Coordinates are fractions of the portrait display measured from the top left. The recovery grid stopped on its first point, `0.83,0.61`, when the listing changed to `device`. That coordinate was estimated from a Pixel dialog reference and may vary with Android version or display settings. These helpers use Homebrew's Apple Silicon libusb at `/opt/homebrew/lib/libusb-1.0.dylib` and assume the Pixel's ADB-only USB mode. [Android Open Accessory HID](https://source.android.com/docs/core/interaction/accessories/aoa2)
6. Start scrcpy normally. If the approval prompt can be seen directly during a future connection, select **Always allow from this computer** and then **Allow** to save trust for the current Mac key.

## What the tests established

- Direct USB keyboard input worked. The microphone picked up the shutter and the much quieter lock and unlock cues.
- The USB accessibility shortcut produced a chime without verified TalkBack speech. The notification and Settings attempts never exposed file transfer.
- The working path was the Mac-side USB reset followed by the targeted digitizer tap. No factory reset or phone firmware change was used.

## Black scrcpy window with an authorized device

If `adb exec-out screencap -p` contains a normal image but the scrcpy window is black, try the software encoder and renderer. These options produced a visible frame in a test recording on this Pixel 7. The smaller frame also reduces the work done by the software encoder.

```sh
scrcpy -d --display-id=0 --no-audio \
  --video-encoder=c2.android.avc.encoder --render-driver=software \
  --max-size=1280 --max-fps=15
```
