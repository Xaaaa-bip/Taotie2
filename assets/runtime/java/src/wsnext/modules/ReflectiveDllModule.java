package zq7kx.modules;

import java.util.LinkedHashMap;
import java.util.Map;

/**
 * ws-next runtime module: PE64 reflective DLL loading (in-memory map, relocations, imports,
 * DllMain attach) plus optional `string_string_cdecl` export invocation.
 *
 * The self-developed JNI helper (embedded gzip+base64) performs the mapping inside the JVM
 * process; only Windows x64 JVMs are supported.
 */
public class ReflectiveDllModule {

    private static final Object LOCK = new Object();
    private static boolean nativeTried = false;
    private static String nativeError = "";

    /*__NATIVE_DLL_B64_START__*/
    private static final String[] NATIVE_B64 = new String[] {
        "",
    };
    /*__NATIVE_DLL_B64_END__*/

    private static native Object[] runReflectiveDllNative(byte[] dll, String exportName, String args);

    private static boolean isWindowsX64() {
        String os = System.getProperty("os.name", "").toLowerCase();
        String arch = System.getProperty("os.arch", "").toLowerCase();
        return os.contains("windows") && (arch.equals("amd64") || arch.equals("x86_64"));
    }

    private static synchronized void ensureNative() {
        if (nativeTried) {
            if (nativeError.length() > 0) throw new IllegalStateException(nativeError);
            return;
        }
        nativeTried = true;
        try {
            if (!isWindowsX64()) {
                throw new IllegalStateException("reflective DLL loader requires Windows x64 JVM (current: "
                        + System.getProperty("os.name", "") + "/" + System.getProperty("os.arch", "") + ")");
            }
            byte[] dll = loadNativeAsset();
            java.io.File f = java.io.File.createTempFile("zq7kx_refl_", ".dll");
            f.deleteOnExit();
            java.io.FileOutputStream fos = new java.io.FileOutputStream(f);
            fos.write(dll);
            fos.close();
            System.load(f.getAbsolutePath());
        } catch (Throwable t) {
            nativeError = "native reflective DLL helper load failed: " + t;
            throw new IllegalStateException(nativeError);
        }
    }

    private static byte[] loadNativeAsset() throws Exception {
        byte[] shared = zq7kx.WsRuntime.asset("lib64.dat");
        if (shared != null && shared.length > 0) {
            return shared;
        }
        String b64 = NATIVE_B64.length == 1 ? NATIVE_B64[0] : joinChunks();
        byte[] packed = zq7kx.Wb64.decode(b64);
        java.util.zip.GZIPInputStream gis = new java.util.zip.GZIPInputStream(
                new java.io.ByteArrayInputStream(packed));
        java.io.ByteArrayOutputStream bos = new java.io.ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = gis.read(buf)) != -1) {
            if (n > 0) bos.write(buf, 0, n);
        }
        gis.close();
        return bos.toByteArray();
    }

    private static String joinChunks() {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < NATIVE_B64.length; i++) sb.append(NATIVE_B64[i]);
        return sb.toString();
    }

    public Object info(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        boolean supported = isWindowsX64();
        out.put("success", Boolean.TRUE);
        out.put("module", "reflective_dll");
        out.put("typeName", "ReflectiveDllModule");
        out.put("processArch", System.getProperty("os.arch", ""));
        out.put("supports", new String[] {"run", "inject", "load", "execute", "info"});
        out.put("supported", Boolean.valueOf(supported));
        out.put("signatures", new String[] {"string_string_cdecl"});
        if (!supported) {
            out.put("reason", "reflective DLL loader requires Windows x64 JVM");
        } else {
            out.put("reason", "PE64 in-memory map + DllMain attach; optional export call");
        }
        return out;
    }

    public Object run(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        String exportName = "";
        String signature = "string_string_cdecl";
        int dllSize = 0;
        try {
            ensureNative();
            byte[] dll = parseDllBytes(args);
            dllSize = dll.length;
            exportName = strArg(args, new String[] {"exportName", "export", "functionName", "entry"}, "");
            if (exportName == null) exportName = "";
            exportName = exportName.trim();
            signature = strArg(args, new String[] {"signature"}, "string_string_cdecl");
            String argsText = strArg(args, new String[] {"args", "argsText", "argText"}, "");
            if (argsText == null) argsText = "";
            if (!"string_string_cdecl".equalsIgnoreCase(signature)) {
                throw new IllegalArgumentException("reflective_dll only supports signature string_string_cdecl");
            }
            Object[] r;
            synchronized (LOCK) {
                r = runReflectiveDllNative(dll, exportName, argsText);
            }
            boolean ok = r != null && r.length > 0 && Boolean.TRUE.equals(r[0]);
            byte[] outBytes = r != null && r.length > 1 ? (byte[]) r[1] : null;
            String err = r != null && r.length > 2 && r[2] != null ? (String) r[2] : "";
            String text = outBytes != null && outBytes.length > 0 ? new String(outBytes, "UTF-8") : "";
            out.put("success", Boolean.valueOf(ok));
            out.put("dllSize", Integer.valueOf(dllSize));
            out.put("exportName", exportName);
            out.put("signature", signature);
            out.put("log", text);
            out.put("returnText", text);
            if (!ok) {
                out.put("error", err.length() > 0 ? err : "reflective DLL load failed");
            }
        } catch (Throwable t) {
            out.put("success", Boolean.FALSE);
            out.put("dllSize", Integer.valueOf(dllSize));
            out.put("exportName", exportName);
            out.put("signature", signature);
            out.put("log", "");
            out.put("returnText", "");
            out.put("error", String.valueOf(t.getMessage()));
        }
        return out;
    }

    public Object execute(Map args) {
        return run(args);
    }

    public Object inject(Map args) {
        return run(args);
    }

    public Object load(Map args) {
        return run(args);
    }

    private static byte[] parseDllBytes(Map args) throws Exception {
        if (args == null) throw new IllegalArgumentException("dllBase64 is required");
        String[] keys = {"dllBase64", "dataBase64", "dllBytes", "data", "moduleBase64", "bytes"};
        for (int i = 0; i < keys.length; i++) {
            Object v = args.get(keys[i]);
            if (v instanceof String && ((String) v).trim().length() > 0) {
                byte[] b = zq7kx.Wb64.decode(((String) v).replaceAll("\\s+", ""));
                if (b != null && b.length > 0) return b;
            }
        }
        throw new IllegalArgumentException("dllBase64 is required");
    }

    private static String strArg(Map args, String[] keys, String def) {
        if (args == null) return def;
        for (int i = 0; i < keys.length; i++) {
            Object v = args.get(keys[i]);
            if (v != null && String.valueOf(v).length() > 0) return String.valueOf(v);
        }
        return def;
    }
}
