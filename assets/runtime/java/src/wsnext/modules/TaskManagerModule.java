package zq7kx.modules;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * ws-next runtime module: process/task manager (list/kill) with PPID and user.
 *
 * On Windows x64 the embedded JNI helper enumerates processes directly inside the
 * JVM (Toolhelp32 + token owner), so listing/killing processes does not spawn
 * PowerShell or any other external shell. Only non-x64 / helper-load failure
 * falls back to {@code tasklist}/{@code ps}.
 */
public class TaskManagerModule {

    private static boolean nativeTried = false;
    private static String nativeError = "";

    /*__NATIVE_DLL_B64_START__*/
    private static final String[] NATIVE_B64 = new String[] {
        "",
    };
    /*__NATIVE_DLL_B64_END__*/

    private static native Object[] listProcessesNative();
    private static native boolean killProcessNative(int pid);

    private static boolean isWindowsX64() {
        String os = System.getProperty("os.name", "").toLowerCase();
        String arch = System.getProperty("os.arch", "").toLowerCase();
        return os.contains("windows") && (arch.equals("amd64") || arch.equals("x86_64"));
    }

    private static synchronized void ensureNative() {
        if (nativeTried) {
            if (nativeError.length() > 0) {
                throw new IllegalStateException(nativeError);
            }
            return;
        }
        nativeTried = true;
        try {
            if (!isWindowsX64()) {
                throw new IllegalStateException("native process helper requires Windows x64 JVM");
            }
            byte[] dll = loadNativeAsset();
            java.io.File f = java.io.File.createTempFile("zq7kx_proc_", ".dll");
            f.deleteOnExit();
            java.io.FileOutputStream fos = new java.io.FileOutputStream(f);
            fos.write(dll);
            fos.close();
            System.load(f.getAbsolutePath());
        } catch (Throwable t) {
            nativeError = "native process helper load failed: " + t;
            throw new IllegalStateException(nativeError);
        }
    }

    private static byte[] loadNativeAsset() throws Exception {
        byte[] shared = null;
        try {
            // Resolve WsRuntime through reflection instead of a direct class reference:
            // on Oracle JVM (OJVM) dynamic loaders that resolved Process classes first
            // can otherwise fail with LinkageError "loader constraints violated".
            Class<?> rt = Class.forName(
                    "zq7kx.WsRuntime", false, TaskManagerModule.class.getClassLoader());
            java.lang.reflect.Method am = rt.getMethod("asset", new Class[] { String.class });
            Object av = am.invoke(null, new Object[] { "lib64.dat" });
            if (av instanceof byte[]) {
                shared = (byte[]) av;
            }
        } catch (Throwable ignore) {
        }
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
        for (int i = 0; i < NATIVE_B64.length; i++) {
            sb.append(NATIVE_B64[i]);
        }
        return sb.toString();
    }

    public Object list(Map args) throws Exception {
        boolean win = System.getProperty("os.name", "").toLowerCase().contains("win");
        List<Object> list = win ? listWindows() : listUnix();
        Map<String, Object> resp = new LinkedHashMap<String, Object>();
        resp.put("success", Boolean.TRUE);
        resp.put("processes", list);
        resp.put("list", list);
        return resp;
    }

    private static List<Object> listWindows() {
        List<Object> list = listWindowsNative();
        if (!list.isEmpty()) {
            return list;
        }
        return listTasklist();
    }

    private static List<Object> listWindowsNative() {
        List<Object> list = new ArrayList<Object>();
        try {
            ensureNative();
            Object[] rows = listProcessesNative();
            if (rows == null) {
                return list;
            }
            for (int i = 0; i < rows.length; i++) {
                Object raw = rows[i];
                if (!(raw instanceof Object[])) {
                    continue;
                }
                Object[] cols = (Object[]) raw;
                if (cols.length < 3) {
                    continue;
                }
                Map<String, Object> m = new LinkedHashMap<String, Object>();
                m.put("pid", cols[0] == null ? "" : String.valueOf(cols[0]));
                m.put("ppid", cols.length > 1 && cols[1] != null ? String.valueOf(cols[1]) : "");
                m.put("name", cols.length > 2 && cols[2] != null ? String.valueOf(cols[2]) : "");
                m.put("user", cols.length > 3 && cols[3] != null ? String.valueOf(cols[3]) : "");
                list.add(m);
            }
        } catch (Throwable ignore) {
        }
        return list;
    }

