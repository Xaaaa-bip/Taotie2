package wsnext.modules;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** ws-next runtime module: process/task manager (list/kill) with PPID and user. */
public class TaskManagerModule {

    /** UTF-8 PowerShell helper that uses Toolhelp32 + token owner lookup with service fallback. */
    private static final String WIN_HELPER_B64 =
            "JGMgPSBAIgp1c2luZyBTeXN0ZW07CnVzaW5nIFN5c3RlbS5SdW50aW1lLkludGVyb3BTZXJ2aWNlczsKdXNpbmcgU3lzdGVt" +
            "LlRleHQ7CnB1YmxpYyBzdGF0aWMgY2xhc3MgV3NQcm9jTGlzdCB7CiAgW1N0cnVjdExheW91dChMYXlvdXRLaW5kLlNlcXVl" +
            "bnRpYWwsIENoYXJTZXQ9Q2hhclNldC5Vbmljb2RlKV0KICBzdHJ1Y3QgUEUgeyBwdWJsaWMgdWludCBkd1NpemU7IHB1Ymxp" +
            "YyB1aW50IGNudFVzYWdlOyBwdWJsaWMgdWludCB0aDMyUHJvY2Vzc0lEOyBwdWJsaWMgSW50UHRyIHRoMzJEZWZhdWx0SGVh" +
            "cElEOyBwdWJsaWMgdWludCB0aDMyTW9kdWxlSUQ7IHB1YmxpYyB1aW50IGNudFRocmVhZHM7IHB1YmxpYyB1aW50IHRoMzJQ" +
            "YXJlbnRQcm9jZXNzSUQ7IHB1YmxpYyBpbnQgcGNQcmlDbGFzc0Jhc2U7IHB1YmxpYyB1aW50IGR3RmxhZ3M7IFtNYXJzaGFs" +
            "QXMoVW5tYW5hZ2VkVHlwZS5CeVZhbFRTdHIsIFNpemVDb25zdD0yNjApXSBwdWJsaWMgc3RyaW5nIHN6RXhlRmlsZTsgfQog" +
            "IFtEbGxJbXBvcnQoImtlcm5lbDMyLmRsbCIsIFNldExhc3RFcnJvcj10cnVlKV0gc3RhdGljIGV4dGVybiBJbnRQdHIgQ3Jl" +
            "YXRlVG9vbGhlbHAzMlNuYXBzaG90KHVpbnQgZiwgdWludCBwKTsKICBbRGxsSW1wb3J0KCJrZXJuZWwzMi5kbGwiLCBDaGFy" +
            "U2V0PUNoYXJTZXQuVW5pY29kZSldIHN0YXRpYyBleHRlcm4gYm9vbCBQcm9jZXNzMzJGaXJzdFcoSW50UHRyIHMsIHJlZiBQ" +
            "RSBlKTsKICBbRGxsSW1wb3J0KCJrZXJuZWwzMi5kbGwiLCBDaGFyU2V0PUNoYXJTZXQuVW5pY29kZSldIHN0YXRpYyBleHRl" +
            "cm4gYm9vbCBQcm9jZXNzMzJOZXh0VyhJbnRQdHIgcywgcmVmIFBFIGUpOwogIFtEbGxJbXBvcnQoImtlcm5lbDMyLmRsbCIp" +
            "XSBzdGF0aWMgZXh0ZXJuIEludFB0ciBPcGVuUHJvY2Vzcyh1aW50IGEsIGJvb2wgaSwgdWludCBwKTsKICBbRGxsSW1wb3J0" +
            "KCJhZHZhcGkzMi5kbGwiKV0gc3RhdGljIGV4dGVybiBib29sIE9wZW5Qcm9jZXNzVG9rZW4oSW50UHRyIHAsIHVpbnQgYSwg" +
            "b3V0IEludFB0ciB0KTsKICBbRGxsSW1wb3J0KCJhZHZhcGkzMi5kbGwiKV0gc3RhdGljIGV4dGVybiBib29sIEdldFRva2Vu" +
            "SW5mb3JtYXRpb24oSW50UHRyIHQsIGludCBjLCBJbnRQdHIgYiwgaW50IGwsIG91dCBpbnQgcik7CiAgW0RsbEltcG9ydCgi" +
            "YWR2YXBpMzIuZGxsIiwgQ2hhclNldD1DaGFyU2V0LlVuaWNvZGUpXSBzdGF0aWMgZXh0ZXJuIGJvb2wgTG9va3VwQWNjb3Vu" +
            "dFNpZFcoc3RyaW5nIHMsIEludFB0ciBzaWQsIFN0cmluZ0J1aWxkZXIgbiwgcmVmIGludCBubCwgU3RyaW5nQnVpbGRlciBk" +
            "LCByZWYgaW50IGRsLCBvdXQgaW50IHN0KTsKICBbRGxsSW1wb3J0KCJrZXJuZWwzMi5kbGwiKV0gc3RhdGljIGV4dGVybiBi" +
            "b29sIENsb3NlSGFuZGxlKEludFB0ciBoKTsKICBzdGF0aWMgc3RyaW5nIE93bmVyKHVpbnQgcGlkKSB7CiAgICBJbnRQdHIg" +
            "cCA9IE9wZW5Qcm9jZXNzKDB4MTAwMCwgZmFsc2UsIHBpZCk7CiAgICBpZiAocCA9PSBJbnRQdHIuWmVybykgcmV0dXJuICIi" +
            "OwogICAgdHJ5IHsKICAgICAgSW50UHRyIHQ7CiAgICAgIGlmICghT3BlblByb2Nlc3NUb2tlbihwLCA4LCBvdXQgdCkpIHJl" +
            "dHVybiAiIjsKICAgICAgdHJ5IHsKICAgICAgICBpbnQgbiA9IDA7CiAgICAgICAgR2V0VG9rZW5JbmZvcm1hdGlvbih0LCAx" +
            "LCBJbnRQdHIuWmVybywgMCwgb3V0IG4pOwogICAgICAgIGlmIChuIDw9IDApIHJldHVybiAiIjsKICAgICAgICBJbnRQdHIg" +
            "YiA9IE1hcnNoYWwuQWxsb2NIR2xvYmFsKG4pOwogICAgICAgIHRyeSB7CiAgICAgICAgICBpbnQgZzsKICAgICAgICAgIGlm" +
            "ICghR2V0VG9rZW5JbmZvcm1hdGlvbih0LCAxLCBiLCBuLCBvdXQgZykpIHJldHVybiAiIjsKICAgICAgICAgIGludCBubCA9" +
            "IDEyOCwgZGwgPSAxMjgsIHN0OwogICAgICAgICAgU3RyaW5nQnVpbGRlciBubSA9IG5ldyBTdHJpbmdCdWlsZGVyKG5sKSwg" +
            "ZG0gPSBuZXcgU3RyaW5nQnVpbGRlcihkbCk7CiAgICAgICAgICBpZiAoIUxvb2t1cEFjY291bnRTaWRXKG51bGwsIE1hcnNo" +
            "YWwuUmVhZEludFB0cihiKSwgbm0sIHJlZiBubCwgZG0sIHJlZiBkbCwgb3V0IHN0KSkgcmV0dXJuICIiOwogICAgICAgICAg" +
            "c3RyaW5nIGQgPSBkbS5Ub1N0cmluZygpLCB1ID0gbm0uVG9TdHJpbmcoKTsKICAgICAgICAgIHJldHVybiBkLkxlbmd0aCA+" +
            "IDAgPyBkICsgIlxcIiArIHUgOiB1OwogICAgICAgIH0gZmluYWxseSB7IE1hcnNoYWwuRnJlZUhHbG9iYWwoYik7IH0KICAg" +
            "ICAgfSBmaW5hbGx5IHsgQ2xvc2VIYW5kbGUodCk7IH0KICAgIH0gZmluYWxseSB7IENsb3NlSGFuZGxlKHApOyB9CiAgfQog" +
            "IHB1YmxpYyBzdGF0aWMgc3RyaW5nIER1bXAoKSB7CiAgICBTdHJpbmdCdWlsZGVyIHNiID0gbmV3IFN0cmluZ0J1aWxkZXIo" +
            "KTsKICAgIEludFB0ciBzID0gQ3JlYXRlVG9vbGhlbHAzMlNuYXBzaG90KDIsIDApOwogICAgaWYgKHMgPT0gSW50UHRyLlpl" +
            "cm8gfHwgcyA9PSBuZXcgSW50UHRyKC0xKSkgcmV0dXJuICIiOwogICAgdHJ5IHsKICAgICAgUEUgZSA9IG5ldyBQRSgpOyBl" +
            "LmR3U2l6ZSA9ICh1aW50KU1hcnNoYWwuU2l6ZU9mKHR5cGVvZihQRSkpOwogICAgICBpZiAoUHJvY2VzczMyRmlyc3RXKHMs" +
            "IHJlZiBlKSkgZG8gewogICAgICAgIHNiLkFwcGVuZChlLnRoMzJQcm9jZXNzSUQpLkFwcGVuZCgnXHUwMDFmJykuQXBwZW5k" +
            "KGUudGgzMlBhcmVudFByb2Nlc3NJRCkuQXBwZW5kKCdcdTAwMWYnKS5BcHBlbmQoZS5zekV4ZUZpbGUpLkFwcGVuZCgnXHUw" +
            "MDFmJykuQXBwZW5kKE93bmVyKGUudGgzMlByb2Nlc3NJRCkpLkFwcGVuZCgnXG4nKTsKICAgICAgfSB3aGlsZSAoUHJvY2Vz" +
            "czMyTmV4dFcocywgcmVmIGUpKTsKICAgIH0gZmluYWxseSB7IENsb3NlSGFuZGxlKHMpOyB9CiAgICByZXR1cm4gc2IuVG9T" +
            "dHJpbmcoKTsKICB9Cn0KIkAKQWRkLVR5cGUgLVR5cGVEZWZpbml0aW9uICRjCiRkdW1wID0gW1dzUHJvY0xpc3RdOjpEdW1w" +
            "KCkKJHNlcCA9IFtzdHJpbmddW2NoYXJdMzEKJHN2YyA9IEB7fQp0cnkgewogIGZvcmVhY2ggKCRzIGluIChHZXQtQ2ltSW5z" +
            "dGFuY2UgV2luMzJfU2VydmljZSAtUHJvcGVydHkgUHJvY2Vzc0lkLFN0YXJ0TmFtZSkpIHsKICAgICRpZCA9IFtpbnRdJHMu" +
            "UHJvY2Vzc0lkCiAgICBpZiAoJGlkIC1ndCAwIC1hbmQgLW5vdCAkc3ZjLkNvbnRhaW5zS2V5KCRpZCkpIHsKICAgICAgJG4g" +
            "PSBbc3RyaW5nXSRzLlN0YXJ0TmFtZQogICAgICBpZiAoJG4gLWVxICdMb2NhbFN5c3RlbScgLW9yICRuIC1pZXEgJ05UIEFV" +
            "VEhPUklUWVxMb2NhbFN5c3RlbScpIHsgJG4gPSAnU1lTVEVNJyB9CiAgICAgIGVsc2VpZiAoJG4gLWllcSAnTlQgQVVUSE9S" +
            "SVRZXE5ldHdvcmtTZXJ2aWNlJykgeyAkbiA9ICdORVRXT1JLIFNFUlZJQ0UnIH0KICAgICAgZWxzZWlmICgkbiAtaWVxICdO" +
            "VCBBVVRIT1JJVFlcTG9jYWxTZXJ2aWNlJykgeyAkbiA9ICdMT0NBTCBTRVJWSUNFJyB9CiAgICAgICRzdmNbJGlkXSA9ICRu" +
            "CiAgICB9CiAgfQp9IGNhdGNoIHt9CltDb25zb2xlXTo6T3V0cHV0RW5jb2RpbmcgPSBOZXctT2JqZWN0IFN5c3RlbS5UZXh0" +
            "LlVURjhFbmNvZGluZygkZmFsc2UpCmZvcmVhY2ggKCRsaW5lIGluICgkZHVtcCAtc3BsaXQgImBuIikpIHsKICBpZiAoJGxp" +
            "bmUgLWVxICcnKSB7IGNvbnRpbnVlIH0KICAkYSA9ICRsaW5lLlNwbGl0KFtjaGFyXTMxKQogIGlmICgkYS5MZW5ndGggLWx0" +
            "IDQpIHsgY29udGludWUgfQogICR1c2VyID0gJGFbM10uVHJpbSgpCiAgaWYgKCR1c2VyIC1lcSAnJykgewogICAgJGlkID0g" +
            "MAogICAgW3ZvaWRdW2ludF06OlRyeVBhcnNlKCRhWzBdLCBbcmVmXSRpZCkKICAgIGlmICgkaWQgLWVxIDApIHsgJHVzZXIg" +
            "PSAnU1lTVEVNJyB9CiAgICBlbHNlaWYgKCRzdmMuQ29udGFpbnNLZXkoJGlkKSAtYW5kICRzdmNbJGlkXSAtbmUgJycpIHsg" +
            "JHVzZXIgPSAkc3ZjWyRpZF0gfQogICAgZWxzZSB7ICR1c2VyID0gJ1NZU1RFTScgfQogIH0KICBXcml0ZS1PdXRwdXQgKCRh" +
            "WzBdICsgJHNlcCArICRhWzFdICsgJHNlcCArICRhWzJdICsgJHNlcCArICR1c2VyKQp9Cg==";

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
        List<Object> list = runWinHelper();
        if (!list.isEmpty()) {
            return list;
        }
        try {
            list = listWmic();
        } catch (Throwable ignore) {
        }
        if (!list.isEmpty()) {
            return list;
        }
        return listTasklist();
    }

    private static List<Object> runWinHelper() {
        List<Object> list = new ArrayList<Object>();
        File script = null;
        try {
            byte[] raw = wsnext.Wb64.decode(WIN_HELPER_B64);
            script = File.createTempFile("wsnext_proc_", ".ps1");
            FileOutputStream fos = new FileOutputStream(script);
            try {
                fos.write(raw);
            } finally {
                fos.close();
            }
            ProcessBuilder pb = new ProcessBuilder(
                    "powershell.exe",
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                    script.getAbsolutePath());
            pb.redirectErrorStream(false);
            Process p = pb.start();
            byte[] outBytes = readBytes(p.getInputStream());
            drain(p.getErrorStream());
            p.waitFor();
            String out = new String(outBytes, "UTF-8");
            String[] lines = out.split("\\r?\\n");
            for (int i = 0; i < lines.length; i++) {
                String line = lines[i];
                if (line.length() == 0) {
                    continue;
                }
                String[] parts = line.split("\u001f", 5);
                if (parts.length < 3) {
                    continue;
                }
                Map<String, Object> m = new LinkedHashMap<String, Object>();
                m.put("pid", parts[0].trim());
                m.put("ppid", parts[1].trim());
                m.put("name", parts[2]);
                m.put("user", parts.length > 3 ? parts[3] : "");
                list.add(m);
            }
        } catch (Throwable ignore) {
        } finally {
            if (script != null) {
                try {
                    script.delete();
                } catch (Throwable ignore) {
                }
            }
        }
        return list;
    }

    private static List<Object> listWmic() throws Exception {
        List<Object> list = new ArrayList<Object>();
        ProcessBuilder pb = new ProcessBuilder(
                "wmic",
                "process",
                "get",
                "ProcessId,ParentProcessId,Name",
                "/format:csv");
        pb.redirectErrorStream(false);
        Process p = pb.start();
        byte[] outBytes = readBytes(p.getInputStream());
        drain(p.getErrorStream());
        p.waitFor();
        String out = decodeWmic(outBytes);
        String[] lines = out.split("\\r?\\n");
        int idxPid = -1;
        int idxPpid = -1;
        int idxName = -1;
        for (int i = 0; i < lines.length; i++) {
            String line = lines[i].trim();
            if (line.length() == 0) {
                continue;
            }
            List<String> cols = parseCsvLine(line);
            if (idxPid < 0 && cols.contains("ProcessId")) {
                for (int c = 0; c < cols.size(); c++) {
                    String name = cols.get(c);
                    if (name.equals("ProcessId")) {
                        idxPid = c;
                    } else if (name.equals("ParentProcessId")) {
                        idxPpid = c;
                    } else if (name.equals("Name")) {
                        idxName = c;
                    }
                }
                continue;
            }
            if (idxPid < 0 || cols.size() <= idxPid) {
                continue;
            }
            Map<String, Object> m = new LinkedHashMap<String, Object>();
            m.put("pid", getCol(cols, idxPid));
            m.put("ppid", getCol(cols, idxPpid));
            m.put("name", getCol(cols, idxName));
            m.put("user", "");
            list.add(m);
        }
        return list;
    }

    private static String getCol(List<String> cols, int idx) {
        if (idx < 0 || idx >= cols.size()) {
            return "";
        }
        return cols.get(idx);
    }

    private static String decodeWmic(byte[] raw) throws Exception {
        if (raw.length >= 2 && (raw[0] & 0xFF) == 0xFF && (raw[1] & 0xFF) == 0xFE) {
            return new String(raw, 2, raw.length - 2, "UTF-16LE");
        }
        if (raw.length >= 3 && (raw[0] & 0xFF) == 0xEF && (raw[1] & 0xFF) == 0xBB && (raw[2] & 0xFF) == 0xBF) {
            return new String(raw, 3, raw.length - 3, "UTF-8");
        }
        int zeroOdd = 0;
        int sample = Math.min(raw.length, 256);
        for (int i = 1; i < sample; i += 2) {
            if (raw[i] == 0) {
                zeroOdd++;
            }
        }
        if (raw.length > 4 && zeroOdd > sample / 4) {
            return new String(raw, "UTF-16LE");
        }
        return new String(raw, "UTF-8");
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

    private static List<Object> listTasklist() {
        List<Object> list = new ArrayList<Object>();
        try {
            ProcessBuilder pb = new ProcessBuilder("tasklist", "/fo", "csv", "/nh");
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
                    m.put("user", "");
                } else {
                    m.put("raw", line);
                }
                list.add(m);
            }
        } catch (Throwable ignore) {
        }
        return list;
    }

    private static List<Object> listUnix() throws Exception {
        ProcessBuilder pb = new ProcessBuilder("ps", "-eo", "pid,ppid,user,args");
        pb.redirectErrorStream(true);
        Process p = pb.start();
        byte[] raw = readBytes(p.getInputStream());
        p.waitFor();
        String out = new String(raw, "UTF-8");
        List<Object> list = new ArrayList<Object>();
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
        String pid = args.get("pid") == null ? String.valueOf(args.get("processId")) : String.valueOf(args.get("pid"));
        boolean win = System.getProperty("os.name", "").toLowerCase().contains("win");
        ProcessBuilder pb = win ? new ProcessBuilder("taskkill", "/F", "/PID", pid) : new ProcessBuilder("kill", "-9", pid);
        pb.redirectErrorStream(true);
        Process p = pb.start();
        byte[] raw = readBytes(p.getInputStream());
        int code = p.waitFor();
        String out = decodeAuto(raw);
        Map<String, Object> resp = new LinkedHashMap<String, Object>();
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

    private static void drain(InputStream in) {
        try {
            byte[] buf = new byte[4096];
            while (in.read(buf) != -1) {
            }
        } catch (Throwable ignore) {
        }
    }
}
