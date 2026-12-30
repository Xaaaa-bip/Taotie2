package zq7kx.modules;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * ws-next runtime module: endpoint security product detection (AV/EDR recognition).
 *
 * Pure JVM implementation: enumerates local processes (Windows tasklist CSV or Linux
 * /proc) and matches against a built-in signature table, without PowerShell.
 */
public class AvScanModule {

    private static final String[][] SIGNATURES = new String[][] {
        {"360tray.exe", "360安全卫士-实时保护"},
        {"360safe.exe", "360安全卫士-主程序"},
        {"zhudongfangyu.exe", "360安全卫士-主动防御"},
        {"360skylarsvc", "360终端安全管理系统"},
        {"360sd.exe", "360杀毒"},
        {"360qvm", "360杀毒引擎"},
        {"hipstray.exe", "火绒安全-托盘"},
        {"hipsdaemon.exe", "火绒安全-服务"},
        {"wsctrl.exe", "火绒安全-终端管控"},
        {"usysdiag.exe", "火绒安全-驱动诊断"},
        {"hrsword.exe", "火绒安全"},
        {"qqpcrtp.exe", "腾讯电脑管家-实时防护"},
        {"qqpctray.exe", "腾讯电脑管家"},
        {"qqpcnetflow.exe", "腾讯电脑管家-网络"},
        {"msmpeng.exe", "Windows Defender"},
        {"mpcmdrun.exe", "Windows Defender CLI"},
        {"nissrv.exe", "Windows Defender 网络检查"},
        {"sensecncproxy.exe", "Microsoft Defender for Endpoint"},
        {"mssense.exe", "Microsoft Defender for Endpoint"},
        {"securityhealthservice.exe", "Windows 安全中心"},
        {"avp.exe", "Kaspersky"},
        {"kavstart.exe", "Kaspersky"},
        {"avpui.exe", "Kaspersky"},
        {"ekrn.exe", "ESET NOD32"},
        {"egui.exe", "ESET NOD32"},
        {"avastsvc.exe", "Avast"},
        {"avastui.exe", "Avast"},
        {"avgsvc.exe", "AVG"},
        {"avgui.exe", "AVG"},
        {"bdagent.exe", "Bitdefender"},
        {"vsserv.exe", "Bitdefender"},
        {"sophosfsx.exe", "Sophos"},
        {"savservice.exe", "Sophos Endpoint"},
        {"ccsvchst.exe", "Symantec Endpoint Protection"},
        {"smcgui.exe", "Symantec"},
        {"mfemms.exe", "McAfee Endpoint"},
        {"mcuicnt.exe", "McAfee"},
        {"mcshield.exe", "McAfee"},
        {"pavsrv.exe", "Panda Security"},
        {"psimsvc.exe", "Panda Security"},
        {"earthagent.exe", "Trend Micro"},
        {"tmbmsrv.exe", "Trend Micro"},
        {"a2guard.exe", "Emsisoft"},
        {"xfavservice.exe", "X-Fort"},
        {"csfalconservice.exe", "CrowdStrike Falcon"},
        {"csfalconcontainer.exe", "CrowdStrike Falcon"},
        {"sentinelagent.exe", "SentinelOne"},
        {"sentinelone.exe", "SentinelOne"},
        {"elastic-endpoint.exe", "Elastic Endpoint"},
        {"elastic-agent.exe", "Elastic Agent"},
        {"xagt.exe", "FireEye HX"},
        {"cb.exe", "Carbon Black"},
        {"cbsensor.exe", "Carbon Black"},
        {"edr_agent.exe", "EDR Agent"},
        {"edrguard.exe", "EDR Guard"},
        {"edrmon.exe", "EDR Monitor"},
        {"qianxin_edr.exe", "奇安信天擎 EDR"},
        {"tqclient.exe", "奇安信天擎"},
        {"qaxbrowser.exe", "奇安信天擎"},
        {"sangfor_edr.exe", "深信服 EDR"},
        {"edr_svc.exe", "深信服 EDR"},
        {"venus_edr.exe", "深信服 EDR"},
        {"clamd", "ClamAV"},
        {"freshclam", "ClamAV"},
        {"falcon-sensor", "CrowdStrike Falcon (Linux)"},
        {"mdatp", "Microsoft Defender for Endpoint (Linux)"},
        {"wazuh-agentd", "Wazuh Agent"},
        {"osqueryd", "osquery"},
        {"sophos", "Sophos (Linux)"},
        {"sav-protect", "Sophos (Linux)"},
        {"bdsec", "Bitdefender (Linux)"},
    };

    public Object info(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("module", "avscan");
        out.put("typeName", "AvScanModule");
        out.put("methods", new String[] {"info", "scan"});
        out.put("signatureCount", Integer.valueOf(SIGNATURES.length));
        out.put("os", System.getProperty("os.name", ""));
        out.put("supported", Boolean.TRUE);
        out.put("note", "in-JVM process signature scan (tasklist on Windows, /proc on Linux; no PowerShell)");
        return out;
    }

