package zq7kx.modules;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;

/** ws-next runtime module: persistent interactive shell sessions. */
public class InteractiveShell {

    private static final Map<String, Process> PROCESSES = new LinkedHashMap<String, Process>();
    private static final Map<String, OutputStream> STDINS = new LinkedHashMap<String, OutputStream>();
    private static final Map<String, InputStream> STDOUTS = new LinkedHashMap<String, InputStream>();
    private static final Map<String, ByteArrayOutputStream> OUTPUTS = new LinkedHashMap<String, ByteArrayOutputStream>();
    private static final Map<String, String> CWDS = new LinkedHashMap<String, String>();
    private static final Map<String, String> PROGRAMS = new LinkedHashMap<String, String>();
    private static final Map<String, Long> CREATED = new LinkedHashMap<String, Long>();

    public Object start(Map args) throws Exception {
        boolean win = System.getProperty("os.name", "").toLowerCase().contains("win");
        String program = args.get("program") == null ? "" : String.valueOf(args.get("program")).trim();
        String workdir = args.get("workdir") == null ? "" : String.valueOf(args.get("workdir")).trim();
        List<String> cmd = new ArrayList<String>();
        if (program.length() == 0) {
            String helper = win ? CmdExec.winCmdHelperIfNeeded() : null;
            if (helper != null) {
                // Oracle OJVM: let the helper create cmd.exe with CREATE_NO_WINDOW.
                cmd.add(helper);
                cmd.add("--shell");
            } else if (win) {
                cmd.add("cmd.exe");
                // Suppress cmd.exe command echo; the UI renders the local prompt line.
                cmd.add("/Q");
            } else {
                cmd.add("/bin/sh");
            }
        } else {
            cmd.add(program);
        }
        ProcessBuilder pb = new ProcessBuilder(cmd);
        pb.redirectErrorStream(true);
        if (workdir.length() > 0) {
            pb.directory(new java.io.File(workdir));
        }
        Process p = pb.start();
        String id = UUID.randomUUID().toString().replace("-", "");
        synchronized (PROCESSES) {
            PROCESSES.put(id, p);
            STDINS.put(id, p.getOutputStream());
            STDOUTS.put(id, p.getInputStream());
            OUTPUTS.put(id, new ByteArrayOutputStream());
            String cwd = workdir.length() > 0 ? workdir : System.getProperty("user.dir", "");
            CWDS.put(id, cwd);
            PROGRAMS.put(id, cmd.get(0));
            CREATED.put(id, Long.valueOf(System.currentTimeMillis()));
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("sessionId", id);
        String cwd = workdir.length() > 0 ? workdir : System.getProperty("user.dir", "");
        out.put("cwd", cwd);
        out.put("prompt", cwd + "> ");
        out.put("outputBase64", "");
        out.put("running", Boolean.FALSE);
        out.put("cursor", Long.valueOf(0L));
        return out;
    }

    public Object submitLine(Map args) throws Exception {
        String id = str(args.get("sessionId"));
        String line = args.get("line") == null ? "" : String.valueOf(args.get("line"));
        Process p;
        OutputStream os;
        synchronized (PROCESSES) {
            p = PROCESSES.get(id);
            os = STDINS.get(id);
        }
        if (p == null || os == null) {
            return failure("not_found", "session not found: " + id);
        }
        drain(id);
        if (!isAlive(p)) {
            return failure("SESSION_NOT_FOUND", "session exited: " + id);
        }
        os.write((line + "\n").getBytes("UTF-8"));
        os.flush();
        drain(id);
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("sessionId", id);
        out.put("running", Boolean.valueOf(isAlive(p)));
        out.put("cursor", Long.valueOf(cursorOf(id)));
        out.put("prompt", promptOf(id));
        return out;
    }

    public Object poll(Map args) {
        String id = str(args.get("sessionId"));
        long cursor = args.get("cursor") == null ? 0L : Long.parseLong(String.valueOf(args.get("cursor")));
        Process p;
        ByteArrayOutputStream buf;
        synchronized (PROCESSES) {
            p = PROCESSES.get(id);
            buf = OUTPUTS.get(id);
        }
        if (p == null || buf == null) {
            return failure("not_found", "session not found: " + id);
        }
        drain(id);
        byte[] all;
        synchronized (buf) {
            all = buf.toByteArray();
        }
        int start = (int) Math.max(0L, Math.min(cursor, (long) all.length));
        byte[] chunk = new byte[all.length - start];
        System.arraycopy(all, start, chunk, 0, chunk.length);
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("sessionId", id);
        out.put("cursor", Long.valueOf((long) all.length));
        out.put("outputBase64", zq7kx.Wb64.encodeToString(chunk));
        boolean alive = isAlive(p);
        out.put("running", Boolean.valueOf(alive));
        out.put("exitCode", alive ? null : Integer.valueOf(exitCode(p)));
        out.put("prompt", promptOf(id));
        return out;
    }

    public Object interrupt(Map args) {
        String id = str(args.get("sessionId"));
        Process p;
        synchronized (PROCESSES) {
            p = PROCESSES.get(id);
        }
        if (p != null) {
            p.destroy();
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        return out;
    }

    public Object stop(Map args) {
        return killSession(args);
    }

    public Object killSession(Map args) {
        String id = str(args.get("sessionId"));
        Process p;
        synchronized (PROCESSES) {
            p = PROCESSES.remove(id);
            STDINS.remove(id);
            STDOUTS.remove(id);
            OUTPUTS.remove(id);
            CWDS.remove(id);
            PROGRAMS.remove(id);
            CREATED.remove(id);
        }
        if (p != null) {
            p.destroy();
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        return out;
    }

    public Object listSessions(Map args) {
        List<Object> list = new ArrayList<Object>();
        synchronized (PROCESSES) {
            for (Map.Entry<String, Process> e : PROCESSES.entrySet()) {
                String id = e.getKey();
                Map<String, Object> info = new LinkedHashMap<String, Object>();
                info.put("sessionId", id);
                info.put("program", PROGRAMS.get(id));
                info.put("cwd", CWDS.get(id));
                info.put("prompt", promptOf(id));
                info.put("running", Boolean.valueOf(isAlive(e.getValue())));
                info.put("lastActivityAt", CREATED.get(id));
                list.add(info);
            }
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("sessions", list);
        return out;
    }

    private static void drain(String id) {
        InputStream in;
        ByteArrayOutputStream buf;
        synchronized (PROCESSES) {
            in = STDOUTS.get(id);
            buf = OUTPUTS.get(id);
        }
        if (in == null || buf == null) {
            return;
        }
        try {
            int avail = in.available();
            if (avail > 0) {
                byte[] tmp = new byte[Math.min(avail, 65536)];
                int n = in.read(tmp, 0, tmp.length);
                if (n > 0) {
                    synchronized (buf) {
                        buf.write(tmp, 0, n);
                    }
                }
            }
        } catch (Throwable ignore) {
        }
    }

    private static long cursorOf(String id) {
        ByteArrayOutputStream buf;
        synchronized (PROCESSES) {
            buf = OUTPUTS.get(id);
        }
        if (buf == null) {
            return 0L;
        }
        synchronized (buf) {
            return (long) buf.size();
        }
    }

    private static String promptOf(String id) {
        String cwd;
        synchronized (PROCESSES) {
            cwd = CWDS.get(id);
        }
        return (cwd == null ? "" : cwd) + "> ";
    }

    private static int exitCode(Process p) {
        try {
            return p.exitValue();
        } catch (Throwable ignore) {
            return -1;
        }
    }

    private static String str(Object o) {
        return o == null ? "" : String.valueOf(o);
    }

    private static Map<String, Object> failure(String code, String message) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.FALSE);
        out.put("busy", Boolean.valueOf("busy".equalsIgnoreCase(code)));
        Map<String, Object> err = new LinkedHashMap<String, Object>();
        err.put("code", code);
        err.put("message", message);
        out.put("error", err);
        out.put("message", message);
        return out;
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
}
