// ws-next Oracle database-shell Java loader.
// Compiled inside the Oracle database JVM (OJVM) via CREATE OR REPLACE AND
// COMPILE JAVA SOURCE. Uses only Java 5 / java.sql.Blob APIs so it works on
// older OJVM versions (10g R2 / 11g / 12c / 19c / 21c).
// The loader receives the WSN1 bootstrap frame + WSNP v1 JSON requests in a
// BLOB, defines the ws-next Java runtime classes in a private ClassLoader, and
// dispatches through the WsDispatchBridge class using virtual equals() calls
// (no reflection / MethodHandle dependency).
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.sql.Blob;
import java.sql.SQLException;
import java.util.zip.GZIPInputStream;

public class WsOracleDbShell {
    private static Class BRIDGE_CLASS;
    private static Object BRIDGE;
    private static ClassLoader LOADER;

    private static final java.security.ProtectionDomain ALL_DOMAIN = createAllDomain();

    private static java.security.ProtectionDomain createAllDomain() {
        java.security.Permissions perms = new java.security.Permissions();
        perms.add(new java.security.AllPermission());
        return new java.security.ProtectionDomain(
                new java.security.CodeSource(null, (java.security.cert.Certificate[]) null), perms);
    }

    static final class L extends ClassLoader {
        L(ClassLoader parent) {
            super(parent);
        }

        Class define(byte[] bytes) {
            // Give dynamically defined runtime classes full permissions; otherwise
            // Oracle JVM sandboxes them and module IO/exec/reflection calls fail.
            return defineClass(null, bytes, 0, bytes.length, ALL_DOMAIN);
        }
    }

    private static byte[] gunzip(byte[] data) throws Exception {
        if (data == null || data.length < 2 || (data[0] & 0xff) != 0x1f || (data[1] & 0xff) != 0x8b) {
            return data;
        }
        GZIPInputStream in = new GZIPInputStream(new ByteArrayInputStream(data));
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        try {
            while ((n = in.read(buf)) != -1) {
                if (n > 0) {
                    out.write(buf, 0, n);
                }
            }
        } finally {
            try {
                in.close();
            } catch (Throwable ignore) {
            }
        }
        return out.toByteArray();
    }

    private static int readInt(byte[] data, int off) {
        return ((data[off] & 0xff) << 24)
                | ((data[off + 1] & 0xff) << 16)
                | ((data[off + 2] & 0xff) << 8)
                | (data[off + 3] & 0xff);
    }

    private static byte[] error(String message) {
        String m = message == null ? "" : message;
        StringBuilder sb = new StringBuilder(m.length() + 16);
        for (int i = 0; i < m.length(); i++) {
            char c = m.charAt(i);
            if (c == '"' || c == '\\') {
                sb.append('\\').append(c);
            } else if (c == '\n') {
                sb.append("\\n");
            } else if (c == '\r') {
                sb.append("\\r");
            } else if (c == '\t') {
                sb.append("\\t");
            } else if (c < 0x20) {
                sb.append(' ');
            } else {
                sb.append(c);
            }
        }
        try {
            return ("{\"v\":1,\"id\":null,\"ok\":false,\"code\":\"INTERNAL\",\"err\":\"" + sb.toString() + "\"}")
                    .getBytes("UTF-8");
        } catch (Exception e) {
            return new byte[] { 0x7b, 0x7d };
        }
    }

    /** Drop the cached runtime classes (also callable from SQL for diagnostics). */
    public static synchronized void reset() {
        BRIDGE_CLASS = null;
        BRIDGE = null;
        LOADER = null;
    }

