#!/usr/bin/env python3
"""Pixel call control and 16 kHz, mono, signed little-endian PCM over authorized ADB."""

import argparse
import contextlib
import math
import os
from pathlib import Path
import select
import shutil
import socket
import struct
import subprocess
import sys
import threading
import time
import uuid

ROOT = Path(__file__).resolve().parent
ADB = ROOT.parent / "pixel-unlock" / "bin" / "adb"
HELPER = ROOT / "android" / "helper.jar"
SCREENING_APK = ROOT / "android" / "screening.apk"
SCREENING_APP = "dev.pixelcall.screening"
SOCKET_NAME = "pixel_call_bridge_v1"
MAIN = "app_process / dev.abin.phonebridge.Main"
HEADER = struct.Struct("<cH")
FRAME_BYTES = 640
SILENCE = bytes(FRAME_BYTES)


class BridgeError(RuntimeError):
    pass


class Device:
    def __init__(self, serial=None):
        path = os.environ.get("PIXEL_ADB")
        if not path:
            path = str(ADB) if sys.platform == "darwin" and ADB.is_file() else shutil.which("adb")
        if not path:
            raise BridgeError("Set PIXEL_ADB to your local Android platform-tools adb binary.")
        self.command = [path, *(["-s", serial] if serial else ["-d"])]

    def run(self, *args):
        process = subprocess.run(
            [*self.command, *args], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=15
        )
        if process.returncode:
            raise BridgeError((process.stderr or process.stdout).strip())
        return process.stdout.strip()

    @contextlib.contextmanager
    def deployed(self):
        if self.run("get-state") != "device":
            raise BridgeError("Android debugging must be authorized before starting.")
        remote = f"/data/local/tmp/pixel-call-{uuid.uuid4().hex}.jar"
        self.run("push", str(HELPER), remote)
        try:
            yield f"CLASSPATH={remote} {MAIN}"
        finally:
            with contextlib.suppress(BridgeError, subprocess.TimeoutExpired):
                self.run("shell", "rm", "-f", remote)

    def query(self, command):
        if command not in ("info", "status", "check-quiet"):
            raise ValueError(f"Unknown query: {command}")
        with self.deployed() as helper:
            return self.run("shell", f"{helper} {command}")