    public Object scan(Map args) {
        List<Object[]> procs = new ArrayList<Object[]>();
        String platform = "";
        try {
            String os = System.getProperty("os.name", "").toLowerCase(Locale.ROOT);
            if (os.contains("win")) {
                platform = "windows";
                procs = listWindowsProcesses();
            } else {
                platform = "unix";
                procs = listUnixProcesses();
            }
        } catch (Throwable ignore) {
        }
        List<Object> detected = new ArrayList<Object>();
        java.util.Set<String> seen = new java.util.LinkedHashSet<String>();
        for (int i = 0; i < procs.size(); i++) {
            Object[] p = procs.get(i);
            String pid = String.valueOf(p[0]);
            String name = String.valueOf(p[1]);
            String lower = name.toLowerCase(Locale.ROOT);
            for (int j = 0; j < SIGNATURES.length; j++) {
                String sig = SIGNATURES[j][0];
                if (lower.equals(sig) || lower.indexOf(sig) >= 0) {
                    String key = lower + ":" + pid;
                    if (seen.add(key)) {
                        Map<String, Object> item = new LinkedHashMap<String, Object>();
                        item.put("pid", pid);
                        item.put("process", name);
                        item.put("product", SIGNATURES[j][1]);
                        item.put("match", sig);
                        detected.add(item);
                    }
                    break;
                }
            }
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("os", platform);
        out.put("processesScanned", Integer.valueOf(procs.size()));
        out.put("detected", detected);
        out.put("count", Integer.valueOf(detected.size()));
        out.put("signatureCount", Integer.valueOf(SIGNATURES.length));
        if (detected.isEmpty()) {
            out.put("summary", "未识别到常见杀软/EDR 进程（仅基于进程名特征库）");
        } else {
            out.put("summary", "识别到 " + detected.size() + " 个安全软件进程");
        }
        return out;
    }

    private static boolean isWindows() {
        return System.getProperty("os.name", "").toLowerCase(Locale.ROOT).contains("win");
    }

    private static List<Object[]> listWindowsProcesses() throws Exception {
        List<Object[]> out = new ArrayList<Object[]>();
        ProcessBuilder pb = new ProcessBuilder("tasklist", "/fo", "csv", "/nh");
        pb.redirectErrorStream(true);
        Process p = pb.start();
        byte[] raw = readBytes(p.getInputStream());
        p.waitFor();
        String text = decodeAuto(raw);
        String[] lines = text.split("\\r?\\n");
        for (int i = 0; i < lines.length; i++) {
            String line = lines[i].trim();
            if (line.length() == 0) {
                continue;
            }
            List<String> cols = parseCsvLine(line);
            if (cols.size() >= 2) {
                out.add(new Object[] {cols.get(1).trim(), cols.get(0).trim()});
            }
        }
        return out;
    }

    private static List<Object[]> listUnixProcesses() {
        List<Object[]> out = new ArrayList<Object[]>();
        File proc = new File("/proc");
        File[] dirs = proc.listFiles();
        if (dirs == null) {
            return out;
        }
        for (int i = 0; i < dirs.length; i++) {
            String pid = dirs[i].getName();
            boolean numeric = pid.length() > 0;
            for (int j = 0; j < pid.length() && numeric; j++) {
                char c = pid.charAt(j);
                if (c < '0' || c > '9') {
                    numeric = false;
                }
            }
            if (!numeric) {
                continue;
            }
            String comm = readLine(new File(dirs[i], "comm"));
            if (comm != null && comm.trim().length() > 0) {
                out.add(new Object[] {pid, comm.trim()});
            }
        }
        return out;
    }

    private static String readLine(File f) {
        InputStream in = null;
        try {
            in = new FileInputStream(f);
            byte[] buf = new byte[512];
            int n = in.read(buf);
            if (n <= 0) {
                return null;
            }
            return new String(buf, 0, n, "UTF-8").trim();
        } catch (Throwable ignore) {
            return null;
        } finally {
            if (in != null) {
                try {
                    in.close();
                } catch (Throwable ignore) {
                }
            }
        }
    }

    private static String decodeAuto(byte[] raw) {
        try {
            if (raw.length >= 2 && (raw[0] & 0xFF) == 0xFF && (raw[1] & 0xFF) == 0xFE) {
                return new String(raw, 2, raw.length - 2, "UTF-16LE");
            }
            return new String(raw, isWindows() ? "GBK" : "UTF-8");
        } catch (Throwable ignore) {
            try {
                return new String(raw, "UTF-8");
            } catch (Throwable ignore2) {
                return "";
            }
        }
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

    private static byte[] readBytes(InputStream in) throws Exception {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[4096];
        int n;
        while ((n = in.read(buf)) != -1) {
            if (n > 0) {
                bos.write(buf, 0, n);
            }
        }
        return bos.toByteArray();
    }
}
