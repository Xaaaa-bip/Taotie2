package zq7kx.modules;

import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * ws-next runtime module: pure-Java SOCKS5 proxy (no-auth, CONNECT) bound on the target
 * host for pivoting into networks reachable from the target.
 *
 * Single-class constraint: the WSNP module loader defines exactly one class per module,
 * so all thread bodies are instances of this class (mode 1 = accept loop, 2 = client
 * handshake/relay, 3 = one-way copy worker) - no anonymous or nested classes.
 */
public class Socks5Module implements Runnable {

    private static final Map<Integer, Socks5Module> SERVERS = new LinkedHashMap<Integer, Socks5Module>();

    private static final int MODE_ACCEPT = 1;
    private static final int MODE_CLIENT = 2;
    private static final int MODE_COPY = 3;

    private int mode = MODE_ACCEPT;
    private Socket sockA = null;
    private Socket sockB = null;
    private Socket copyFrom = null;
    private Socket copyTo = null;

    /* per-instance server state (populated on `start`) */
    private volatile String bind = "";
    private volatile int port = 0;
    private volatile ServerSocket server = null;
    private volatile boolean running = false;
    private final AtomicInteger active = new AtomicInteger();
    private final List<Socket> sockets = new ArrayList<Socket>();

    public Object info(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("module", "socks5");
        out.put("typeName", "Socks5Module");
        out.put("supports", new String[] {"info", "start", "stop", "status", "list"});
        out.put("auth", "no-auth");
        out.put("command", "CONNECT");
        return out;
    }

    public Object start(Map args) throws IOException {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        int p = intArg(args, "port", 0);
        if (p <= 0 || p > 65535) throw new IllegalArgumentException("port is required (1..65535)");
        String b = strArg(args, "bind", "0.0.0.0");
        synchronized (SERVERS) {
            if (SERVERS.containsKey(Integer.valueOf(p))) {
                throw new IllegalStateException("socks5 already listening on port " + p);
            }
            Socks5Module srv = new Socks5Module();
            srv.bind = b;
            srv.port = p;
            srv.server = new ServerSocket();
            srv.server.setReuseAddress(true);
            srv.server.bind(new InetSocketAddress(b, p));
            srv.running = true;
            Thread t = new Thread(srv, "zq7kx-socks5-" + p);
            t.setDaemon(true);
            t.start();
            SERVERS.put(Integer.valueOf(p), srv);
            out.put("success", Boolean.TRUE);
            out.put("bind", b);
            out.put("port", Integer.valueOf(p));
            out.put("listen", b + ":" + p);
        }
        return out;
    }

    public Object stop(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        int p = intArg(args, "port", 0);
        synchronized (SERVERS) {
            Socks5Module srv = null;
            if (p > 0) {
                srv = SERVERS.remove(Integer.valueOf(p));
            } else if (!SERVERS.isEmpty()) {
                Integer first = SERVERS.keySet().iterator().next();
                srv = SERVERS.remove(first);
                p = first.intValue();
            }
            if (srv == null) {
                out.put("success", Boolean.FALSE);
                out.put("error", "no socks5 server running" + (p > 0 ? " on port " + p : ""));
                return out;
            }
            srv.shutdown();
            out.put("success", Boolean.TRUE);
            out.put("stoppedPort", Integer.valueOf(p));
        }
        return out;
    }

    public Object status(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        List<Map<String, Object>> list = new ArrayList<Map<String, Object>>();
        synchronized (SERVERS) {
            for (Integer key : SERVERS.keySet()) {
                Socks5Module s = SERVERS.get(key);
                Map<String, Object> item = new LinkedHashMap<String, Object>();
                item.put("port", key);
                item.put("bind", s.bind);
                item.put("activeConnections", Integer.valueOf(s.active.get()));
                list.add(item);
            }
        }
        out.put("success", Boolean.TRUE);
        out.put("servers", list);
        return out;
    }

    public Object list(Map args) {
        return status(args);
    }

    private void shutdown() {
        running = false;
        ServerSocket ss = server;
        if (ss != null) {
            try { ss.close(); } catch (Throwable ignore) {}
        }
        synchronized (sockets) {
            for (int i = 0; i < sockets.size(); i++) {
                try { sockets.get(i).close(); } catch (Throwable ignore) {}
            }
            sockets.clear();
        }
    }

    public void run() {
        if (mode == MODE_COPY) {
            copy(copyFrom, copyTo);
            try { copyTo.shutdownOutput(); } catch (Throwable ignore) {}
            return;
        }
        if (mode == MODE_CLIENT) {
            serveClient();
            return;
        }
        acceptLoop();
    }

