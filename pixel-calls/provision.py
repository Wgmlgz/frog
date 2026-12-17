#!/usr/bin/env python3
"""Install or restart the Frog service on an already-authorized Pixel."""

import argparse
import base64
import contextlib
import http.client
import json
import os
from pathlib import Path
import re
import secrets
import shlex
import subprocess
import tempfile
import time
import zipfile

from client import lan_address

ROOT = Path(__file__).resolve().parent
ADB = ROOT.parent / "pixel-unlock" / "bin" / "adb"
REMOTE = "/data/local/tmp/frog-pixel"
PORT = 8787
MAIN = "dev.abin.phonebridge.Main"
FROG = "com.wgmlgz.frog"
LEGACY_DIALER = "dev.pixelcall.screening"


def run(*args, capture=True):
    result = subprocess.run(args, stdin=subprocess.DEVNULL, capture_output=capture, text=True, timeout=30)
    if result.returncode:
        raise RuntimeError((result.stderr or result.stdout or "Command failed").strip())
    return result.stdout.strip() if capture else ""


def load_token(directory):
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    directory.chmod(0o700)
    path = directory / "token"
    try:
        fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    except FileExistsError:
        pass
    else:
        with os.fdopen(fd, "w") as file:
            file.write(secrets.token_hex(32))
    token = path.read_text().strip()
    if not re.fullmatch(r"[a-f0-9]{64}", token):
        raise RuntimeError("The saved Pixel token is invalid.")
    return token


def verify(address, token):
    until = time.monotonic() + 10
    while True:
        try:
            with contextlib.closing(http.client.HTTPConnection(address, PORT, timeout=1)) as connection:
                connection.request("GET", "/v1/status", headers={"Authorization": f"Bearer {token}"})
                reply = connection.getresponse()
                if reply.status != 200:
                    raise RuntimeError(f"The Pixel service returned HTTP {reply.status}.")
                return json.load(reply)
        except (ConnectionRefusedError, ConnectionResetError, TimeoutError, http.client.RemoteDisconnected):
            if time.monotonic() >= until:
                raise
            time.sleep(0.25)


def push_helper(target, dialer, user):
    if dialer == LEGACY_DIALER:
        helper = ROOT / "android" / "helper.jar"
        if not helper.is_file():
            raise RuntimeError("Build the legacy Pixel helper with android/build.sh first.")
        run(*target, "push", str(helper), f"{REMOTE}/incoming/helper.jar")
        return

    packages = run(*target, "shell", "-n", "pm", "path", "--user", user, FROG)
    base = next((line.removeprefix("package:") for line in packages.splitlines()
                 if line.startswith("package:") and line.endswith("/base.apk")), None)
    if base is None:
        raise RuntimeError("Install Frog on the Pixel before provisioning.")
    with tempfile.TemporaryDirectory() as work:
        apk = Path(work) / "frog.apk"
        helper = Path(work) / "helper.jar"
        run(*target, "pull", base, str(apk))
        with zipfile.ZipFile(apk) as archive:
            try:
                helper.write_bytes(archive.read("assets/pixel/helper.jar"))
            except KeyError:
                raise RuntimeError("Update Frog to a build with Pixel Call Server hosting.") from None
        run(*target, "push", str(helper), f"{REMOTE}/incoming/helper.jar")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", help="authorized ADB serial or Wireless debugging address")
    parser.add_argument("--address", required=True, help="Pixel LAN IPv4 address for Frog clients")
    args = parser.parse_args()
    address = lan_address(args.address)
    adb = os.environ.get("PIXEL_ADB") or (str(ADB) if ADB.exists() else "adb")
    target = [adb, "-s", args.serial] if args.serial else [adb, "-d"]
    hardware = run(*target, "shell", "-n", "getprop", "ro.serialno")
    if not re.fullmatch(r"[a-zA-Z0-9._-]+", hardware):
        raise RuntimeError("The Pixel did not report a valid hardware serial.")
    dialer = run(*target, "shell", "-n", "cmd", "telecom", "get-default-dialer")
    if dialer not in (FROG, LEGACY_DIALER):
        raise RuntimeError("Enable Pixel Call Server in Frog settings and choose Frog as the default Phone app.")
    user = run(*target, "shell", "-n", "am", "get-current-user")
    for permission in ("READ_SMS", "SEND_SMS"):
        run(*target, "shell", "-n", "pm", "grant", "--user", user,
            dialer, "android.permission." + permission)
    directory = Path.home() / ".config" / "frog" / "pixel" / hardware
    token = load_token(directory)

    # Stage all files before replacing the running process.
    run(*target, "shell", "-n", f"umask 077; mkdir -p {REMOTE}/incoming; chmod 700 {REMOTE} {REMOTE}/incoming")
    push_helper(target, dialer, user)
    run(*target, "push", str(directory / "token"), f"{REMOTE}/incoming/token")
    launch = (
        f"set -e; cd {REMOTE}; umask 077; "
        "if test -f server.pid; then "
        "pid=$(cat server.pid); "
        "case \"$pid\" in *[!0-9]*|'') exit 1 ;; esac; "
        f"if tr '\\000' ' ' </proc/\"$pid\"/cmdline 2>/dev/null | grep -Fq {shlex.quote(MAIN + ' lan ' + REMOTE)}; then "
        "kill \"$pid\"; for retry in 1 2 3 4 5; do kill -0 \"$pid\" 2>/dev/null || break; sleep .2; done; fi; fi; "
        "chmod 600 incoming/helper.jar incoming/token; mv incoming/helper.jar incoming/token .; "
        f"FROG_PIXEL_DIALER={dialer} CLASSPATH={REMOTE}/helper.jar "
        f"toybox nohup app_process / {MAIN} lan {REMOTE} "
        "</dev/null >server.log 2>&1 & echo $! >server.pid"
    )
    run(*target, "shell", "-n", launch)
    try:
        status = verify(address, token)
    except Exception:
        print(run(*target, "shell", "-n", "cat", f"{REMOTE}/server.log"))
        raise
    ticket = dict(address=address, port=PORT, token=token)
    output = directory / "frog-connection.txt"
    fd = os.open(output, os.O_CREAT | os.O_WRONLY | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as file:
        file.write("frog-pixel:" + base64.urlsafe_b64encode(
            json.dumps(ticket, separators=(",", ":")).encode()).decode().rstrip("=") + "\n")
    output.chmod(0o600)
    print(f"{status['model']} is online at {address}:{PORT}. Battery: {status['battery']}%.")
    print(f"Frog connection code: {output}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as error:
        raise SystemExit(f"frog-pixel: {error}")
