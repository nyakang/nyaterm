"""SSH ProxyCommand: record only public, pre-NEWKEYS server handshake fields."""

import base64
import json
import os
from pathlib import Path
import selectors
import socket
import struct
import sys


def string(data):
    if len(data) < 4:
        raise ValueError("truncated SSH string length")
    size = struct.unpack(">I", data[:4])[0]
    if size > len(data) - 4:
        raise ValueError("truncated SSH string")
    return data[4 : 4 + size], data[4 + size :]


class Handshake:
    def __init__(self, path):
        self.path = Path(path)
        self.buffer = b""
        self.result = {}
        self.done = False

    def feed(self, data):
        if self.done:
            return
        self.buffer += data
        if "banner" not in self.result:
            while b"\n" in self.buffer:
                line, self.buffer = self.buffer.split(b"\n", 1)
                if line.startswith(b"SSH-"):
                    self.result["banner"] = line.decode("ascii").strip()
                    break
            else:
                return
        while len(self.buffer) >= 5:
            size = struct.unpack(">I", self.buffer[:4])[0]
            if size > 1024 * 1024:
                raise ValueError("unexpected handshake packet size")
            if len(self.buffer) < size + 4:
                return
            padding = self.buffer[4]
            payload = self.buffer[5 : 4 + size - padding]
            self.buffer = self.buffer[4 + size :]
            if not payload:
                raise ValueError("empty handshake packet")
            if payload[0] == 20:
                fields = payload[17:]
                names = {}
                for name in ["kex", "host_key", "cipher_c2s", "cipher_s2c",
                             "mac_c2s", "mac_s2c", "compression_c2s",
                             "compression_s2c", "language_c2s", "language_s2c"]:
                    value, fields = string(fields)
                    names[name] = value.decode("ascii").split(",")
                self.result["kexinit"] = names
            elif payload[0] == 31:
                public, rest = string(payload[1:])
                ephemeral, rest = string(rest)
                signature, rest = string(rest)
                if rest:
                    raise ValueError("unexpected KEX reply suffix")
                kind, public_fields = string(public)
                curve, point_fields = string(public_fields)
                point, trailing = string(point_fields)
                if trailing:
                    raise ValueError("unexpected public key suffix")
                sig_kind, sig_fields = string(signature)
                sig_bytes, trailing = string(sig_fields)
                if trailing:
                    raise ValueError("unexpected signature suffix")
                self.result["reply"] = {
                    "message": 31,
                    "host_key_algorithm": kind.decode("ascii"),
                    "curve": curve.decode("ascii"),
                    "point_bytes": len(point),
                    "point_prefix": point[0],
                    "ephemeral_bytes": len(ephemeral),
                    "signature_algorithm": sig_kind.decode("ascii"),
                    "signature_bytes": len(sig_bytes),
                    "signature_hex": sig_bytes.hex(),
                    "host_key_base64": base64.b64encode(public).decode("ascii"),
                }
            elif payload[0] == 21:
                self.done = True
                self.buffer = b""
            self.path.write_text(json.dumps(self.result, indent=2) + "\n")
            if self.done:
                return


def main():
    capture = Handshake(sys.argv[1])
    with socket.create_connection(("127.0.0.1", 2223), timeout=15) as server:
        server.settimeout(30)
        with selectors.DefaultSelector() as selector:
            selector.register(sys.stdin.buffer, selectors.EVENT_READ)
            selector.register(server, selectors.EVENT_READ)
            while True:
                events = selector.select(timeout=30)
                if not events:
                    raise TimeoutError("SSH proxy idle timeout")
                for key, _ in events:
                    if key.fileobj is server:
                        data = server.recv(65536)
                        if not data:
                            return
                        capture.feed(data)
                        sys.stdout.buffer.write(data)
                        sys.stdout.buffer.flush()
                    else:
                        data = os.read(sys.stdin.fileno(), 65536)
                        if not data:
                            server.shutdown(socket.SHUT_WR)
                            selector.unregister(sys.stdin.buffer)
                        else:
                            server.sendall(data)


if __name__ == "__main__":
    main()
