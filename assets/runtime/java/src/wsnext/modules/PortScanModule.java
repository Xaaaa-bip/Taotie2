package zq7kx.modules;

import java.io.InputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * ws-next runtime module: TCP connect port scanner executed from the target host
 * (for scanning internal networks reachable from the target). Single-class only: worker
 * threads are instances of this class pulling probes from a shared queue.
 */
public class PortScanModule implements Runnable {

    private static final Object MON = new Object();
    private static List<String> gHosts = new ArrayList<String>();
    private static List<Integer> gPorts = new ArrayList<Integer>();
    private static int gTimeout = 500;
    private static boolean gBanner = false;
    private static int gNext = 0;
    private static int gTotal = 0;
    private static List<Map<String, Object>> gResults = new ArrayList<Map<String, Object>>();
    private static boolean gBusy = false;

    public Object info(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("module", "portscan");
        out.put("typeName", "PortScanModule");
        out.put("supports", new String[] {"info", "scan", "portscan"});
        out.put("args", new String[] {"host/hosts", "ports", "timeoutMs", "threads", "banner"});
        return out;
    }

    public Object scan(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        try {
            List<String> hosts = parseHosts(args);
            List<Integer> ports = parsePorts(args);
            if (hosts.isEmpty()) throw new IllegalArgumentException("host/hosts is required");
            if (ports.isEmpty()) throw new IllegalArgumentException("ports is required");
            int timeoutMs = intArg(args, "timeoutMs", 500);
            if (timeoutMs < 50) timeoutMs = 50;
            if (timeoutMs > 10000) timeoutMs = 10000;
            int threads = intArg(args, "threads", 64);
            if (threads < 1) threads = 1;
            if (threads > 256) threads = 256;
            boolean grabBanner = boolArg(args, "banner", false);
            int total = hosts.size() * ports.size();
            if (total > 65536) throw new IllegalArgumentException("scan too large (max 65536 probes)");

            synchronized (MON) {
                if (gBusy) throw new IllegalStateException("another scan is already running");
                gBusy = true;
                gHosts = hosts;
                gPorts = ports;
                gTimeout = timeoutMs;
                gBanner = grabBanner;
                gNext = 0;
                gTotal = total;
                gResults = new ArrayList<Map<String, Object>>();
            }
            int nthreads = Math.min(threads, total);
            Thread[] workers = new Thread[nthreads];
            for (int i = 0; i < nthreads; i++) {
                workers[i] = new Thread(new PortScanModule(), "zq7kx-portscan-" + i);
                workers[i].setDaemon(true);
                workers[i].start();
            }
            for (int i = 0; i < nthreads; i++) {
                try { workers[i].join(); } catch (Throwable ignore) {}
            }
            List<Map<String, Object>> open;
            synchronized (MON) {
                open = new ArrayList<Map<String, Object>>(gResults);
                gBusy = false;
            }
            out.put("success", Boolean.TRUE);
            out.put("hosts", hosts);
            out.put("portCount", Integer.valueOf(ports.size()));
            out.put("probes", Integer.valueOf(total));
            out.put("openCount", Integer.valueOf(open.size()));
            out.put("results", open);
        } catch (Throwable t) {
            out.put("success", Boolean.FALSE);
            out.put("error", String.valueOf(t.getMessage()));
        }
        return out;
    }

    public Object portscan(Map args) {
        return scan(args);
    }

    public Object run(Map args) {
        return scan(args);
    }

    public void run() {
        while (true) {
            int idx;
            synchronized (MON) {
                if (gNext >= gTotal) return;
                idx = gNext;
                gNext++;
            }
            int portCount = gPorts.size();
            String host = gHosts.get(idx / portCount);
            int port = gPorts.get(idx % portCount).intValue();
            Map<String, Object> r = probe(host, port, gTimeout, gBanner);
            if (r != null) {
                synchronized (MON) { gResults.add(r); }
            }
        }
    }

