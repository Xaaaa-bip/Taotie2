#!/usr/bin/env python3
"""Smoke test for the wsnext ShellcodeModule on a local Windows x64 JVM (slim build).

The module classes no longer embed the native DLL or PE/.NET helper assets: the runtime
driver uploads them once per server through the `asset` op (chunked, gzip) and large
payloads are staged as memfiles. This script emulates that protocol directly against
`zq7kx.WsRuntime.dispatch` without starting Tomcat:

  1. upload wsnext_native_x64.dll + stub64/stub32 + InvokeAssembly-64/32 via `asset`
  2. call `shellcode.info` and verify asset-backed support flags
  3. run tiny raw shellcode in `local` mode
  4. stage a >64KB payload file as a memfile asset and run it via `memfile`
  5. verify invalid hex / truncated PE inputs fail cleanly

Usage: python scripts/test_shellcode_module.py
"""
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CP = os.path.join(ROOT, "assets", "runtime", "java", "classes")
TMP = os.path.join(tempfile.gettempdir(), "wsnext_sc_probe")

JAVA_SRC = r'''
import java.io.*;
import java.nio.file.*;
import java.util.*;
import java.util.zip.GZIPOutputStream;

public class ScProbe {
    static byte[] gzip(byte[] b) throws Exception {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        GZIPOutputStream gz = new GZIPOutputStream(bos);
        gz.write(b);
        gz.close();
        return bos.toByteArray();
    }
    static String b64(byte[] b) { return zq7kx.Wb64.encodeToString(b); }
    static Map<String, Object> call(String json) throws Exception {
        byte[] resp = zq7kx.WsRuntime.dispatch(json.getBytes("UTF-8"));
        return zq7kx.WsRuntime.Json.parseObject(new String(resp, "UTF-8"));
    }
    static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder(b.length * 2);
        for (byte x : b) sb.append(String.format("%02x", x & 0xff));
        return sb.toString();
    }
    static void uploadAsset(String path, String name) throws Exception {
        byte[] gz = gzip(Files.readAllBytes(Paths.get(path)));
        int chunk = 30000, off = 0;
        while (off < gz.length) {
            int end = Math.min(off + chunk, gz.length);
            boolean last = end >= gz.length;
            String req = "{\"v\":1,\"id\":\"asset\",\"op\":\"asset\",\"name\":\"" + name
                    + "\",\"chunk\":true,\"gz\":true,\"offset\":" + off + ",\"last\":" + last
                    + ",\"data\":\"" + b64(Arrays.copyOfRange(gz, off, end)) + "\"}";
            Map<String, Object> r = call(req);
            if (!Boolean.TRUE.equals(r.get("ok"))) throw new RuntimeException("asset failed: " + r);
            off = end;
            if (last) break;
        }
    }
    static String uploadMemfile(String path, String name) throws Exception {
        String req = "{\"v\":1,\"id\":\"asset\",\"op\":\"asset\",\"name\":\"" + name
                + "\",\"chunk\":true,\"gz\":false,\"fromPath\":\"" + path.replace("\\", "\\\\")
                + "\",\"offset\":0,\"last\":true,\"data\":\"\"}";
        Map<String, Object> r = call(req);
        if (!Boolean.TRUE.equals(r.get("ok"))) throw new RuntimeException("memfile failed: " + r);
        return name;
    }
    @SuppressWarnings("unchecked")
    static Map<String, Object> data(Map<String, Object> r) {
        return (Map<String, Object>) r.get("data");
    }

    public static void main(String[] a) throws Exception {
        String root = a[0];
        uploadAsset(root + "/assets/runtime/java/native/wsnext_native_x64.dll", "lib64.dat");
        String[] wireNames = new String[] {"s64.dat", "s32.dat", "i64.dat", "i32.dat"};
        String[] diskNames = new String[] {"stub64.bin", "stub32.bin", "InvokeAssembly-64.exe", "InvokeAssembly-32.exe"};
        for (int i = 0; i < wireNames.length; i++) {
            uploadAsset(root + "/assets/runtime/java/modassets/" + diskNames[i], wireNames[i]);
        }
        String cls = hex(Files.readAllBytes(Paths.get(root
                + "/assets/runtime/java/classes/zq7kx/modules/ShellcodeModule.class")));

        Map<String, Object> info = call("{\"v\":1,\"id\":\"i\",\"op\":\"call\",\"module\":\"shellcode\","
                + "\"method\":\"info\",\"args\":{},\"data\":\"" + cls + "\"}");
        Map<String, Object> d = data(info);
        System.out.println("INFO ok=" + info.get("ok") + " supported=" + d.get("supported")
                + " native=" + d.get("nativeLoaded")
                + " pe=" + d.get("supportsPeToShellcode") + " net=" + d.get("supportsDotnetToShellcode")
                + " pad=" + d.get("padLength") + " assets=" + d.get("assets"));

        Map<String, Object> small = call("{\"v\":1,\"id\":\"s\",\"op\":\"call\",\"module\":\"shellcode\","
                + "\"method\":\"local\",\"args\":{\"shellcodeHex\":\"C3\",\"waitMs\":200}}");
        System.out.println("SMALL ok=" + small.get("ok") + " success=" + data(small).get("success"));

        byte[] big = new byte[120 * 1024];
        Arrays.fill(big, (byte) 0x90);
        big[0] = (byte) 0xC3;
        Path tmp = Files.createTempFile("wsnext_stage_", ".bin");
        Files.write(tmp, big);
        String mem = uploadMemfile(tmp.toString(), "mem://wsnext_upload_probe");
        Files.deleteIfExists(tmp);
        Map<String, Object> mr = call("{\"v\":1,\"id\":\"m\",\"op\":\"call\",\"module\":\"shellcode\","
                + "\"method\":\"local\",\"args\":{\"memfile\":\"" + mem + "\",\"waitMs\":200}}");
        Map<String, Object> md = data(mr);
        System.out.println("MEM ok=" + mr.get("ok") + " success=" + md.get("success")
                + " size=" + md.get("shellcodeSize"));

        // After a memfile is consumed a second call must fail cleanly.
        Map<String, Object> again = call("{\"v\":1,\"id\":\"m2\",\"op\":\"call\",\"module\":\"shellcode\","
                + "\"method\":\"local\",\"args\":{\"memfile\":\"" + mem + "\"}}");
        System.out.println("MEM_AGAIN success=" + data(again).get("success"));

        Map<String, Object> bad = call("{\"v\":1,\"id\":\"b\",\"op\":\"call\",\"module\":\"shellcode\","
                + "\"method\":\"run\",\"args\":{\"shellcodeHex\":\"MZ-not-hex\"}}");
        System.out.println("BAD success=" + data(bad).get("success"));

        Map<String, Object> badpe = call("{\"v\":1,\"id\":\"p\",\"op\":\"call\",\"module\":\"shellcode\","
                + "\"method\":\"peToShellcode\",\"args\":{\"peBase64\":\"TVoAAQAA\"}}");
        System.out.println("BADPE success=" + data(badpe).get("success"));
    }
}
'''