    private static List<Object> listTasklist() {
        List<Object> list = new ArrayList<Object>();
        try {
            ProcessBuilder pb = new ProcessBuilder("tasklist", "/fo", "csv", "/nh", "/v");
            pb.redirectErrorStream(true);
            Process p = pb.start();
            byte[] raw = readBytes(p.getInputStream());
            p.waitFor();
            String out = decodeAuto(raw);
            String[] lines = out.split("\\r?\\n");
            for (int i = 0; i < lines.length; i++) {
                String line = lines[i].trim();
                if (line.length() == 0) {
                    continue;
                }
                List<String> cols = parseCsvLine(line);
                Map<String, Object> m = new LinkedHashMap<String, Object>();
                if (cols.size() >= 2) {
                    m.put("name", cols.get(0));
                    m.put("pid", cols.get(1));
                    m.put("ppid", "");
                    m.put("user", cols.size() > 6 ? cols.get(6) : "");
                } else {
                    m.put("raw", line);
                }
                list.add(m);
            }
        } catch (Throwable ignore) {
        }
        return list;
    }

    private static List<String> parseCsvLine(String line) {
        List<String> out = new ArrayList<String>();
        StringBuilder cur = new StringBuilder();
        boolean inQuotes = false;
        for (int i = 0; i < line.length(); i++) {
            char c = line.charAt(i);
            if (inQuotes) {
                if (c == '"') {
                    if (i + 1 < line.length() && line.charAt(i + 1) == '"') {
                        cur.append('"');
                        i++;
                    } else {
                        inQuotes = false;
                    }
                } else {
                    cur.append(c);
                }
            } else if (c == '"') {
                inQuotes = true;
            } else if (c == ',') {
                out.add(cur.toString());
                cur.setLength(0);
            } else {
                cur.append(c);
            }
        }
        out.add(cur.toString());
        return out;
    }

    private static List<Object> listUnix() {
        List<Object> list = new ArrayList<Object>();
        try {
            ProcessBuilder pb = new ProcessBuilder("ps", "-eo", "pid,ppid,user,args");
            pb.redirectErrorStream(true);
            Process p = pb.start();
            byte[] raw = readBytes(p.getInputStream());
            p.waitFor();
            String out = new String(raw, "UTF-8");
            String[] lines = out.split("\\r?\\n");
            for (int i = 0; i < lines.length; i++) {
                String line = lines[i].trim();
                if (line.length() == 0) {
                    continue;
                }
                String[] parts = line.split("\\s+", 4);
                Map<String, Object> m = new LinkedHashMap<String, Object>();
                if (parts.length >= 4 && !parts[0].equalsIgnoreCase("PID")) {
                    m.put("pid", parts[0]);
                    m.put("ppid", parts[1]);
                    m.put("user", parts[2]);
                    m.put("name", firstToken(parts[3]));
                } else if (parts[0].equalsIgnoreCase("PID")) {
                    continue;
                } else {
                    m.put("raw", line);
                }
                list.add(m);
            }
        } catch (Throwable ignore) {
        }
        if (!list.isEmpty()) {
            return list;
        }
        // Minimal Linux/container fallback: read /proc directly (no ps binary required).
        return listProcFs();
    }

    private static Map<String, String> passwdUsers() {
        Map<String, String> users = new LinkedHashMap<String, String>();
        java.io.BufferedReader br = null;
        try {
            br = new java.io.BufferedReader(new java.io.InputStreamReader(
                    new java.io.FileInputStream("/etc/passwd"), "UTF-8"));
            String line;
            while ((line = br.readLine()) != null) {
                String[] p = line.split(":");
                if (p.length >= 3 && p[2].length() > 0) {
                    users.put(p[2], p[0]);
                }
            }
        } catch (Throwable ignore) {
        } finally {
            if (br != null) {
                try {
                    br.close();
                } catch (Throwable ignore) {
                }
            }
        }
        return users;
    }

    private static String readSmallText(java.io.File f) {
        java.io.BufferedReader br = null;
        try {
            br = new java.io.BufferedReader(new java.io.InputStreamReader(
                    new java.io.FileInputStream(f), "UTF-8"));
            return br.readLine();
        } catch (Throwable ignore) {
            return null;
        } finally {
            if (br != null) {
                try {
                    br.close();
                } catch (Throwable ignore) {
                }
            }
        }
    }

