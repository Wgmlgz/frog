#!/usr/bin/env python3
"""Run the Pixel screening build that passed the live tone tests."""

import argparse
import array
import contextlib
import math
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parent
APK = ROOT / "android" / "screening.apk"
SERVER_APK = ROOT.parent / "android" / "screening.apk"
APP = "dev.pixelcall.screening"
BUNDLED_ADB = ROOT.parent.parent / "pixel-unlock" / "bin" / "adb"


def run_adb(target, *args, timeout=15):
    result = subprocess.run(
        [*target, *args], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=timeout
    )
    if result.returncode:
        raise RuntimeError((result.stderr or result.stdout).strip())
    return result.stdout.strip()


def await_marker(process, stream, marker):
    ready = threading.Event()

    def relay():
        for line in stream:
            print(line.rstrip(), file=sys.stderr, flush=True)
            if marker in line:
                ready.set()

    threading.Thread(target=relay, daemon=True).start()
    deadline = time.monotonic() + 12
    while not ready.wait(0.1):
        if process.poll() is not None or time.monotonic() >= deadline:
            raise RuntimeError(f"Android startup did not reach {marker!r}")


def stop_process(process, stop_signal=signal.SIGTERM):
    if process.poll() is not None:
        return
    process.send_signal(stop_signal)
    try:
        process.wait(timeout=12)
    except subprocess.TimeoutExpired:
        process.terminate()


def wireless_address(adb, hardware_serial):
    for device in run_adb([adb], "devices", "-l").splitlines()[1:]:
        fields = device.split()
        if len(fields) < 2 or fields[1] != "device":
            continue
        address = fields[0]
        if ":" not in address and "._adb-tls-connect._tcp" not in address:
            continue
        try:
            actual = run_adb([adb, "-s", address], "shell", "getprop", "ro.serialno", timeout=4)
        except (RuntimeError, subprocess.TimeoutExpired):
            continue
        if actual == hardware_serial:
            return address
    services = run_adb([adb], "mdns", "services")
    prefix = f"adb-{hardware_serial}-"
    for service in services.splitlines():
        fields = service.split()
        if len(fields) < 3 or not fields[0].startswith(prefix):
            continue
        record, address = fields[-2:]
        if record.rstrip(".") != "_adb-tls-connect._tcp":
            continue
        try:
            run_adb([adb], "connect", address, timeout=4)
            actual = run_adb([adb, "-s", address], "shell", "getprop", "ro.serialno", timeout=4)
        except (RuntimeError, subprocess.TimeoutExpired):
            continue
        if actual == hardware_serial:
            return address
    raise RuntimeError(f"No reachable Wireless debugging service for {hardware_serial}.")


def restore_dialer(target, hardware_serial, previous):
    targets = [target]
    if hardware_serial:
        targets.append([target[0], "-s", hardware_serial])
    def restore(candidate):
        try:
            current = run_adb(candidate, "shell", "cmd", "telecom", "get-default-dialer")
            if current == APP:
                run_adb(candidate, "shell", "cmd", "telecom", "set-default-dialer", "default")
                current = run_adb(candidate, "shell", "cmd", "telecom", "get-default-dialer")
                if current != previous:
                    run_adb(candidate, "shell", "cmd", "telecom", "set-default-dialer", previous)
            return True
        except (RuntimeError, subprocess.TimeoutExpired):
            return False
    for candidate in targets:
        if restore(candidate):
            return
    if hardware_serial:
        with contextlib.suppress(RuntimeError, subprocess.TimeoutExpired):
            address = wireless_address(target[0], hardware_serial)
            if restore([target[0], "-s", address]):
                return
    raise RuntimeError("Reconnect the Pixel and restore its default dialer with cmd telecom set-default-dialer default.")


def open_tone():
    rate = 16000
    samples = array.array("h", (
        int(6800 * math.sin(2 * math.pi * (520 if i < rate else 780) * i / rate))
        if i < 4000 or rate <= i < rate + 4000 else 0
        for i in range(2 * rate)
    ))
    if sys.byteorder != "little":
        samples.byteswap()
    pcm = tempfile.TemporaryFile()
    pcm.write(samples.tobytes() * 75)
    pcm.seek(0)
    return pcm


