package wsnext.modules;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.InputStream;
import java.lang.management.ManagementFactory;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** ws-next runtime module: JVM process listing / info / child-process management. */
public class JvmProcess {

    private static final Map<String, Process> CHILDREN = new LinkedHashMap<String, Process>();
    private static final Map<String, Map<String, Object>> CHILD_META = new LinkedHashMap<String, Map<String, Object>>();
    private static int childCounter = 0;

    /** Standalone current JVM process entry (merged into `list`). */
    private static Map<String, Object> selfEntry() {
        String name = ManagementFactory.getRuntimeMXBean().getName();
        String pid = name.indexOf('@') > 0 ? name.substring(0, name.indexOf('@')) : name;
        Map<String, Object> self = new LinkedHashMap<String, Object>();
        self.put("pid", pid);
        self.put("processId", pid);
        self.put("name", "wsnext");
        self.put("mainClass", "wsnext");
        self.put("state", "running");
        self.put("isCurrent", Boolean.TRUE);
        return self;
    }

    public Object info(Map args) {
        List<String> candidates = new ArrayList<String>();
        try {
            String javaHome = System.getProperty("java.home", "");
            File bin = new File(javaHome, "bin");
            File[] files = bin.listFiles();
            if (files != null) {
                for (int i = 0; i < files.length; i++) {
                    String n = files[i].getName().toLowerCase();
                    if (n.equals("java") || n.equals("java.exe") || n.equals("javaw.exe")) {
                        candidates.add(files[i].getAbsolutePath());
                    }
                }
            }
        } catch (Throwable ignore) {
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("module", "jvm_process");
        out.put("runtime", "java");
        out.put("processId", selfEntry().get("processId"));
        out.put("autoDetectedJavaPath", candidates.isEmpty() ? "" : candidates.get(0));
        out.put("javaExecCandidates", candidates);
        out.put("canCreate", Boolean.valueOf(!candidates.isEmpty()));
        out.put("children", childrenList());
        out.put("timestamp", Long.valueOf(System.currentTimeMillis()));
        return out;
    }

    public Object status(Map args) {
        return info(args);
    }

    public Object list(Map args) {
        List<Object> processes = new ArrayList<Object>();
        processes.add(selfEntry());
        boolean haveJps = false;
        try {
            String javaHome = System.getProperty("java.home", "");
            String exe = javaHome + File.separator + "bin" + File.separator + (isWindows() ? "jps.exe" : "jps");
            File f = new File(exe);
            if (f.isFile()) {
                ProcessBuilder pb = new ProcessBuilder(exe, "-l");
                pb.redirectErrorStream(true);
                Process p = pb.start();
                String out = readAll(p.getInputStream());
                p.waitFor();
                String[] lines = out.split("\\r?\\n");
                String selfPid = String.valueOf(selfEntry().get("pid"));
                for (int i = 0; i < lines.length; i++) {
                    String line = lines[i].trim();
                    if (line.length() == 0) {
                        continue;
                    }
                    int sp = line.indexOf(' ');
                    String pid = sp > 0 ? line.substring(0, sp) : line;
                    String main = sp > 0 ? line.substring(sp + 1).trim() : "";
                    if (main.startsWith("Jps") || pid.equals(selfPid)) {
                        continue;
                    }
                    Map<String, Object> m = new LinkedHashMap<String, Object>();
                    m.put("pid", pid);
                    m.put("processId", pid);
                    m.put("name", main.length() == 0 ? "unknown" : main);
                    m.put("mainClass", main);
                    m.put("state", "running");
                    m.put("isCurrent", Boolean.FALSE);
                    processes.add(m);
                    haveJps = true;
                }
            }
        } catch (Throwable ignore) {
        }
        List<Object> children = childrenList();
        for (int i = 0; i < children.size(); i++) {
            processes.add(children.get(i));
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("processes", processes);
        out.put("list", processes);
        out.put("count", Integer.valueOf(processes.size()));
        out.put("jpsAvailable", Boolean.valueOf(haveJps));
        out.put("timestamp", Long.valueOf(System.currentTimeMillis()));
        return out;
    }

    /** Start a child JVM process (args: javaPath, mainClass, classPath, args, workdir). */
    public Object start(Map args) {
        String javaPath = first(args, new String[] {"javaPath", "javaExecPath"});
        if (javaPath.length() == 0) {
            Object info = info(args);
            if (info instanceof Map) {
                javaPath = String.valueOf(((Map<?, ?>) info).get("autoDetectedJavaPath"));
            }
        }
        if (javaPath.length() == 0) {
            return error("未找到可用的 java 可执行文件");
        }
        String mainClass = first(args, new String[] {"mainClass", "class", "className"});
        String classPath = first(args, new String[] {"classPath", "cp"});
        String extra = first(args, new String[] {"args", "arguments", "programArgs"});
        String workdir = first(args, new String[] {"workdir", "cwd"});
        List<String> cmd = new ArrayList<String>();
        cmd.add(javaPath);
        if (classPath.length() > 0) {
            cmd.add("-cp");
            cmd.add(classPath);
        }
        if (mainClass.length() > 0) {
            cmd.add(mainClass);
        }
        if (extra.length() > 0) {
            String[] parts = extra.split("\\s+");
            for (int i = 0; i < parts.length; i++) {
                if (parts[i].length() > 0) {
                    cmd.add(parts[i]);
                }
            }
        }
        try {
            ProcessBuilder pb = new ProcessBuilder(cmd);
            pb.redirectErrorStream(true);
            if (workdir.length() > 0) {
                pb.directory(new File(workdir));
            }
            Process p = pb.start();
            String id;
            synchronized (CHILDREN) {
                childCounter++;
                id = "jvm" + childCounter;
                CHILDREN.put(id, p);
                Map<String, Object> meta = new LinkedHashMap<String, Object>();
                meta.put("isolatedProcessId", id);
                meta.put("pid", pidOf(p));
                meta.put("javaPath", javaPath);
                meta.put("mainClass", mainClass);
                meta.put("command", join(cmd));
                meta.put("startedAt", Long.valueOf(System.currentTimeMillis()));
                CHILD_META.put(id, meta);
            }
            Map<String, Object> out = new LinkedHashMap<String, Object>();
            out.put("success", Boolean.TRUE);
            out.put("isolatedProcessId", id);
            out.put("pid", pidOf(p));
            out.put("command", join(cmd));
            out.put("running", Boolean.valueOf(isAlive(p)));
            return out;
        } catch (Throwable t) {
            return error(String.valueOf(t));
        }
    }

    /** Stop a child JVM process (args: isolatedProcessId / contextId / id). */
    public Object stop(Map args) {
        String id = first(args, new String[] {"isolatedProcessId", "contextId", "id"});
        Process p = null;
        synchronized (CHILDREN) {
            if (id.length() > 0) {
                p = CHILDREN.remove(id);
                CHILD_META.remove(id);
            }
        }
        if (p == null) {
            return error("未找到 JVM 子进程: " + id);
        }
        try {
            p.destroy();
            if (isAlive(p)) {
                Thread.sleep(200L);
                if (isAlive(p)) {
                    destroyForcibly(p);
                }
            }
        } catch (Throwable ignore) {
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("isolatedProcessId", id);
        out.put("stopped", Boolean.TRUE);
        out.put("timestamp", Long.valueOf(System.currentTimeMillis()));
        return out;
    }

    /** UI preset alias: kill == stop. */
    public Object kill(Map args) {
        return stop(args);
    }

    private static List<Object> childrenList() {
        List<Object> list = new ArrayList<Object>();
        synchronized (CHILDREN) {
            for (Map.Entry<String, Process> e : CHILDREN.entrySet()) {
                Map<String, Object> meta = CHILD_META.get(e.getKey());
                Map<String, Object> m = new LinkedHashMap<String, Object>();
                if (meta != null) {
                    m.putAll(meta);
                }
                m.put("isolatedProcessId", e.getKey());
                m.put("state", isAlive(e.getValue()) ? "running" : "exited");
                list.add(m);
            }
        }
        return list;
    }

    private static String pidOf(Process p) {
        for (Class<?> c = p.getClass(); c != null && c != Object.class; c = c.getSuperclass()) {
            try {
                java.lang.reflect.Field f = c.getDeclaredField("pid");
                f.setAccessible(true);
                return String.valueOf(f.get(p));
            } catch (Throwable ignore) {
            }
        }
        // Windows JDK8 ProcessImpl exposes the OS handle (int) instead of `pid`.
        try {
            java.lang.reflect.Field h = p.getClass().getDeclaredField("handle");
            h.setAccessible(true);
            long handle = h.getLong(p);
            Object[] out = invokeProcessIdNative(handle);
            if (out != null && out.length > 0 && out[0] != null) {
                return String.valueOf(out[0]);
            }
        } catch (Throwable ignore) {
        }
        return "";
    }

    private static Object[] invokeProcessIdNative(long handle) {
        try {
            Class<?> impl = Class.forName("java.lang.ProcessImpl");
            java.lang.reflect.Method m = impl.getDeclaredMethod("getProcessId", Long.TYPE);
            m.setAccessible(true);
            Object pid = m.invoke(null, Long.valueOf(handle));
            return new Object[] {pid};
        } catch (Throwable ignore) {
            return null;
        }
    }

    private static String join(List<String> parts) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < parts.size(); i++) {
            if (i > 0) {
                sb.append(' ');
            }
            sb.append(parts.get(i));
        }
        return sb.toString();
    }

    private static boolean isWindows() {
        return System.getProperty("os.name", "").toLowerCase().contains("win");
    }

    private static String first(Map args, String[] keys) {
        for (int i = 0; i < keys.length; i++) {
            Object v = args.get(keys[i]);
            if (v != null) {
                String s = String.valueOf(v).trim();
                if (s.length() > 0) {
                    return s;
                }
            }
        }
        return "";
    }

    private static Map<String, Object> error(String message) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.FALSE);
        out.put("error", message);
        out.put("message", message);
        return out;
    }

    private static String readAll(InputStream in) throws Exception {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[4096];
        int n;
        while ((n = in.read(buf)) != -1) {
            if (n > 0) {
                bos.write(buf, 0, n);
            }
        }
        return new String(bos.toByteArray(), "UTF-8");
    }

    private static boolean isAlive(Process p) {
        if (p == null) {
            return false;
        }
        try {
            p.exitValue();
            return false;
        } catch (IllegalThreadStateException running) {
            return true;
        } catch (Throwable t) {
            return true;
        }
    }

    private static void destroyForcibly(Process p) {
        if (p == null) {
            return;
        }
        try {
            java.lang.reflect.Method m = Process.class.getMethod("destroyForcibly", new Class[0]);
            m.invoke(p, new Object[0]);
        } catch (Throwable ignore) {
            p.destroy();
        }
    }
}
