package zq7kx.modules;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** ws-next runtime module: command execution. */
public class CmdExec {

    /**
     * args: { "cmd"|"command": "...", "program": "" (optional), "cwd"|"workdir": "..." (optional),
     *         "encoding": "utf-8" (optional) }
     * returns: { success, exitCode, stdout, outputBase64, outputBytes }
     */
    public Object exec(Map args) throws Exception {
        return run(args);
    }

    private static volatile String cachedWinHelper = null;

    private static boolean needsWinCmdHelper() {
        if (!System.getProperty("os.name", "").toLowerCase().contains("win")) {
            return false;
        }
        String vm = System.getProperty("java.vm.name", "").toLowerCase();
        String os = System.getProperty("os.name", "").toLowerCase();
        return vm.indexOf("jserver") >= 0 || os.indexOf("unknown") >= 0;
    }

    /** Returns the bundled Windows cmd.exe helper path when running under Oracle OJVM. */
    public static String winCmdHelperIfNeeded() {
        if (!needsWinCmdHelper()) {
            return null;
        }
        return winCmdHelperPath();
    }

    static synchronized String winCmdHelperPath() {
        if (cachedWinHelper != null) {
            File f = new File(cachedWinHelper);
            if (f.isFile() && f.length() > 0) {
                return cachedWinHelper;
            }
        }
        try {
            byte[] data = zq7kx.WsRuntime.asset("wcmd.dat");
            if (data == null || data.length == 0) {
                return null;
            }
            File dir = new File(System.getProperty("java.io.tmpdir", "."));
            if (!dir.isDirectory()) {
                dir.mkdirs();
            }
            File target = new File(dir, "wsnext_wcmd_x64.exe");
            if (!(target.isFile() && target.length() == data.length)) {
                File tmp = new File(dir, "wsnext_wcmd_" + System.nanoTime() + ".tmp");
                FileOutputStream fos = new FileOutputStream(tmp);
                try {
                    fos.write(data);
                } finally {
                    fos.close();
                }
                if (target.exists()) {
                    target.delete();
                }
                if (!tmp.renameTo(target)) {
                    FileOutputStream fos2 = new FileOutputStream(target);
                    try {
                        fos2.write(data);
                    } finally {
                        fos2.close();
                    }
                    tmp.delete();
                }
            }
            cachedWinHelper = target.getAbsolutePath();
            return cachedWinHelper;
        } catch (Throwable t) {
            return null;
        }
    }

    private static String quoteWin(String s) {
        return "\"" + s + "\"";
    }

    private static String psEncoded(String command) {
        try {
            return zq7kx.Wb64.encodeToString(command.getBytes("UTF-16LE"));
        } catch (Throwable t) {
            return "";
        }
    }

    private static String decodeOutput(byte[] data, Map args) {
        String enc = args.get("encoding") == null ? "" : String.valueOf(args.get("encoding")).trim().toLowerCase();
        String cs = "UTF-8";
        if (enc.equals("gbk") || enc.equals("gb2312") || enc.equals("cp936")) {
            cs = "GBK";
        } else if (enc.equals("utf-8") || enc.equals("utf8") || enc.equals("utf")) {
            cs = "UTF-8";
        } else {
            try {
                java.nio.charset.CharsetDecoder dec = java.nio.charset.Charset.forName("UTF-8").newDecoder();
                dec.onMalformedInput(java.nio.charset.CodingErrorAction.REPORT);
                dec.onUnmappableCharacter(java.nio.charset.CodingErrorAction.REPORT);
                dec.decode(java.nio.ByteBuffer.wrap(data));
                cs = "UTF-8";
            } catch (Throwable t) {
                cs = "GBK";
            }
        }
        try {
            return new String(data, cs);
        } catch (Throwable t) {
            return new String(data, java.nio.charset.Charset.forName("UTF-8"));
        }
    }

    public Object cmd(Map args) throws Exception {
        return run(args);
    }