def install_dialer(adb, serial):
    target = [adb, "-s", serial] if serial else [adb, "-d"]
    user = run_adb(target, "shell", "am", "get-current-user")
    run_adb(target, "install", "--no-incremental", "-r", str(SERVER_APK), timeout=30)
    run_adb(target, "shell", "cmd", "role", "add-role-holder", "--user", user,
            "android.app.role.DIALER", APP)
    selected = run_adb(target, "shell", "cmd", "telecom", "get-default-dialer")
    if selected != APP:
        raise RuntimeError("Android did not make Pixel Call Server the default Phone app.")
    print("Pixel Call Server is the default Phone app.", file=sys.stderr)


def bridge(adb, serial, wait, tone):
    target = [adb, "-s", serial] if serial else [adb, "-d"]
    hardware_serial = run_adb(target, "shell", "getprop", "ro.serialno")
    previous = run_adb(target, "shell", "cmd", "telecom", "get-default-dialer")
    if not previous:
        raise RuntimeError("Android did not report a default Phone app.")
    permanent = previous == APP
    if not permanent:
        run_adb(target, "install", "--no-incremental", "-r", str(APK), timeout=30)

    with contextlib.ExitStack() as cleanup:
        source = cleanup.enter_context(open_tone()) if tone else None
        command = [sys.executable, "-u", str(ROOT / "stream.py")]
        if serial:
            command.extend(("--serial", serial))
        command.extend(("bridge", "--wait", str(wait)))
        stream = subprocess.Popen(
            command, stdin=source, stderr=subprocess.PIPE, text=True,
            env={**os.environ, "PIXEL_ADB": adb},
        )
        cleanup.callback(stream.stderr.close)
        cleanup.callback(stop_process, stream, signal.SIGINT)
        await_marker(stream, stream.stderr, "Waiting for one incoming call")
        if not permanent:
            cleanup.callback(restore_dialer, target, hardware_serial, previous)
            run_adb(target, "shell", "cmd", "telecom", "set-default-dialer", APP)
            if run_adb(target, "shell", "cmd", "telecom", "get-default-dialer") != APP:
                raise RuntimeError("Android did not select the screening dialer.")
        dialer = subprocess.Popen(
            [*target, "shell", "am", "instrument", "-w", "-r", "--no-hidden-api-checks",
             "-e", "wait", str(math.ceil(wait) + 15), APP + "/.ScreeningRun"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
        cleanup.callback(dialer.stdout.close)
        cleanup.callback(stop_process, dialer)

        def stop_call():
            if dialer.poll() is None:
                with contextlib.suppress(RuntimeError, subprocess.TimeoutExpired):
                    run_adb(target, "shell", "am", "broadcast", "-n", APP + "/.StopReceiver")
                with contextlib.suppress(subprocess.TimeoutExpired):
                    dialer.wait(timeout=5)

        cleanup.callback(stop_call)
        await_marker(dialer, dialer.stdout, "bridge=ready")
        print("Ready for one incoming call.", file=sys.stderr, flush=True)
        return stream.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    target = parser.add_mutually_exclusive_group()
    target.add_argument("--serial", help="ADB serial or paired Wireless debugging address")
    target.add_argument("--wireless", metavar="HARDWARE_SERIAL",
                        help="discover this already paired Pixel on the local network")
    parser.add_argument("--wait", type=float, default=120, help="seconds to wait for the caller")
    parser.add_argument("--tone", action="store_true", help="send the alternating test beeps")
    parser.add_argument("--install-dialer", action="store_true",
                        help="install Pixel Call Server as the permanent default Phone app")
    args = parser.parse_args()
    if not math.isfinite(args.wait) or not 0 < args.wait <= 160:
        parser.error("--wait must be greater than zero and at most 160 seconds")
    adb = os.environ.get("PIXEL_ADB") or (
        str(BUNDLED_ADB) if BUNDLED_ADB.is_file() else shutil.which("adb")
    )
    if not adb:
        parser.error("ADB was not found. Set PIXEL_ADB or add adb to PATH.")
    try:
        serial = wireless_address(adb, args.wireless) if args.wireless else args.serial
        if args.install_dialer:
            install_dialer(adb, serial)
            return 0
        return bridge(adb, serial, args.wait, args.tone)
    except KeyboardInterrupt:
        return 130
    except (RuntimeError, OSError, subprocess.TimeoutExpired) as error:
        print(f"pixel-calls: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
