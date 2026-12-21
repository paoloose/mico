"""Offline GUI fixture. Delay status until the test explicitly clears a call."""
import json
import os
import socket
import time
from pathlib import Path

with socket.socket(socket.AF_UNIX) as server:
    server.bind(os.environ["XDG_RUNTIME_DIR"] + "/mico/micod.sock")
    server.listen()
    for _ in range(2):
        conn, _ = server.accept()
        with conn, conn.makefile("rb") as stream:
            def send(**fields):
                conn.sendall((json.dumps(dict(v=1, **fields)) + "\n").encode())

            for line in stream:
                msg = json.loads(line)
                req = msg["req"]
                reply = dict(type="ok")
                if req["type"] == "hello":
                    reply = dict(type="welcome", proto=req["proto"], daemon="test", backend="pipewire")
                send(id=msg["id"], ok=reply)
                if req["type"] == "subscribe":
                    for consumers in (1, 0):
                        while not Path(f"listeners-{consumers}").exists():
                            time.sleep(0.05)
                        send(ev=dict(type="status", daemon_version="test", backend="pipewire",
                                     server="test", virtual_mic="test", virtual_mic_node="test",
                                     mic_muted=False, clips_muted=False, monitor_muted=False,
                                     levels=[], consumers=consumers, latency_ms=0, playing=[], warnings=[]))