    private Object run(Map args) throws Exception {
        Object raw = args.get("command");
        if (raw == null) {
            raw = args.get("cmd");
        }
        String command = raw == null ? "" : String.valueOf(raw);
        String program = args.get("program") == null ? "" : String.valueOf(args.get("program")).trim();
        boolean windows = System.getProperty("os.name", "").toLowerCase().contains("win");
        List<String> cmdLine = new ArrayList<String>();
        String shellCommand = command;
        if (program.length() == 0) {
            if (windows) {
                cmdLine.add("cmd.exe");
                cmdLine.add("/c");
            } else {
                cmdLine.add("/bin/sh");
                cmdLine.add("-c");
            }
            cmdLine.add(command);
        } else {
            String base = new File(program).getName().toLowerCase();
            if (base.equals("cmd") || base.equals("cmd.exe")) {
                cmdLine.add(program);
                cmdLine.add("/d");
                cmdLine.add("/s");
                cmdLine.add("/c");
                if (command.length() > 0) {
                    cmdLine.add(command);
                }
                shellCommand = command;
            } else if (base.equals("powershell") || base.equals("powershell.exe") || base.equals("pwsh") || base.equals("pwsh.exe")) {
                cmdLine.add(program);
                cmdLine.add("-NoProfile");
                cmdLine.add("-Command");
                cmdLine.add(command);
                shellCommand = quoteWin(program) + " -NoProfile -EncodedCommand " + psEncoded(command);
            } else if (base.equals("sh") || base.equals("bash") || base.equals("zsh") || base.equals("dash")) {
                cmdLine.add(program);
                cmdLine.add("-lc");
                cmdLine.add(command);
                shellCommand = quoteWin(program) + " -lc " + quoteWin(command);
            } else {
                cmdLine.add(program);
                if (command.length() > 0) {
                    cmdLine.add(command);
                }
                shellCommand = quoteWin(program) + (command.length() > 0 ? " " + command : "");
            }
        }
        Object cwd = args.get("workdir");
        if (cwd == null) {
            cwd = args.get("cwd");
        }
        String workdir = cwd == null ? "" : String.valueOf(cwd);
        Object[] tok = runViaElevatedToken(cmdLine, workdir);
        if (tok != null) {
            String err = tok.length > 2 && tok[2] != null ? String.valueOf(tok[2]) : "";
            if (err.length() > 0) {
                throw new IllegalStateException("elevated process failed: " + err);
            }
            int code = tok.length > 0 && tok[0] instanceof Number ? ((Number) tok[0]).intValue() : -1;
            byte[] outBytes = tok.length > 1 && tok[1] instanceof byte[] ? (byte[]) tok[1] : new byte[0];
            String text = decodeOutput(outBytes, args);
            Map<String, Object> out = new LinkedHashMap<String, Object>();
            out.put("success", Boolean.TRUE);
            out.put("exitCode", Integer.valueOf(code));
            out.put("stdout", text);
            out.put("outputBase64", zq7kx.Wb64.encodeToString(outBytes));
            out.put("outputBytes", outBytes);
            out.put("program", cmdLine.get(0));
            out.put("command", command);
            out.put("workdir", workdir);
            out.put("elevated", Boolean.TRUE);
            return out;
        }
        String helper = windows ? winCmdHelperIfNeeded() : null;
        Process p;
        InputStream in;
        if (helper != null && shellCommand != null) {
            List<String> helperCmd = new ArrayList<String>();
            helperCmd.add(helper);
            helperCmd.add("--cmd");
            helperCmd.add(shellCommand);
            ProcessBuilder pb = new ProcessBuilder(helperCmd);
            if (workdir.length() > 0) {
                pb.directory(new File(workdir));
            }
            p = pb.start();
            in = p.getInputStream();
        } else {
            ProcessBuilder pb = new ProcessBuilder(cmdLine);
            pb.redirectErrorStream(true);
            if (workdir.length() > 0) {
                pb.directory(new File(workdir));
            }
            p = pb.start();
            in = p.getInputStream();
        }
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[4096];
        int n;
        while ((n = in.read(buf)) != -1) {
            bos.write(buf, 0, n);
        }
        int code = p.waitFor();
        byte[] outBytes = bos.toByteArray();
        String text = decodeOutput(outBytes, args);
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("exitCode", Integer.valueOf(code));
        out.put("stdout", text);
        out.put("outputBase64", zq7kx.Wb64.encodeToString(outBytes));
        out.put("outputBytes", outBytes);
        out.put("program", cmdLine.get(0));
        out.put("command", command);
        out.put("workdir", workdir);
        return out;
    }

    /** Run argv via TokenManagerModule native CreateProcessAsUserW when an elevated context is active. */
    private static Object[] runViaElevatedToken(List<String> cmdLine, String workdir) {
        if (!System.getProperty("os.name", "").toLowerCase().contains("win")) {
            return null;
        }
        try {
            Class<?> tm = Class.forName("zq7kx.modules.TokenManagerModule", false,
                    CmdExec.class.getClassLoader());
            java.lang.reflect.Method m = tm.getMethod("runArgvIfElevated",
                    String[].class, String.class, Integer.TYPE);
            return (Object[]) m.invoke(null, new Object[] {
                    cmdLine.toArray(new String[cmdLine.size()]),
                    workdir,
                    Integer.valueOf(120000)
            });
        } catch (ClassNotFoundException cnfe) {
            return null;
        } catch (Throwable t) {
            Throwable cause = t instanceof java.lang.reflect.InvocationTargetException
                    && t.getCause() != null ? t.getCause() : t;
            return new Object[] { Integer.valueOf(-1), new byte[0], String.valueOf(cause) };
        }
    }
}
