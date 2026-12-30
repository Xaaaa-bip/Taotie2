package zq7kx.modules;

import java.net.InetAddress;
import java.net.NetworkInterface;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** ws-next runtime module: host / runtime information. */
public class Info {

    public Object ping(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("status", "ok");
        out.put("runtime", "java");
        out.put("timestamp", Long.valueOf(System.currentTimeMillis()));
        return out;
    }

    public Object basic(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        String host = "";
        try {
            host = InetAddress.getLocalHost().getHostName();
        } catch (Throwable ignore) {
        }
        String user = System.getProperty("user.name", "");
        String os = System.getProperty("os.name", "") + " " + System.getProperty("os.version", "");
        boolean win = System.getProperty("os.name", "").toLowerCase().contains("win");
        String arch = System.getProperty("os.arch", "");
        boolean is64 = arch.contains("64");
        out.put("machineName", host);
        out.put("hostName", host);
        out.put("userName", user);
        out.put("domainName", "");
        out.put("osVersion", os);
        out.put("os", os);
        out.put("osName", System.getProperty("os.name", ""));
        out.put("javaVersion", System.getProperty("java.version", ""));
        out.put("clrVersion", "");
        out.put("is64BitProcess", Boolean.valueOf(is64));
        out.put("is64BitOS", Boolean.valueOf(is64));
        out.put("arch", is64 ? "64" : "32");
        out.put("processId", String.valueOf(pid()));
        out.put("processorCount", Integer.valueOf(Runtime.getRuntime().availableProcessors()));
        out.put("currentDir", System.getProperty("user.dir", ""));
        out.put("cwd", System.getProperty("user.dir", ""));
        out.put("tempDir", System.getProperty("java.io.tmpdir", ""));
        out.put("runtimeDir", System.getProperty("user.dir", ""));
        out.put("javaHome", System.getProperty("java.home", ""));
        out.put("webDir", System.getProperty("user.dir", ""));
        out.put("serverSoftware", "");
        out.put("ips", ips());
        out.put("drives", drives(win));
        Map<String, Object> env = new LinkedHashMap<String, Object>();
        try {
            env.putAll(System.getenv());
        } catch (Throwable ignore) {
        }
        out.put("env", env);
        Map<String, Object> sysProps = new LinkedHashMap<String, Object>();
        try {
            java.util.Properties props = System.getProperties();
            java.util.Enumeration<?> propNames = props.propertyNames();
            while (propNames.hasMoreElements()) {
                String pn = String.valueOf(propNames.nextElement());
                sysProps.put(pn, String.valueOf(props.getProperty(pn)));
            }
        } catch (Throwable ignore) {
        }
        out.put("systemProperties", sysProps);
        out.put("timestamp", Long.valueOf(System.currentTimeMillis()));
        out.put("success", Boolean.TRUE);
        return out;
    }

    private static long pid() {
        try {
            String name = java.lang.management.ManagementFactory.getRuntimeMXBean().getName();
            int at = name.indexOf('@');
            if (at > 0) {
                return Long.parseLong(name.substring(0, at));
            }
        } catch (Throwable ignore) {
        }
        return -1L;
    }

    private static List<Object> ips() {
        List<Object> list = new ArrayList<Object>();
        try {
            Enumeration<NetworkInterface> nis = NetworkInterface.getNetworkInterfaces();
            while (nis != null && nis.hasMoreElements()) {
                NetworkInterface ni = nis.nextElement();
                Enumeration<InetAddress> addrs = ni.getInetAddresses();
                while (addrs.hasMoreElements()) {
                    InetAddress a = addrs.nextElement();
                    if (a instanceof java.net.Inet4Address) {
                        list.add(a.getHostAddress());
                    }
                }
            }
        } catch (Throwable ignore) {
        }
        return list;
    }

    private static List<Object> drives(boolean win) {
        List<Object> list = new ArrayList<Object>();
        try {
            if (win) {
                java.io.File[] roots = java.io.File.listRoots();
                for (int i = 0; i < roots.length; i++) {
                    list.add(roots[i].getAbsolutePath());
                }
            } else {
                list.add("/");
            }
        } catch (Throwable ignore) {
        }
        return list;
    }

    public Object props(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        Map<String, Object> props = new LinkedHashMap<String, Object>();
        try {
            java.util.Properties p = System.getProperties();
            java.util.Enumeration<?> en = p.propertyNames();
            while (en.hasMoreElements()) {
                String k = String.valueOf(en.nextElement());
                props.put(k, String.valueOf(p.getProperty(k)));
            }
        } catch (Throwable ignore) {
        }
        out.put("success", Boolean.TRUE);
        out.put("properties", props);
        return out;
    }

    public Object env(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        Map<String, Object> env = new LinkedHashMap<String, Object>();
        try {
            env.putAll(System.getenv());
        } catch (Throwable ignore) {
        }
        out.put("success", Boolean.TRUE);
        out.put("env", env);
        return out;
    }
}
