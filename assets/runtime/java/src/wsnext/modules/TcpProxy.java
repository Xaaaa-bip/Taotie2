package wsnext.modules;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** ws-next runtime module: tcp proxy / tunnel channels. */
public class TcpProxy {

    private static final Map<String, Socket> CHANNELS = new LinkedHashMap<String, Socket>();
    private static int counter = 0;

    public Object connect(Map args) {
        String host = args.get("host") == null ? "" : String.valueOf(args.get("host")).trim();
        int port = args.get("port") == null ? 0 : Integer.parseInt(String.valueOf(args.get("port")));
        int timeout = args.get("timeout") == null ? 10000 : Integer.parseInt(String.valueOf(args.get("timeout")));
        boolean tls = Boolean.parseBoolean(String.valueOf(args.get("tls")));
        if (host.length() == 0 || port <= 0) {
            return error("connect", "host and port are required");
        }
        try {
            Socket s = new Socket();
            s.connect(new InetSocketAddress(host, port), timeout);
            s.setSoTimeout(timeout);
            s.setTcpNoDelay(true);
            if (tls) {
                throw new IllegalArgumentException("tls not supported in wsnext runtime");
            }
            String id;
            synchronized (CHANNELS) {
                counter++;
                id = "ch" + counter;
                CHANNELS.put(id, s);
            }
            Map<String, Object> out = new LinkedHashMap<String, Object>();
            out.put("success", Boolean.TRUE);
            out.put("channelId", id);
            return out;
        } catch (Throwable t) {
            return error("connect", host + ":" + port + " - " + t);
        }
    }

    public Object send(Map args) {
        String id = str(args.get("channelId"));
        Socket s = channel(id);
        if (s == null) {
            return error("send", "channel not found: " + id);
        }
        try {
            byte[] data = wsnext.Wb64.decode(str(args.get("data")));
            OutputStream os = s.getOutputStream();
            os.write(data);
            os.flush();
            Map<String, Object> out = new LinkedHashMap<String, Object>();
            out.put("success", Boolean.TRUE);
            out.put("bytesSent", Integer.valueOf(data.length));
            return out;
        } catch (Throwable t) {
            closeQuietly(id);
            return error("send", String.valueOf(t));
        }
    }

    public Object recv(Map args) {
        String id = str(args.get("channelId"));
        int timeout = args.get("timeout") == null ? 5000 : Integer.parseInt(String.valueOf(args.get("timeout")));
        int maxBytes = args.get("maxBytes") == null ? 65536 : Integer.parseInt(String.valueOf(args.get("maxBytes")));
        Socket s = channel(id);
        if (s == null) {
            return error("recv", "channel not found: " + id);
        }
        try {
            s.setSoTimeout(timeout);
            InputStream in = s.getInputStream();
            int limit = Math.min(maxBytes, 262144);
            byte[] buf = new byte[limit];
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            boolean eof = false;
            int total = 0;
            while (total < maxBytes) {
                int want = Math.min(buf.length, maxBytes - total);
                int n;
                try {
                    n = in.read(buf, 0, want);
                } catch (SocketTimeoutException te) {
                    break;
                }
                if (n < 0) {
                    eof = true;
                    break;
                }
                if (n == 0) {
                    break;
                }
                bos.write(buf, 0, n);
                total += n;
            }
            Map<String, Object> out = new LinkedHashMap<String, Object>();
            out.put("success", Boolean.TRUE);
            out.put("data", wsnext.Wb64.encodeToString(bos.toByteArray()));
            out.put("bytesRead", Integer.valueOf(total));
            out.put("eof", Boolean.valueOf(eof));
            return out;
        } catch (Throwable t) {
            closeQuietly(id);
            return error("recv", String.valueOf(t));
        }
    }

    public Object exchange(Map args) {
        return recv(args);
    }

    public Object close(Map args) {
        closeQuietly(str(args.get("channelId")));
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        return out;
    }

    public Object list(Map args) {
        List<Object> ids = new ArrayList<Object>();
        synchronized (CHANNELS) {
            ids.addAll(CHANNELS.keySet());
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("channels", ids);
        return out;
    }

    private static Socket channel(String id) {
        synchronized (CHANNELS) {
            return CHANNELS.get(id);
        }
    }

    private static void closeQuietly(String id) {
        Socket s;
        synchronized (CHANNELS) {
            s = CHANNELS.remove(id);
        }
        if (s != null) {
            try {
                s.close();
            } catch (Throwable ignore) {
            }
        }
    }

    private static String str(Object o) {
        return o == null ? "" : String.valueOf(o);
    }

    private static Map<String, Object> error(String op, String message) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.FALSE);
        Map<String, Object> err = new LinkedHashMap<String, Object>();
        err.put("code", "io_error");
        err.put("message", message);
        err.put("operation", op);
        out.put("error", err);
        return out;
    }
}
