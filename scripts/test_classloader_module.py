#!/usr/bin/env python3
"""Smoke test for the wsnext ClassLoaderModule on a local JVM.

Exercises the protocol path directly against zq7kx.WsRuntime.dispatch (no Tomcat):
  define .class -> invoke static/instance methods -> capture stdout -> positional args
  -> invoke with auto-define bytes -> loadJar -> error handling.

Usage: python scripts/test_classloader_module.py
"""
import base64
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CP = os.path.join(ROOT, "assets", "runtime", "java", "classes")
TMP = os.path.join(tempfile.gettempdir(), "wsnext_cl_probe")

GREETER_SRC = r'''
package demo;
import java.util.Arrays;
public class Greeter {
    public static String run(String name) {
        System.out.println("hello " + name);
        return "greet:" + name;
    }
    public static int add(int a, int b) { return a + b; }
    public static void main(String[] argv) {
        System.out.println("main-args:" + Arrays.toString(argv));
    }
}
'''

CALC_SRC = r'''
package demo;
public class Calculator {
    public String run(String x) {
        System.out.println("calc " + x);
        return "calc:" + x;
    }
}
'''

PROBE_SRC = r'''
import java.nio.file.*;
import java.util.*;

public class ClProbe {
    static String b64(byte[] b) { return zq7kx.Wb64.encodeToString(b); }
    static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder(b.length * 2);
        for (byte x : b) sb.append(String.format("%02x", x & 0xff));
        return sb.toString();
    }
    @SuppressWarnings("unchecked")
    static Map<String, Object> call(String json) throws Exception {
        byte[] resp = zq7kx.WsRuntime.dispatch(json.getBytes("UTF-8"));
        Map<String, Object> env = zq7kx.WsRuntime.Json.parseObject(new String(resp, "UTF-8"));
        if (!Boolean.TRUE.equals(env.get("ok"))) {
            throw new RuntimeException("dispatch failed: " + env);
        }
        return (Map<String, Object>) env.get("data");
    }
    static String q(String s) { return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\""; }
    public static void main(String[] a) throws Exception {
        String root = a[0];
        String work = a[1];
        byte[] modCls = Files.readAllBytes(Paths.get(root,
                "assets/runtime/java/classes/zq7kx/modules/ClassLoaderModule.class"));
        String modHex = hex(modCls);
        byte[] greeter = Files.readAllBytes(Paths.get(work, "demo/Greeter.class"));
        byte[] calc = Files.readAllBytes(Paths.get(work, "demo/Calculator.class"));
        byte[] jar = Files.readAllBytes(Paths.get(work, "demo.jar"));

        Map<String, Object> r = call("{\"v\":1,\"id\":\"d\",\"op\":\"call\",\"module\":\"classloader\","
                + "\"method\":\"define\",\"args\":{\"className\":\"demo.Greeter\",\"classBase64\":\""
                + b64(greeter) + "\"},\"data\":\"" + modHex + "\"}");
        System.out.println("DEFINE success=" + r.get("success") + " class=" + r.get("className"));

        r = call("{\"v\":1,\"id\":\"i\",\"op\":\"call\",\"module\":\"classloader\","
                + "\"method\":\"invoke\",\"args\":{\"className\":\"demo.Greeter\",\"method\":\"run\","
                + "\"args\":{\"arg\":\"wsnext\"}}}");
        System.out.println("INVOKE success=" + r.get("success") + " result=" + r.get("resultText")
                + " out=" + String.valueOf(r.get("output")).replace("\n", "|"));

        r = call("{\"v\":1,\"id\":\"a\",\"op\":\"call\",\"module\":\"classloader\","
                + "\"method\":\"invoke\",\"args\":{\"loaderId\":\"auto\",\"className\":\"demo.Calculator\","
                + "\"method\":\"run\",\"args\":{\"arg\":\"x\"},\"classBase64\":\"" + b64(calc) + "\"}}");
        System.out.println("AUTO success=" + r.get("success") + " result=" + r.get("resultText")
                + " loaded=" + r.get("loaded"));

        r = call("{\"v\":1,\"id\":\"p\",\"op\":\"call\",\"module\":\"classloader\","
                + "\"method\":\"invoke\",\"args\":{\"className\":\"demo.Greeter\",\"method\":\"add\","
                + "\"args\":{\"0\":2,\"1\":3}}}");
        System.out.println("POS success=" + r.get("success") + " result=" + r.get("resultText"));

        r = call("{\"v\":1,\"id\":\"m\",\"op\":\"call\",\"module\":\"classloader\","
                + "\"method\":\"invoke\",\"args\":{\"className\":\"demo.Greeter\",\"method\":\"main\","
                + "\"args\":{\"args\":\"a b\"}}}");
        System.out.println("MAIN success=" + r.get("success") + " out="
                + String.valueOf(r.get("output")).replace("\n", "|"));

        r = call("{\"v\":1,\"id\":\"j\",\"op\":\"call\",\"module\":\"classloader\","
                + "\"method\":\"loadJar\",\"args\":{\"loaderId\":\"jar1\",\"jarBase64\":\""
                + b64(jar) + "\"}}");
        System.out.println("JAR success=" + r.get("success") + " count=" + r.get("count"));
        r = call("{\"v\":1,\"id\":\"j2\",\"op\":\"call\",\"module\":\"classloader\","
                + "\"method\":\"invoke\",\"args\":{\"loaderId\":\"jar1\",\"className\":\"demo.Greeter\","
                + "\"method\":\"run\",\"args\":{\"arg\":\"jar\"}}}");
        System.out.println("JARINVOKE success=" + r.get("success") + " result=" + r.get("resultText"));

        r = call("{\"v\":1,\"id\":\"e\",\"op\":\"call\",\"module\":\"classloader\","
                + "\"method\":\"invoke\",\"args\":{\"className\":\"no.SuchClass\",\"method\":\"run\"}}");
        System.out.println("MISS success=" + r.get("success") + " msg=" + r.get("message"));
    }
}
'''