    private void acceptLoop() {
        ServerSocket ss = server;
        while (running && ss != null) {
            Socket client;
            try {
                client = ss.accept();
            } catch (Throwable t) {
                if (!running) break;
                continue;
            }
            Socks5Module handler = new Socks5Module();
            handler.mode = MODE_CLIENT;
            handler.sockA = client;
            handler.owner = this;
            Thread h = new Thread(handler, "zq7kx-socks5-conn");
            h.setDaemon(true);
            h.start();
        }
    }

    private Socks5Module owner = null;

    private void serveClient() {
        Socket client = sockA;
        owner.active.incrementAndGet();
        synchronized (owner.sockets) { owner.sockets.add(client); }
        try {
            Socket remote = handshake(client);
            if (remote != null) {
                Socks5Module copyThread = new Socks5Module();
                copyThread.mode = MODE_COPY;
                copyThread.copyFrom = remote;
                copyThread.copyTo = client;
                Thread t = new Thread(copyThread, "zq7kx-socks5-copy");
                t.setDaemon(true);
                t.start();
                copy(client, remote);
                try { remote.shutdownOutput(); } catch (Throwable ignore) {}
                try { t.join(3000); } catch (Throwable ignore) {}
                try { remote.close(); } catch (Throwable ignore) {}
            }
        } catch (Throwable ignore) {
        } finally {
            owner.active.decrementAndGet();
            synchronized (owner.sockets) { owner.sockets.remove(client); }
            try { client.close(); } catch (Throwable ignore) {}
        }
    }

    private static Socket handshake(Socket client) throws IOException {
        DataInputStream in = new DataInputStream(client.getInputStream());
        OutputStream out = client.getOutputStream();
        int ver = in.readUnsignedByte();
        if (ver != 5) return null;
        int nmethods = in.readUnsignedByte();
        byte[] methods = new byte[nmethods];
        in.readFully(methods);
        out.write(new byte[] {5, 0});
        out.flush();
        int rver = in.readUnsignedByte();
        int cmd = in.readUnsignedByte();
        in.readUnsignedByte(); /* rsv */
        int atyp = in.readUnsignedByte();
        String host;
        if (atyp == 1) {
            byte[] a = new byte[4];
            in.readFully(a);
            host = (a[0] & 0xff) + "." + (a[1] & 0xff) + "." + (a[2] & 0xff) + "." + (a[3] & 0xff);
        } else if (atyp == 3) {
            int len = in.readUnsignedByte();
            byte[] a = new byte[len];
            in.readFully(a);
            host = new String(a, "UTF-8");
        } else if (atyp == 4) {
            byte[] a = new byte[16];
            in.readFully(a);
            host = InetAddress.getByAddress(a).getHostAddress();
        } else {
            out.write(new byte[] {5, 8, 0, 1, 0, 0, 0, 0, 0, 0});
            return null;
        }
        int targetPort = in.readUnsignedShort();
        if (rver != 5 || cmd != 1) {
            out.write(new byte[] {5, 7, 0, 1, 0, 0, 0, 0, 0, 0});
            return null;
        }
        Socket remote = new Socket();
        try {
            remote.connect(new InetSocketAddress(host, targetPort), 10000);
        } catch (Throwable t) {
            out.write(new byte[] {5, 5, 0, 1, 0, 0, 0, 0, 0, 0});
            return null;
        }
        out.write(new byte[] {5, 0, 0, 1, 0, 0, 0, 0, 0, 0});
        out.flush();
        return remote;
    }

    private static void copy(Socket from, Socket to) {
        try {
            InputStream in = from.getInputStream();
            OutputStream out = to.getOutputStream();
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) != -1) {
                if (n > 0) {
                    out.write(buf, 0, n);
                    out.flush();
                }
            }
        } catch (Throwable ignore) {
        }
    }

    private static int intArg(Map args, String key, int def) {
        if (args == null) return def;
        Object v = args.get(key);
        if (v instanceof Number) return ((Number) v).intValue();
        if (v instanceof String) {
            try { return Integer.parseInt(((String) v).trim()); } catch (Throwable ignore) {}
        }
        return def;
    }

    private static String strArg(Map args, String key, String def) {
        if (args == null) return def;
        Object v = args.get(key);
        return v == null || String.valueOf(v).length() == 0 ? def : String.valueOf(v);
    }
}