    /**
     * Detect a WSN1 bootstrap frame and return the offset of the trailing JSON
     * payload, or -1 when the input is a plain JSON request.
     */
    private static int framePayloadOffset(byte[] data) {
        if (data == null || data.length < 12 || data[0] == '{') {
            return -1;
        }
        int count = readInt(data, 4);
        if (count <= 0 || count > 64) {
            return -1;
        }
        int off = 8;
        for (int i = 0; i < count; i++) {
            if (off + 4 > data.length) {
                return -1;
            }
            int nameLen = readInt(data, off);
            off += 4;
            if (nameLen < 0 || nameLen > 256 || off + nameLen + 4 > data.length) {
                return -1;
            }
            off += nameLen;
            int codeLen = readInt(data, off);
            off += 4;
            if (codeLen < 0 || off + codeLen > data.length) {
                return -1;
            }
            off += codeLen;
        }
        if (off + 2 > data.length || data[off] != '{') {
            return -1;
        }
        return off;
    }

    private static void ensureRuntime(byte[] data, int payloadOff) throws Exception {
        int count = readInt(data, 4);
        int off = 8;
        L loader = new L(WsOracleDbShell.class.getClassLoader());
        for (int i = 0; i < count; i++) {
            int nameLen = readInt(data, off);
            off += 4 + nameLen;
            int codeLen = readInt(data, off);
            off += 4;
            byte[] raw = new byte[codeLen];
            System.arraycopy(data, off, raw, 0, codeLen);
            off += codeLen;
            loader.define(gunzip(raw));
        }
        BRIDGE_CLASS = loader.loadClass("zq7kx.WsDispatchBridge");
        BRIDGE = BRIDGE_CLASS.newInstance();
        LOADER = loader;
    }

    public static synchronized byte[] call(byte[] input) {
        if (input == null) {
            input = new byte[0];
        }
        try {
            int payloadOff = framePayloadOffset(input);
            if (payloadOff >= 0) {
                // A fresh driver session (or updated client payloads) sent a bootstrap
                // frame: reload the runtime classes so upgrades take effect immediately.
                BRIDGE_CLASS = null;
                BRIDGE = null;
                LOADER = null;
                ensureRuntime(input, payloadOff);
            } else if (BRIDGE_CLASS == null) {
                // An empty reply tells the ws-next driver to resend the WSN1 bootstrap frame.
                return new byte[0];
            }
            int start = payloadOff >= 0 ? payloadOff : 0;
            byte[] payload = new byte[input.length - start];
            System.arraycopy(input, start, payload, 0, payload.length);
            Object bridge = BRIDGE;
            if (bridge == null) {
                bridge = BRIDGE_CLASS.newInstance();
                BRIDGE = bridge;
            }
            bridge.equals(payload);
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            bridge.equals(out);
            return out.toByteArray();
        } catch (Throwable t) {
            Throwable cur = t;
            while (cur.getCause() != null && cur.getCause() != cur) {
                cur = cur.getCause();
            }
            return error(cur.getClass().getSimpleName() + ": " + cur.getMessage());
        }
    }

    /**
     * PL/SQL entry point: runs the WSNP request stored in the input BLOB and writes
     * the response back into the same BLOB (no temp LOB / server-side JDBC needed).
     */
    public static Blob callBlob(Blob blob) throws SQLException {
        byte[] input;
        try {
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            InputStream in = blob.getBinaryStream();
            byte[] buf = new byte[8192];
            int n;
            try {
                while ((n = in.read(buf)) != -1) {
                    if (n > 0) {
                        bos.write(buf, 0, n);
                    }
                }
            } finally {
                try {
                    in.close();
                } catch (Throwable ignore) {
                }
            }
            input = bos.toByteArray();
        } catch (Throwable t) {
            byte[] err = error("read request blob failed: " + t.getClass().getSimpleName() + ": " + t.getMessage());
            blob.setBytes(1, err);
            blob.truncate(err.length);
            return blob;
        }
        byte[] response = call(input);
        if (response == null) {
            response = new byte[0];
        }
        if (response.length > 0) {
            blob.setBytes(1, response);
        }
        blob.truncate(response.length);
        return blob;
    }
}