def main():
    if os.path.isdir(TMP):
        shutil.rmtree(TMP, ignore_errors=True)
    os.makedirs(os.path.join(TMP, "src", "demo"), exist_ok=True)
    os.makedirs(os.path.join(TMP, "probe"), exist_ok=True)
    with open(os.path.join(TMP, "src", "demo", "Greeter.java"), "w", encoding="utf-8") as f:
        f.write(GREETER_SRC)
    with open(os.path.join(TMP, "src", "demo", "Calculator.java"), "w", encoding="utf-8") as f:
        f.write(CALC_SRC)
    with open(os.path.join(TMP, "ClProbe.java"), "w", encoding="utf-8") as f:
        f.write(PROBE_SRC)
    java_home = os.environ.get("JAVA_HOME", r"C:\Program Files\Java\jdk-1.8")
    javac = os.path.join(java_home, "bin", "javac.exe")
    java = os.path.join(java_home, "bin", "java.exe")
    subprocess.run(
        [javac, "-encoding", "UTF-8", "-d", TMP,
         os.path.join(TMP, "src", "demo", "Greeter.java"),
         os.path.join(TMP, "src", "demo", "Calculator.java")],
        check=True,
    )
    with zipfile.ZipFile(os.path.join(TMP, "demo.jar"), "w") as zf:
        zf.write(os.path.join(TMP, "demo", "Greeter.class"), "demo/Greeter.class")
        zf.write(os.path.join(TMP, "demo", "Calculator.class"), "demo/Calculator.class")
    subprocess.run(
        [javac, "-encoding", "UTF-8", "-cp", CP, "-d", os.path.join(TMP, "probe"),
         os.path.join(TMP, "ClProbe.java")],
        check=True,
    )
    proc = subprocess.run(
        [java, "-cp", CP + os.pathsep + os.path.join(TMP, "probe"), "ClProbe", ROOT, TMP],
        capture_output=True,
        timeout=120,
    )
    out = proc.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n").replace("\r", "")
    err = proc.stderr.decode("utf-8", errors="replace")
    if proc.returncode != 0:
        print(err)
        sys.exit(proc.returncode)
    print(out.strip())
    assert "DEFINE success=true class=demo.Greeter" in out, out
    assert "INVOKE success=true result=greet:wsnext out=hello wsnext|" in out, out
    assert "AUTO success=true result=calc:x loaded=demo.Calculator" in out, out
    assert "POS success=true result=5" in out, out
    assert "MAIN success=true out=main-args:[a, b]|" in out, out
    assert "JAR success=true count=2" in out, out
    assert "JARINVOKE success=true result=greet:jar" in out, out
    assert "MISS success=false" in out, out
    print("classloader module smoke OK")


if __name__ == "__main__":
    main()