class Session:
    """One local program owns the duplex stream. Call events and PCM are read separately."""

    def __init__(self, device):
        self.device = device
        self.resources = contextlib.ExitStack()
        self.send_lock = threading.Lock()
        self.connection = None
        self.screening = None

    def __enter__(self):
        try:
            helper = self.resources.enter_context(self.device.deployed())
            port = self.device.run("forward", "tcp:0", f"localabstract:{SOCKET_NAME}")
            if not port.isdecimal() or not 1 <= int(port) <= 65535:
                raise BridgeError(f"ADB did not allocate a local port: {port!r}")
            self.resources.callback(self.remove_forward, port)

            process = subprocess.Popen(
                [*self.device.command, "shell", "-T", f"{helper} serve {SOCKET_NAME} 40"],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
            )
            self.resources.callback(self.finish_process, process)
            if not select.select([process.stdout], [], [], 12)[0]:
                raise BridgeError("The Android audio helper did not start.")
            response = process.stdout.readline().strip()
            if response != b"READY 1":
                raise BridgeError(f"Android audio startup failed: {response.decode(errors='replace')}")

            self.connection = self.resources.enter_context(
                socket.create_connection(("127.0.0.1", int(port)), timeout=6)
            )
            if self.read() != (b"H", b"PhoneBridge 1 16000 20"):
                raise BridgeError("The Android helper sent an unexpected audio format.")
            event, payload = self.read()
            if (event, payload) != (b"S", b"quiet=ready"):
                raise BridgeError(payload.decode(errors="replace") or "Android did not confirm both local mutes.")
            self.connection.settimeout(None)
            return self
        except BaseException:
            self.resources.close()
            raise

    def remove_forward(self, port):
        with contextlib.suppress(BridgeError, subprocess.TimeoutExpired):
            self.device.run("forward", "--remove", f"tcp:{port}")

    @staticmethod
    def finish_process(process):
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            # The Android helper can still be ending the call and restoring the handset.
            print("Android is still finishing call cleanup.", file=sys.stderr)
        finally:
            process.stdout.close()

    def __exit__(self, *_):
        try:
            with contextlib.suppress(OSError):
                self._send(b"Q")
        finally:
            self.resources.close()

    def _send(self, event, payload=b""):
        with self.send_lock:
            self.connection.sendall(HEADER.pack(event, len(payload)) + payload)

    def _receive(self, length):
        result = bytearray()
        while len(result) < length:
            block = self.connection.recv(length - len(result))
            if not block:
                raise BridgeError("The Android audio connection closed.")
            result.extend(block)
        return bytes(result)

    def read(self):
        """Return (type, payload): D=downlink PCM, C=call state, S=status, E=error."""
        event, length = HEADER.unpack(self._receive(HEADER.size))
        return event, self._receive(length)

    def answer_next(self, wait=120):
        """Arm one answer. A waiting caller is accepted immediately."""
        if self.screening is not None:
            raise BridgeError("This session already armed an incoming call.")
        if not math.isfinite(wait) or wait <= 0:
            raise ValueError("The answer wait must be positive and finite.")
        packages = self.device.run("shell", "pm", "list", "packages", SCREENING_APP)
        if f"package:{SCREENING_APP}" not in packages.splitlines():
            self.device.run("install", "--no-incremental", str(SCREENING_APK))
        default = self.current_dialer()
        if default == SCREENING_APP:
            raise BridgeError("The test dialer is already selected. Restore it before arming.")
        self._send(b"A")
        self.resources.callback(self.restore_dialer, default)
        self.device.run("shell", "cmd", "telecom", "set-default-dialer", SCREENING_APP)
        if self.current_dialer() != SCREENING_APP:
            raise BridgeError("Android did not select the screening dialer.")
        self.screening = subprocess.Popen(
            [*self.device.command, "shell", "am", "instrument", "-w", "-r",
             "--no-hidden-api-checks", "-e", "wait", str(math.ceil(wait)),
             f"{SCREENING_APP}/.ScreeningRun"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )
        self.resources.callback(self.stop_screening)
        deadline = time.monotonic() + 10
        output = bytearray()
        while select.select([self.screening.stdout], [], [], max(0, deadline - time.monotonic()))[0]:
            block = os.read(self.screening.stdout.fileno(), 4096)
            if not block:
                break
            output.extend(block)
            if b"INSTRUMENTATION_STATUS: bridge=ready\n" in output:
                return
        raise BridgeError(f"The screening dialer did not start. {output.decode(errors='replace').strip()}")

    def current_dialer(self):
        return self.device.run("shell", "cmd", "telecom", "get-default-dialer")

    def restore_dialer(self, previous):
        if self.current_dialer() == SCREENING_APP:
            self.device.run("shell", "cmd", "telecom", "set-default-dialer", "default")
            if self.current_dialer() != previous:
                self.device.run("shell", "cmd", "telecom", "set-default-dialer", previous)

    def stop_screening(self):
        try:
            if self.screening.poll() is None:
                self.device.run("shell", "am", "broadcast", "-n", f"{SCREENING_APP}/.StopReceiver")
                try:
                    self.screening.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    self.screening.terminate()
                    self.screening.wait(timeout=5)
        finally:
            self.screening.stdout.close()

    def hangup(self):
        self._send(b"X")
        if self.screening and self.screening.poll() is None:
            self.device.run("shell", "am", "broadcast", "-n", f"{SCREENING_APP}/.StopReceiver")

    def send_pcm(self, frame):
        if len(frame) != FRAME_BYTES:
            raise ValueError("An uplink frame must contain exactly 640 PCM bytes.")
        self._send(b"U", frame)


def write_uplink(session, live, stopping):
    descriptor = sys.stdin.fileno()
    silent = sys.stdin.isatty()
    pending = b""
    while not stopping.is_set():
        if not live.wait(0.1):
            continue
        if stopping.is_set():
            return
        started = time.monotonic()
        if not silent and select.select([descriptor], [], [], 0)[0]:
            data = os.read(descriptor, FRAME_BYTES - len(pending))
            silent = not data
            pending += data
        size = len(pending) & ~1
        block = pending[:size].ljust(FRAME_BYTES, b"\0")
        pending = pending[size:]
        try:
            session.send_pcm(block)
        except OSError:
            return
        stopping.wait(max(0, 0.02 - (time.monotonic() - started)))


def bridge(device, wait):
    live = threading.Event()
    stopping = threading.Event()
    with Session(device) as session:
        try:
            session.answer_next(wait=wait)
            threading.Thread(target=write_uplink, args=(session, live, stopping), daemon=True).start()
            print("Waiting for one incoming call. Handset call audio is muted.", file=sys.stderr)
            deadline = time.monotonic() + wait
            while True:
                ready = None if live.is_set() else max(0, deadline - time.monotonic())
                if not select.select([session.connection], [], [], ready)[0]:
                    raise BridgeError("No call connected before the wait expired.")
                kind, data = session.read()
                if kind == b"C" and data == b"1":
                    live.set()
                    print("Call audio started.", file=sys.stderr)
                elif kind == b"C" and data == b"0":
                    print("Call ended.", file=sys.stderr)
                    return
                elif kind == b"D":
                    sys.stdout.buffer.write(data)
                    sys.stdout.buffer.flush()
                elif kind == b"E":
                    raise BridgeError(data.decode(errors="replace"))
                elif kind == b"S":
                    print(data.decode(errors="replace"), file=sys.stderr)
        finally:
            stopping.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", help="ADB serial or paired Wireless debugging address")
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("probe", help="check the Pixel's call interception support")
    commands.add_parser("status", help="print idle, ringing, or offhook")
    commands.add_parser("check-quiet", help="verify and immediately restore both local mutes while idle")
    stream = commands.add_parser("bridge", help="answer one incoming call and bridge binary PCM")
    stream.add_argument("--wait", type=float, default=120, help="seconds to wait for an incoming call")
    args = parser.parse_args()
    try:
        device = Device(args.serial)
        if args.action == "bridge":
            if args.wait <= 0 or not args.wait < float("inf"):
                parser.error("--wait must be a positive, finite number")
            bridge(device, args.wait)
        else:
            print(device.query("info" if args.action == "probe" else args.action))
        return 0
    except KeyboardInterrupt:
        return 130
    except (BridgeError, OSError, subprocess.TimeoutExpired) as error:
        print(f"pixel-calls: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
