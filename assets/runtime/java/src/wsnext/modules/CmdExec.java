package zq7kx.modules;

import java.io.ByteArrayOutputStream;
import java.io.File;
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
            } else if (base.equals("powershell") || base.equals("powershell.exe") || base.equals("pwsh") || base.equals("pwsh.exe")) {
                cmdLine.add(program);
                cmdLine.add("-NoProfile");
                cmdLine.add("-Command");
                cmdLine.add(command);
            } else if (base.equals("sh") || base.equals("bash") || base.equals("zsh") || base.equals("dash")) {
                cmdLine.add(program);
                cmdLine.add("-lc");
                cmdLine.add(command);
            } else {
                cmdLine.add(program);
                if (command.length() > 0) {
                    cmdLine.add(command);
                }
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
        ProcessBuilder pb = new ProcessBuilder(cmdLine);
        pb.redirectErrorStream(true);
        if (workdir.length() > 0) {
            pb.directory(new File(workdir));
        }
        Process p = pb.start();
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        InputStream in = p.getInputStream();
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
