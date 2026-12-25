#!/usr/bin/env python3
"""Interop smoke test for the ws-next Java runtime (WSNP v1) on a local JVM.

Feeds a batch of JSON requests (one per line) to `java ... wsnext.WsRuntime` and checks
the responses. The first `call` for a module carries its class bytes; later calls omit them.
"""
import base64
import json
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "assets", "runtime", "java", "src")
CP = os.path.join(ROOT, "assets", "runtime", "java", "classes")


def ensure_compiled(force=False):
    loader_cls = os.path.join(CP, "zq7kx", "WsRuntime.class")
    if not force and os.path.exists(loader_cls):
        return
    os.makedirs(CP, exist_ok=True)
    java_files = []
    for dirpath, _, filenames in os.walk(SRC):
        for fn in sorted(filenames):
            if fn.endswith(".java"):
                java_files.append(os.path.join(dirpath, fn))
    if not java_files:
        raise RuntimeError("no .java sources found under " + SRC)
    # Self-developed runtime targets JDK 6 (classfile 50.0) so it loads on JDK 6-17.
    cmd = ["javac", "-encoding", "UTF-8", "-source", "1.6", "-target", "1.6", "-g:none", "-d", CP] + java_files
    proc = subprocess.run(cmd, capture_output=True, timeout=60)
    if proc.returncode != 0:
        raise RuntimeError("javac failed: " + proc.stderr.decode(errors="replace"))


def main():
    ensure_compiled(force="--rebuild" in sys.argv[1:])
    tmp = tempfile.mkdtemp(prefix="wsnext_java_")
    a_txt = os.path.join(tmp, "a.txt")

    def mod_hex(rel):
        with open(os.path.join(CP, rel), "rb") as f:
            return f.read().hex()

    requests = [
        {"v": 1, "id": "ping1", "op": "ping"},
        {"v": 1, "id": "c1", "op": "call", "module": "cmdexec", "method": "exec",
         "args": {"cmd": "echo hi"}, "className": "wsnext.modules.CmdExec",
         "data": mod_hex("zq7kx/modules/CmdExec.class")},
        {"v": 1, "id": "c2", "op": "call", "module": "cmdexec", "method": "exec", "args": {"cmd": "echo hello-wsnext"}},
        {"v": 1, "id": "ping2", "op": "ping"},
        {"v": 1, "id": "w", "op": "call", "module": "fileman", "method": "write",
         "args": {"path": a_txt, "data_b64": base64.b64encode(b"hello file").decode()},
         "className": "wsnext.modules.FileMan",
         "data": mod_hex("zq7kx/modules/FileMan.class")},
        {"v": 1, "id": "r", "op": "call", "module": "fileman", "method": "read", "args": {"path": a_txt}},
        {"v": 1, "id": "m", "op": "call", "module": "fileman", "method": "mkdir",
         "args": {"path": os.path.join(tmp, "sub")}},
        {"v": 1, "id": "ls", "op": "call", "module": "fileman", "method": "list", "args": {"path": tmp}},
        {"v": 1, "id": "d", "op": "call", "module": "fileman", "method": "delete", "args": {"path": a_txt}},
        {"v": 1, "id": "bad", "op": "nope"},
    ]
    payload = "\n".join(json.dumps(r) for r in requests) + "\n"
    proc = subprocess.run(
        ["java", "-cp", CP, "zq7kx.WsRuntime"],
        input=payload.encode("utf-8"),
        capture_output=True,
        timeout=60,
    )
    if proc.returncode != 0:
        raise RuntimeError("java failed: " + proc.stderr.decode(errors="replace"))
    lines = [l for l in proc.stdout.decode("utf-8").splitlines() if l.strip()]
    assert len(lines) == len(requests), (len(lines), lines)
    by_id = {r["id"]: r for r in (json.loads(l) for l in lines)}

    p1 = by_id["ping1"]
    assert p1["ok"] and "os" in p1["data"] and "hostname" in p1["data"], p1
    assert "modules" not in p1["data"] and "runtime" not in p1["data"], p1
    c1 = by_id["c1"]
    assert c1["ok"] and "hi" in c1["data"]["stdout"], c1
    c2 = by_id["c2"]
    assert c2["ok"] and "hello-wsnext" in c2["data"]["stdout"] and c2["data"]["exitCode"] == 0, c2
    assert by_id["ping2"]["ok"] and "modules" not in by_id["ping2"]["data"], by_id["ping2"]
    w = by_id["w"]
    assert w["ok"] and w["data"]["written"] == 10, w
    r = by_id["r"]
    assert r["ok"] and base64.b64decode(r["data"]["data_b64"]) == b"hello file", r
    m = by_id["m"]
    assert m["ok"] and m["data"]["ok"] is True, m
    ls = by_id["ls"]
    names = sorted(e["name"] for e in ls["data"]["entries"])
    assert names == ["a.txt", "sub"], names
    d = by_id["d"]
    assert d["ok"] and d["data"]["ok"] is True and not os.path.exists(a_txt), d
    bad = by_id["bad"]
    assert not bad["ok"] and bad["code"] == "BAD_OP", bad
    print("java runtime smoke OK:", len(lines), "requests")


if __name__ == "__main__":
    main()