    private static Map<String, Object> probe(String host, int port, int timeoutMs, boolean banner) {
        Socket s = new Socket();
        long t0 = System.currentTimeMillis();
        try {
            s.connect(new InetSocketAddress(host, port), timeoutMs);
            long latency = System.currentTimeMillis() - t0;
            String btxt = null;
            if (banner) {
                try {
                    s.setSoTimeout(Math.min(300, timeoutMs));
                    InputStream in = s.getInputStream();
                    byte[] buf = new byte[256];
                    int n = in.read(buf);
                    if (n > 0) {
                        btxt = new String(buf, 0, n, "ISO-8859-1");
                    }
                } catch (Throwable ignore) {
                }
            }
            Map<String, Object> r = new LinkedHashMap<String, Object>();
            r.put("host", host);
            r.put("port", Integer.valueOf(port));
            r.put("latencyMs", Long.valueOf(latency));
            if (btxt != null) r.put("banner", btxt);
            return r;
        } catch (Throwable t) {
            return null;
        } finally {
            try { s.close(); } catch (Throwable ignore) {}
        }
    }

    private static List<String> parseHosts(Map args) {
        List<String> hosts = new ArrayList<String>();
        Object v = args == null ? null : args.get("hosts");
        if (v instanceof List) {
            List<?> list = (List<?>) v;
            for (int i = 0; i < list.size(); i++) {
                if (list.get(i) != null) addHosts(hosts, String.valueOf(list.get(i)));
            }
        } else if (v != null) {
            addHosts(hosts, String.valueOf(v));
        }
        Object h = args == null ? null : args.get("host");
        if (h != null) addHosts(hosts, String.valueOf(h));
        return hosts;
    }

    private static void addHosts(List<String> hosts, String text) {
        String[] parts = text.split("[,;\\s]+");
        for (int i = 0; i < parts.length; i++) {
            String p = parts[i].trim();
            if (p.length() > 0 && !hosts.contains(p)) hosts.add(p);
        }
    }

    private static List<Integer> parsePorts(Map args) {
        List<Integer> ports = new ArrayList<Integer>();
        Object v = args == null ? null : args.get("ports");
        if (v == null) return ports;
        if (v instanceof List) {
            List<?> list = (List<?>) v;
            for (int i = 0; i < list.size(); i++) {
                Object o = list.get(i);
                if (o instanceof Number) {
                    int p = ((Number) o).intValue();
                    if (p >= 1 && p <= 65535 && !ports.contains(Integer.valueOf(p))) ports.add(Integer.valueOf(p));
                } else if (o != null) {
                    parsePortSpec(ports, String.valueOf(o));
                }
            }
            return ports;
        }
        parsePortSpec(ports, String.valueOf(v));
        return ports;
    }

    private static void parsePortSpec(List<Integer> ports, String spec) {
        String[] segs = spec.split("[,;\\s]+");
        for (int i = 0; i < segs.length; i++) {
            String seg = segs[i].trim();
            if (seg.length() == 0) continue;
            int dash = seg.indexOf('-');
            if (dash > 0) {
                int a = Integer.parseInt(seg.substring(0, dash).trim());
                int b = Integer.parseInt(seg.substring(dash + 1).trim());
                if (a > b) { int t = a; a = b; b = t; }
                for (int p = a; p <= b && p <= 65535; p++) {
                    if (p >= 1 && !ports.contains(Integer.valueOf(p))) ports.add(Integer.valueOf(p));
                }
            } else {
                int p = Integer.parseInt(seg);
                if (p >= 1 && p <= 65535 && !ports.contains(Integer.valueOf(p))) ports.add(Integer.valueOf(p));
            }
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

    private static boolean boolArg(Map args, String key, boolean def) {
        if (args == null) return def;
        Object v = args.get(key);
        if (v instanceof Boolean) return ((Boolean) v).booleanValue();
        if (v instanceof String) return Boolean.valueOf((String) v).booleanValue();
        return def;
    }
}
