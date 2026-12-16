#!/usr/bin/env python3
"""Use the on-Pixel Frog service directly over the local network."""

import argparse
import array
import base64
import contextlib
import http.client
import ipaddress
import json
import math
import os
from pathlib import Path
import select
import sys
import time
import uuid


def lan_address(value):
    address = ipaddress.IPv4Address(value)
    if not any(address in ipaddress.IPv4Network(block) for block in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")):
        raise ValueError("Pixel address must be a private LAN IPv4 address.")
    return str(address)


class Client:
    def __init__(self, path, address=None):
        code = Path(path).read_text().strip().removeprefix("frog-pixel:")
        self.device = json.loads(base64.urlsafe_b64decode(code + "=" * (-len(code) % 4)))
        self.address = lan_address(address or self.device["address"])

    def request(self, method, path, data=None, lease=None):
        headers = {"Authorization": "Bearer " + self.device["token"]}
        if data is not None:
            headers["Content-Type"] = "application/json"
        if lease:
            headers["X-Frog-Call-Lease"] = lease
        connection = http.client.HTTPConnection(self.address, self.device["port"], timeout=5)
        with contextlib.closing(connection):
            connection.request(method, path, json.dumps(data) if data is not None else None, headers)
            reply = connection.getresponse()
            result = json.loads(reply.read())
            if reply.status >= 400:
                raise RuntimeError(result.get("error", "Pixel request failed"))
            return result


def alternating_tone():
    rate = 16000
    tone = array.array("h", (
        int(6800 * math.sin(2 * math.pi * (520 if i < rate else 780) * i / rate))
        if i < 4000 or rate <= i < rate + 4000 else 0
        for i in range(2 * rate)
    ))
    if sys.byteorder != "little":
        tone.byteswap()
    return tone.tobytes()


def call(client, wait, tone):
    lease = client.request("POST", "/v1/call/arm")["lease"]
    print("Waiting for one call.", file=sys.stderr)
    deadline = time.monotonic() + wait
    pcm = alternating_tone() if tone else b""
    offset = 0
    source = sys.stdin.fileno()
    silent = sys.stdin.isatty()
    live = False
    try:
        while live or time.monotonic() < deadline:
            start = time.monotonic()
            block = b""
            if live and pcm:
                block = pcm[offset:offset + 2560]
                offset = (offset + 2560) % len(pcm)
            elif live and not silent and select.select([source], [], [], 0)[0]:
                block = os.read(source, 2560)
                silent = not block
                if block:
                    block = block.ljust(((len(block) + 639) // 640) * 640, b"\0")
            try:
                reply = client.request("POST", "/v1/call/audio", {"uplink": base64.b64encode(block).decode()}, lease)
            except RuntimeError as error:
                if live and "does not own" in str(error):
                    return
                raise
            if reply["live"] and not live:
                print("Call audio started.", file=sys.stderr)
            if live and not reply["live"]:
                return
            live = reply["live"]
            sys.stdout.buffer.write(base64.b64decode(reply["downlink"]))
            sys.stdout.buffer.flush()
            time.sleep(max(0, 0.08 - (time.monotonic() - start)))
        raise RuntimeError("No call connected before the wait expired")
    finally:
        with contextlib.suppress(RuntimeError, OSError):
            client.request("POST", "/v1/call/end", lease=lease)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--code-file", required=True, help="Frog connection file from provisioning")
    parser.add_argument("--address", help="override the LAN address in the code")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("status")
    commands.add_parser("inbox")
    stream = commands.add_parser("call")
    stream.add_argument("--wait", type=float, default=120)
    stream.add_argument("--tone", action="store_true")
    args = parser.parse_args()
    try:
        client = Client(args.code_file, args.address)
        if args.command == "call":
            call(client, args.wait, args.tone)
        else:
            print(json.dumps(client.request("GET", "/v1/status" if args.command == "status" else "/v1/sms"),
                             ensure_ascii=False, indent=2))
    except KeyboardInterrupt:
        raise SystemExit(130)
    except (OSError, ValueError, RuntimeError) as error:
        raise SystemExit(f"frog-pixel: {error}")


if __name__ == "__main__":
    main()
