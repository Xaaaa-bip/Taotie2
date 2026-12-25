# -*- coding: utf-8 -*-
"""Embed or clear native helper + module assets in Java module sources.

By default (slim mode) the asset arrays between the markers are emptied: the runtime
driver uploads the real files once per server through the `asset` op (chunked, gzip),
so module class bytes stay small and no single request carries hundreds of KB.

Use `--inline` for local/offline builds that must be self-contained (no driver): the
native DLL is gzip+base64-embedded into NATIVE_B64 and the PE/.NET helper assets into
STUB64_B64 / STUB32_B64 / INVOKE64_B64 / INVOKE32_B64.
"""
import base64
import gzip
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DLL = ROOT / "assets/runtime/java/native/wsnext_native_x64.dll"
MOD_DIR = ROOT / "assets/runtime/java/src/wsnext/modules"
ASSET_DIR = ROOT / "assets/runtime/java/modassets"

CHUNK = 50000


def b64_chunks(data: bytes):
    b64 = base64.b64encode(gzip.compress(data, 9)).decode("ascii")
    return [b64[i:i + CHUNK] for i in range(0, len(b64), CHUNK)], len(b64)


def java_array(name: str, chunks) -> str:
    out = "    private static final String[] %s = new String[] {\n" % name
    for c in chunks:
        out += '        "' + c + '",\n'
    out += "    };"
    return out


def replace_block(text: str, begin: str, end: str, body: str) -> str:
    pattern = r"(%s).*?(%s)" % (re.escape(begin), re.escape(end))
    out, n = re.subn(pattern, lambda m: m.group(1) + "\n" + body + "\n    " + m.group(2),
                     text, flags=re.S)
    if n == 0:
        raise SystemExit("markers not found: %s" % begin)
    return out


def main() -> None:
    inline = "--inline" in sys.argv[1:]
    targets = ("BofModule.java", "ReflectiveDllModule.java", "TaskManagerModule.java",
               "ShellcodeModule.java", "TokenManagerModule.java")
    if inline:
        data = DLL.read_bytes()
        chunks, b64_len = b64_chunks(data)
        arr = java_array("NATIVE_B64", chunks)
    else:
        arr = java_array("NATIVE_B64", [""])

    for name in targets:
        p = MOD_DIR / name
        p.write_text(
            replace_block(p.read_text(encoding="utf-8"),
                          "/*__NATIVE_DLL_B64_START__*/", "/*__NATIVE_DLL_B64_END__*/", arr),
            encoding="utf-8",
        )

    sc_path = MOD_DIR / "ShellcodeModule.java"
    sc = sc_path.read_text(encoding="utf-8")
    keys = (
        ("STUB64_B64", "stub64.bin"),
        ("STUB32_B64", "stub32.bin"),
        ("INVOKE64_B64", "InvokeAssembly-64.exe"),
        ("INVOKE32_B64", "InvokeAssembly-32.exe"),
    )
    blocks = []
    total = 0
    for key, fname in keys:
        if inline:
            f = ASSET_DIR / fname
            if not f.is_file():
                raise SystemExit("missing mod asset: %s" % f)
            c, n = b64_chunks(f.read_bytes())
            total += n
        else:
            c = [""]
        blocks.append(java_array(key, c))
    sc_path.write_text(
        replace_block(sc, "/*__MODASSETS_B64_START__*/", "/*__MODASSETS_B64_END__*/",
                      "\n".join(blocks)),
        encoding="utf-8",
    )
    if inline:
        print("inline mode: embedded native dll (%d bytes, %d b64 chunks) and modassets (%d b64)"
              % (len(data), len(chunks), total))
    else:
        print("slim mode: asset arrays cleared; driver uploads assets via the `asset` op")


if __name__ == "__main__":
    main()