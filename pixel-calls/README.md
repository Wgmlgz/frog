# Pixel cellular call bridge

This is a local command-line interface for answering an incoming carrier call in Android's background call-screening mode and streaming both sides as raw PCM. It reuses the Android audio helper from [PhoneBridge](https://github.com/AbinMadathil07/PhoneBridge) with its MIT notice, pinned to commit `3feb31e548f0823ab760de797e5d6f0ee9ff90d3`.

## Get ready

Use Python 3 and an Android 15 phone with call screening and cellular audio redirection. On a Mac, keep `pixel-unlock` beside this folder to use its bundled ADB. On another workstation set `PIXEL_ADB` to the system's ADB executable or make ADB available on PATH. The phone must authorize ADB. The bridge installs the bundled screening APK on first use and starts it through ADB instrumentation.

Run the following commands from the workspace:

```sh
python3 pixel-calls/call_bridge.py probe
python3 pixel-calls/call_bridge.py status
python3 pixel-calls/call_bridge.py check-quiet
```

The probe on the Pixel 7 reported `telephony_tx=true` and `interceptable=true`. The idle check confirmed Android can mute both the handset's microphone and voice-call output and then restore them. These checks do not place or answer a call.

## Answer a call and bridge audio

```sh
python3 pixel-calls/verified/bridge.py < uplink.pcm > downlink.pcm
python3 pixel-calls/verified/bridge.py --tone > downlink.pcm
```

The `verified` launcher uses the original tested Android audio helper. It arms **one** incoming call, waits up to 120 seconds by default, and limits the connected call to 45 seconds. Input and output use **16 kHz, mono, signed 16-bit little-endian PCM**, with no headers. For a live source, pipe PCM into stdin and read PCM from stdout in another program. ADB control commands do not read this stream. A terminal as stdin means silence. Status and errors use stderr.

The bridge waits for Android's background screening audio mode and confirms handset microphone and output mute before streaming. If Telecom changes the audio mode or a mute drops during streaming, the bridge stops streaming and ends the call. The computer uses only PCM streams. Use Ctrl-C to end the bridge. On a device configured with the permanent dialer below, shutting down the bridge leaves Pixel Call Server as the default Phone app.

In the latest Wi-Fi test, the caller heard the injected beeps and the Mac saved 12.32 seconds of downlink. The Pixel briefly rang before pickup. All 16 Android audio-policy samples during the call showed digital modem input and output and no call patch to handset hardware. Earlier, Wireless debugging dropped when the Pixel changed Wi-Fi access points. Android needed permission to use Wireless debugging on the new access point.

Programs can launch `verified/bridge.py` with pipes for stdin and stdout. The separate `Device` and `Session` API in `call_bridge.py` also provides answer and hangup methods, but its packaged build received downlink audio and produced no audible uplink in the later tests.

## Keep incoming calls silent at all times

```sh
python3 pixel-calls/verified/bridge.py --wireless PHONE_HARDWARE_SERIAL --install-dialer
```

This installs Pixel Call Server and assigns it Android's default Phone role. Android delegates ringtone playback to the app, which posts a silent call-status notification. Incoming calls remain unanswered when the bridge is off. The system Phone app is still installed and Android retains it for emergency calls. [Android default dialer requirements](https://developer.android.com/develop/connectivity/telecom/dialer-app)

Before an armed pickup, the app verifies that the Android microphone privacy switch is on. If the app enabled it, a timer on the Pixel restores it after two seconds. The bridge checks the handset mutes separately before it starts streaming. This covers the window when Telecom can reset its own mic mute.

To switch back, choose the original Phone app under **Settings → Apps → Default apps → Phone app**. When Pixel Call Server is not the permanent default, the launcher uses a temporary test dialer override. To clear a temporary override after a broken ADB connection, run `adb -s DEVICE_SERIAL shell cmd telecom set-default-dialer default`.

## Use it over the local network

On the Pixel open **Developer options → Wireless debugging → Pair device with pairing code** while both devices are on the same trusted Wi-Fi. On this Mac use:

```sh
pixel-unlock/bin/adb pair PHONE_IP:PAIRING_PORT
pixel-unlock/bin/adb connect PHONE_IP:DEBUGGING_PORT
pixel-unlock/bin/adb devices -l
python3 pixel-calls/call_bridge.py --serial PHONE_IP:DEBUGGING_PORT probe
python3 pixel-calls/verified/bridge.py --serial PHONE_IP:DEBUGGING_PORT < uplink.pcm > downlink.pcm
python3 pixel-calls/verified/bridge.py --wireless PHONE_HARDWARE_SERIAL < uplink.pcm > downlink.pcm
```

Enter the pairing code when ADB prompts. The debug port is on the main Wireless debugging screen and can differ from the pairing port. Use the connected serial reported by `adb devices -l`. Audio uses the authorized ADB connection, and the forwarded socket on the control machine is loopback-only under the normal ADB daemon configuration. [Android Wireless debugging](https://developer.android.com/tools/adb#connect-to-a-device-over-wi-fi)

Use the hardware serial from `adb -s PHONE_IP:DEBUGGING_PORT shell getprop ro.serialno` with `--wireless` to rediscover the same paired Pixel when its address changes. Wireless debugging must be enabled on the current Wi-Fi network.

## Rebuild the helper

Run `pixel-calls/android/build.sh` and `bash pixel-calls/android/screening/build.sh` with a JDK and Android SDK build tools. The APK build also needs an Android debug keystore. See the scripts for environment overrides. The compiled JAR and APK are bundled.

## Add the Pixel to Frog

Install the same Frog APK you use on controller phones. On the host Pixel, open **Frog → Settings → Pixel Call Server → Enable Pixel Call Server** and select Frog as the default Phone app. Hosting requires a compatible phone running Android 15 or later. Controller phones can skip this setup.

From an authorized ADB computer, provision the local HTTP service. The script extracts the audio helper from the installed Frog APK and starts it under Android shell permissions. The SMS provider runs inside Frog and accepts requests from the shell.

```sh
python3 pixel-calls/provision.py --serial ADB_SERIAL --address PIXEL_LAN_IP
```

On each controller, open **Devices → Add device → Pixel Call Server** and paste the contents of the connection file printed by provisioning. The code includes a private access token, which Frog checks against the Pixel before adding it. HTTP sends the token, messages, and call audio without encryption on the LAN. Share the code only with people allowed to read incoming SMS, send SMS, and answer calls. Enter the current IP in the optional address field if the DHCP address has changed.

Frog connects straight to the Pixel on TCP port 8787. Multiple controllers can check battery and call status and read the SMS inbox at the same time. One controller can arm a call and exchange audio. The lease expires if the client stops communicating. Frog refreshes the 50 newest incoming SMS for Android's default SMS SIM while the SMS tab is open. An SMS reported as submitted has been handed to Android. Carrier delivery requires a separate confirmation.

The service needs no ADB connection while it is running. Rerun provisioning after the Pixel reboots, when updating Frog on the host, or if the shell service stops. Reprovisioning from the same credential directory keeps the same token. After checking that the new service is reachable, you can uninstall the old standalone Pixel Call Server. Starting a call session can restart Frog on the host because Android restarts the instrumented package. The Python client in `client.py` can read status or stream a call using the same connection file.