def main():
    if os.path.isdir(TMP):
        shutil.rmtree(TMP, ignore_errors=True)
    os.makedirs(TMP, exist_ok=True)
    src = os.path.join(TMP, "ScProbe.java")
    with open(src, "w", encoding="utf-8") as f:
        f.write(JAVA_SRC)
    java_home = os.environ.get("JAVA_HOME", r"C:\Program Files\Java\jdk-1.8")
    javac = os.path.join(java_home, "bin", "javac.exe")
    java = os.path.join(java_home, "bin", "java.exe")
    subprocess.run([javac, "-encoding", "UTF-8", "-cp", CP, "-d", TMP, src], check=True)
    proc = subprocess.run([java, "-cp", CP + os.pathsep + TMP, "ScProbe", ROOT],
                          capture_output=True, timeout=180)
    out = proc.stdout.decode("utf-8", errors="replace")
    err = proc.stderr.decode("utf-8", errors="replace")
    if proc.returncode != 0:
        print(err)
        sys.exit(proc.returncode)
    print(out.strip())
    assert "INFO ok=true supported=true native=true pe=true net=true pad=533504" in out, out
    assert "lib64.dat" in out, out
    assert "SMALL ok=true success=true" in out, out
    assert "MEM ok=true success=true size=122880" in out, out
    assert "MEM_AGAIN success=false" in out, out
    assert "BAD success=false" in out, out
    assert "BADPE success=false" in out, out
    print("shellcode module smoke OK")


if __name__ == "__main__":
    main()
