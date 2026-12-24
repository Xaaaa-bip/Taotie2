# -*- coding: utf-8 -*-
"""Embed assets/runtime/java/native/wsnext_native_x64.dll (gzip+base64) into the Java
module sources (between __NATIVE_DLL_B64_START__ / __NATIVE_DLL_B64_END__ markers)."""
import base64
import gzip
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DLL = ROOT / "assets/runtime/java/native/wsnext_native_x64.dll"
MOD_DIR = ROOT / "assets/runtime/java/src/wsnext/modules"

def main() -> None:
    data = DLL.read_bytes()
    b64 = base64.b64encode(gzip.compress(data, 9)).decode("ascii")
    chunks = [b64[i:i + 50000] for i in range(0, len(b64), 50000)]
    arr = "    private static final String[] NATIVE_B64 = new String[] {\n"
    for c in chunks:
        arr += '        "' + c + '",\n'
    arr += "    };"
    for name in ("BofModule.java", "ReflectiveDllModule.java", "TaskManagerModule.java"):
        p = MOD_DIR / name
        s = p.read_text(encoding="utf-8")
        s2 = re.sub(
            r"(/\*__NATIVE_DLL_B64_START__\*/).*?(/\*__NATIVE_DLL_B64_END__\*/)",
            lambda m: m.group(1) + "\n" + arr + "\n    " + m.group(2),
            s,
            flags=re.S,
        )
        if s2 == s:
            raise SystemExit(f"markers not found in {name}")
        p.write_text(s2, encoding="utf-8")
    print(f"embedded {len(data)} bytes (gzip+base64 {len(b64)}, {len(chunks)} chunks)")

if __name__ == "__main__":
    main()