    private static List<Object> listProcFs() {
        List<Object> list = new ArrayList<Object>();
        java.io.File proc = new java.io.File("/proc");
        java.io.File[] dirs = proc.listFiles();
        if (dirs == null) {
            return list;
        }
        Map<String, String> users = null;
        for (int i = 0; i < dirs.length; i++) {
            String name = dirs[i].getName();
            if (name.length() == 0) {
                continue;
            }
            boolean numeric = true;
            for (int j = 0; j < name.length(); j++) {
                char c = name.charAt(j);
                if (c < '0' || c > '9') {
                    numeric = false;
                    break;
                }
            }
            if (!numeric) {
                continue;
            }
            String stat = readSmallText(new java.io.File(dirs[i], "stat"));
            if (stat == null || stat.length() == 0) {
                continue;
            }
            int rp = stat.lastIndexOf(')');
            if (rp < 0 || rp + 2 >= stat.length()) {
                continue;
            }
            String[] rest = stat.substring(rp + 2).trim().split("\\s+");
            if (rest.length < 2) {
                continue;
            }
            String ppid = rest[1];
            String comm = readSmallText(new java.io.File(dirs[i], "comm"));
            if (comm == null || comm.length() == 0) {
                comm = name;
            }
            String user = "";
            java.io.BufferedReader sb = null;
            try {
                sb = new java.io.BufferedReader(new java.io.InputStreamReader(
                        new java.io.FileInputStream(new java.io.File(dirs[i], "status")), "UTF-8"));
                String line;
                while ((line = sb.readLine()) != null) {
                    if (line.startsWith("Uid:")) {
                        String[] u = line.substring(4).trim().split("\\s+");
                        if (u.length > 0) {
                            if (users == null) {
                                users = passwdUsers();
                            }
                            user = users.containsKey(u[0]) ? users.get(u[0]) : u[0];
                        }
                        break;
                    }
                }
            } catch (Throwable ignore) {
            } finally {
                if (sb != null) {
                    try {
                        sb.close();
                    } catch (Throwable ignore) {
                    }
                }
            }
            Map<String, Object> m = new LinkedHashMap<String, Object>();
            m.put("pid", name);
            m.put("ppid", ppid);
            m.put("name", comm.trim());
            m.put("user", user);
            list.add(m);
        }
        return list;
    }

    private static String firstToken(String text) {
        String t = text.trim();
        if (t.length() == 0) {
            return "";
        }
        int sp = t.indexOf(' ');
        return sp > 0 ? t.substring(0, sp) : t;
    }

    public Object kill(Map args) throws Exception {
        String pidStr = args.get("pid") == null ? String.valueOf(args.get("processId")) : String.valueOf(args.get("pid"));
        boolean win = System.getProperty("os.name", "").toLowerCase().contains("win");
        Map<String, Object> resp = new LinkedHashMap<String, Object>();
        if (win) {
            try {
                ensureNative();
                int pid = Integer.parseInt(pidStr.trim());
                if (killProcessNative(pid)) {
                    resp.put("success", Boolean.TRUE);
                    resp.put("exitCode", Integer.valueOf(0));
                    resp.put("output", "terminated pid " + pid + " (native)");
                    return resp;
                }
            } catch (Throwable ignore) {
            }
        }
        ProcessBuilder pb = win ? new ProcessBuilder("taskkill", "/F", "/PID", pidStr) : new ProcessBuilder("kill", "-9", pidStr);
        pb.redirectErrorStream(true);
        Process p = pb.start();
        byte[] raw = readBytes(p.getInputStream());
        int code = p.waitFor();
        String out = decodeAuto(raw);
        resp.put("success", Boolean.valueOf(code == 0));
        resp.put("exitCode", Integer.valueOf(code));
        resp.put("output", out);
        return resp;
    }

    private static String decodeAuto(byte[] raw) {
        try {
            if (raw.length >= 2 && (raw[0] & 0xFF) == 0xFF && (raw[1] & 0xFF) == 0xFE) {
                return new String(raw, 2, raw.length - 2, "UTF-16LE");
            }
            return new String(raw, "GBK");
        } catch (Throwable ignore) {
            try {
                return new String(raw, "UTF-8");
            } catch (Throwable ignore2) {
                return "";
            }
        }
    }

    private static byte[] readBytes(InputStream in) throws Exception {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = in.read(buf)) != -1) {
            if (n > 0) {
                bos.write(buf, 0, n);
            }
        }
        return bos.toByteArray();
    }
}
