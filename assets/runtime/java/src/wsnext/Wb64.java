package wsnext;

/**
 * ws-next self-developed Base64 codec (standard alphabet, padded).
 *
 * Kept in the runtime so every module runs on JDK 6 through JDK 17 without
 * depending on {@code java.util.Base64} (JDK 8+) or {@code sun.misc.BASE64Decoder}.
 */
public final class Wb64 {

    private static final char[] ALPHABET =
            "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".toCharArray();
    private static final int[] DECODE = new int[256];

    static {
        for (int i = 0; i < 256; i++) {
            DECODE[i] = -1;
        }
        for (int i = 0; i < ALPHABET.length; i++) {
            DECODE[ALPHABET[i]] = i;
        }
    }

    private Wb64() {
    }

    public static String encodeToString(byte[] data) {
        if (data == null) {
            return "";
        }
        return new String(encode(data));
    }

    public static byte[] encode(byte[] data) {
        if (data == null) {
            return new byte[0];
        }
        int outLen = ((data.length + 2) / 3) * 4;
        byte[] out = new byte[outLen];
        int o = 0;
        for (int i = 0; i < data.length; i += 3) {
            int b0 = data[i] & 0xff;
            int b1 = i + 1 < data.length ? data[i + 1] & 0xff : 0;
            int b2 = i + 2 < data.length ? data[i + 2] & 0xff : 0;
            out[o++] = (byte) ALPHABET[b0 >> 2];
            out[o++] = (byte) ALPHABET[((b0 & 0x03) << 4) | (b1 >> 4)];
            out[o++] = (byte) (i + 1 < data.length ? ALPHABET[((b1 & 0x0f) << 2) | (b2 >> 6)] : '=');
            out[o++] = (byte) (i + 2 < data.length ? ALPHABET[b2 & 0x3f] : '=');
        }
        return out;
    }

    public static byte[] decode(String value) {
        if (value == null) {
            return new byte[0];
        }
        try {
            return decode(value.getBytes("UTF-8"));
        } catch (java.io.UnsupportedEncodingException e) {
            return decode(value.getBytes());
        }
    }

    public static byte[] decode(byte[] data) {
        if (data == null) {
            return new byte[0];
        }
        int cap = (data.length / 4) * 3 + 3;
        byte[] out = new byte[cap];
        int o = 0;
        int acc = 0;
        int bits = 0;
        for (int i = 0; i < data.length; i++) {
            int c = data[i] & 0xff;
            if (c == '=') {
                break;
            }
            if (c == ' ' || c == '\r' || c == '\n' || c == '\t') {
                continue;
            }
            int v = DECODE[c];
            if (v < 0) {
                throw new IllegalArgumentException("invalid base64 character: " + (char) c);
            }
            acc = (acc << 6) | v;
            bits += 6;
            if (bits >= 8) {
                bits -= 8;
                if (o == out.length) {
                    byte[] grown = new byte[out.length * 2 + 3];
                    System.arraycopy(out, 0, grown, 0, o);
                    out = grown;
                }
                out[o++] = (byte) ((acc >> bits) & 0xff);
            }
        }
        byte[] result = new byte[o];
        System.arraycopy(out, 0, result, 0, o);
        return result;
    }
}
