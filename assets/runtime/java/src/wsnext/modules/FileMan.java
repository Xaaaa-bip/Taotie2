package zq7kx.modules;

import java.io.File;
import java.io.FileOutputStream;
import java.io.FileInputStream;
import java.security.MessageDigest;
import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Date;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** ws-next runtime module: file operations (list / read / write / upload / mkdir / delete / rename / copy / pwd / hash). */
public class FileMan {

    private static String path(Map args) {
        Object p = args.get("path");
        if (p == null) {
            p = args.get("fileName");
        }
        if (p == null) {
            p = args.get("filePath");
        }
        if (p == null) {
            p = args.get("oldPath");
        }
        if (p == null) {
            p = args.get("src");
        }
        if (p == null) {
            throw new IllegalArgumentException("missing args.path");
        }
        return String.valueOf(p);
    }

    private static byte[] decodeData(Map args) {
        Object raw = args.get("data");
        if (raw == null) {
            raw = args.get("data_b64");
        }
        if (raw == null) {
            raw = args.get("content");
        }
        if (raw == null) {
            return new byte[0];
        }
        String s = String.valueOf(raw);
        boolean isB64 = true;
        Object b64 = args.get("base64");
        if (b64 != null && !Boolean.parseBoolean(String.valueOf(b64))) {
            isB64 = false;
        }
        if (args.containsKey("data_b64") && args.get("data") == null) {
            isB64 = true;
        }
        if (isB64) {
            try {
                return zq7kx.Wb64.decode(s.replaceAll("\\s+", ""));
            } catch (Throwable ignore) {
                return s.getBytes(java.nio.charset.Charset.forName("UTF-8"));
            }
        }
        return s.getBytes(java.nio.charset.Charset.forName("UTF-8"));
    }

    public Object list(Map args) {
        File dir = new File(path(args));
        if (!dir.exists() || !dir.isDirectory()) {
            throw new IllegalArgumentException("not a directory: " + dir);
        }
        File[] files = dir.listFiles();
        if (files == null) {
            files = new File[0];
        }
        for (int i = 1; i < files.length; i++) {
            File cur = files[i];
            int j = i - 1;
            while (j >= 0 && less(cur, files[j])) {
                files[j + 1] = files[j];
                j--;
            }
            files[j + 1] = cur;
        }
        List<Object> entries = new ArrayList<Object>();
        for (int i = 0; i < files.length; i++) {
            File f = files[i];
            Map<String, Object> e = new LinkedHashMap<String, Object>();
            e.put("name", f.getName());
            e.put("path", f.getAbsolutePath());
            e.put("dir", Boolean.valueOf(f.isDirectory()));
            e.put("isDir", Boolean.valueOf(f.isDirectory()));
            e.put("size", Long.valueOf(f.length()));
            e.put("modifiedAt", Long.valueOf(f.lastModified() / 1000L));
            e.put("lastModified", new SimpleDateFormat("yyyy-MM-dd HH:mm:ss").format(new Date(f.lastModified())));
            e.put("permission", permissionString(f));
            entries.add(e);
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("path", dir.getAbsolutePath());
        out.put("entries", entries);
        return out;
    }

    /** Java 6+ File flag lookup via reflection so the module also runs on Java 5 OJVMs. */
    private static boolean fileFlag(File f, String method, boolean fallback) {
        try {
            Object v = File.class.getMethod(method, new Class[0]).invoke(f, new Object[0]);
            return v instanceof Boolean ? ((Boolean) v).booleanValue() : fallback;
        } catch (Throwable ignore) {
            return fallback;
        }
    }

    /** Java 6+ File.setReadable/setWritable/setExecutable via reflection (Java 5 safe). */
    private static boolean setFileFlag(File f, String method, boolean value) {
        try {
            Object v = File.class.getMethod(method, new Class[] { Boolean.TYPE })
                    .invoke(f, new Object[] { Boolean.valueOf(value) });
            return v instanceof Boolean ? ((Boolean) v).booleanValue() : false;
        } catch (Throwable ignore) {
            return false;
        }
    }

    private static String permissionString(File f) {
        StringBuilder sb = new StringBuilder();
        if (f.canRead()) {
            sb.append('R');
        }
        if (f.canWrite()) {
            sb.append('W');
        }
        if (fileFlag(f, "canExecute", false)) {
            sb.append('X');
        }
        return sb.length() == 0 ? "F" : sb.toString();
    }

    /** File attributes for a single path. */
    public Object attr(Map args) {
        File f = new File(path(args));
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.valueOf(f.exists()));
        out.put("exists", Boolean.valueOf(f.exists()));
        out.put("name", f.getName());
        out.put("path", f.getAbsolutePath());
        out.put("dir", Boolean.valueOf(f.isDirectory()));
        out.put("size", Long.valueOf(f.length()));
        out.put("modifiedAt", Long.valueOf(f.lastModified() / 1000L));
        out.put("lastModified", new SimpleDateFormat("yyyy-MM-dd HH:mm:ss").format(new Date(f.lastModified())));
        out.put("permission", permissionString(f));
        out.put("readable", Boolean.valueOf(f.canRead()));
        out.put("writable", Boolean.valueOf(f.canWrite()));
        out.put("executable", Boolean.valueOf(fileFlag(f, "canExecute", false)));
        return out;
    }

    /**
     * Modify basic permission letters (R/W/X) or modification time.
     * args: { path|fileName, type: "fileBasicAttr"|"fileTimeAttr", attr: "..." }
     * fileTimeAttr accepts "yyyy-MM-dd HH:mm:ss" or epoch seconds/millis.
     */
    public Object setattr(Map args) {
        File f = new File(path(args));
        Object typeObj = args.get("type");
        Object attrObj = args.get("attr");
        if (attrObj == null) {
            attrObj = args.get("value");
        }
        String type = typeObj == null ? "fileBasicAttr" : String.valueOf(typeObj);
        String attr = attrObj == null ? "" : String.valueOf(attrObj).trim();
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        if (!f.exists()) {
            out.put("success", Boolean.FALSE);
            out.put("ok", Boolean.FALSE);
            out.put("error", "file does not exist: " + f.getAbsolutePath());
            return out;
        }
        boolean ok = false;
        if ("fileBasicAttr".equalsIgnoreCase(type) || "basic".equalsIgnoreCase(type) || "permission".equalsIgnoreCase(type)) {
            String upper = attr.toUpperCase();
            if (upper.indexOf('R') >= 0) {
                setFileFlag(f, "setReadable", true);
            }
            if (upper.indexOf('W') >= 0) {
                setFileFlag(f, "setWritable", true);
            }
            if (upper.indexOf('X') >= 0) {
                setFileFlag(f, "setExecutable", true);
            }
            if (upper.indexOf('W') < 0) {
                setFileFlag(f, "setWritable", false);
            }
            ok = true;
        } else if ("fileTimeAttr".equalsIgnoreCase(type) || "time".equalsIgnoreCase(type) || "mtime".equalsIgnoreCase(type)) {
            long millis = -1L;
            try {
                if (attr.matches("\\d{10,13}")) {
                    long value = Long.parseLong(attr);
                    millis = attr.length() <= 10 ? value * 1000L : value;
                } else {
                    millis = new SimpleDateFormat("yyyy-MM-dd HH:mm:ss").parse(attr).getTime();
                }
            } catch (Throwable ignore) {
                millis = -1L;
            }
            if (millis > 0L) {
                ok = f.setLastModified(millis);
            }
        } else {
            out.put("error", "unsupported attr type: " + type);
        }
        if (ok) {
            out.put("success", Boolean.TRUE);
            out.put("ok", Boolean.TRUE);
            out.put("path", f.getAbsolutePath());
            out.put("permission", permissionString(f));
            out.put("modifiedAt", Long.valueOf(f.lastModified() / 1000L));
            out.put("lastModified", new SimpleDateFormat("yyyy-MM-dd HH:mm:ss").format(new Date(f.lastModified())));
        } else {
            out.put("success", Boolean.FALSE);
            out.put("ok", Boolean.FALSE);
            if (!out.containsKey("error")) {
                out.put("error", "failed to update file attribute");
            }
        }
        return out;
    }

    private static long longArg(Map args, String key, long fallback) {
        Object raw = args.get(key);
        if (raw == null) {
            return fallback;
        }
        try {
            return Long.parseLong(String.valueOf(raw).trim());
        } catch (Throwable ignore) {
            return fallback;
        }
    }

    /**
     * Read file bytes. Supports ranged/chunked reads:
     * args: { path, offset (default 0), maxBytes (default 5 MiB, capped at 5 MiB for plain reads),
     *         base64 (ignored, always returns data_b64), full (if true, read whole file) }
     * returns: { success, path, size (full file length), bytesRead, offset, truncated, data_b64, data }
     */
    public Object read(Map args) throws Exception {
        File f = new File(path(args));
        long fileSize = f.length();
        boolean full = Boolean.parseBoolean(String.valueOf(args.get("full")));
        long offset = longArg(args, "offset", 0L);
        long maxBytes = longArg(args, "maxBytes", full ? Math.max(fileSize, 1L) : 5242880L);
        if (offset < 0L) {
            offset = 0L;
        }
        if (maxBytes <= 0L) {
            maxBytes = 5242880L;
        }
        if (!full && maxBytes > 5242880L) {
            maxBytes = 5242880L;
        }
        if (offset > fileSize) {
            offset = fileSize;
        }
        int toRead = (int) Math.min(maxBytes, fileSize - offset);
        byte[] data = new byte[toRead];
        if (toRead > 0) {
            java.io.RandomAccessFile raf = new java.io.RandomAccessFile(f, "r");
            try {
                raf.seek(offset);
                raf.readFully(data);
            } finally {
                raf.close();
            }
        }
        String b64 = zq7kx.Wb64.encodeToString(data);
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("path", f.getAbsolutePath());
        out.put("size", Long.valueOf(fileSize));
        out.put("bytesRead", Integer.valueOf(toRead));
        out.put("offset", Long.valueOf(offset));
        out.put("truncated", Boolean.valueOf(offset + toRead < fileSize));
        out.put("data_b64", b64);
        out.put("data", b64);
        return out;
    }

    public Object write(Map args) throws Exception {
        byte[] data = decodeData(args);
        File f = new File(path(args));
        File parent = f.getParentFile();
        if (parent != null && !parent.exists()) {
            parent.mkdirs();
        }
        boolean append = Boolean.parseBoolean(String.valueOf(args.get("append")));
        FileOutputStream fos = new FileOutputStream(f, append);
        try {
            fos.write(data);
        } finally {
            fos.close();
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("path", f.getAbsolutePath());
        out.put("written", Integer.valueOf(data.length));
        out.put("bytes", Integer.valueOf(data.length));
        out.put("bytesWritten", Integer.valueOf(data.length));
        return out;
    }

    public Object upload(Map args) throws Exception {
        return write(args);
    }

    public Object touch(Map args) throws Exception {
        return write(args);
    }

    public Object mkdir(Map args) {
        File d = new File(path(args));
        boolean ok = d.exists() || d.mkdirs();
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.valueOf(ok));
        out.put("ok", Boolean.valueOf(ok));
        out.put("path", d.getAbsolutePath());
        return out;
    }

    public Object delete(Map args) {
        File f = new File(path(args));
        boolean ok = deleteRecursive(f);
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.valueOf(ok));
        out.put("ok", Boolean.valueOf(ok));
        out.put("path", f.getAbsolutePath());
        return out;
    }

    public Object rename(Map args) {
        return move(args);
    }

    public Object move(Map args) {
        String from = path(args);
        Object np = args.get("newPath");
        if (np == null) {
            np = args.get("targetPath");
        }
        if (np == null) {
            np = args.get("toPath");
        }
        File src = new File(from);
        File dst = new File(String.valueOf(np));
        File parent = dst.getParentFile();
        if (parent != null && !parent.exists()) {
            parent.mkdirs();
        }
        boolean ok = src.renameTo(dst);
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.valueOf(ok));
        out.put("ok", Boolean.valueOf(ok));
        out.put("path", dst.getAbsolutePath());
        return out;
    }

    public Object copy(Map args) throws Exception {
        String from = path(args);
        Object np = args.get("newPath");
        if (np == null) {
            np = args.get("targetPath");
        }
        if (np == null) {
            np = args.get("toPath");
        }
        File src = new File(from);
        File dst = new File(String.valueOf(np));
        byte[] data = readAll(src);
        File parent = dst.getParentFile();
        if (parent != null && !parent.exists()) {
            parent.mkdirs();
        }
        FileOutputStream fos = new FileOutputStream(dst);
        try {
            fos.write(data);
        } finally {
            fos.close();
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("path", dst.getAbsolutePath());
        return out;
    }

    public Object pwd(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("path", System.getProperty("user.dir", ""));
        return out;
    }

    public Object file_hash(Map args) throws Exception {
        File f = new File(path(args));
        byte[] data = readAll(f);
        MessageDigest md = MessageDigest.getInstance("MD5");
        byte[] d = md.digest(data);
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < d.length; i++) {
            String h = Integer.toHexString(d[i] & 0xff);
            if (h.length() < 2) {
                sb.append('0');
            }
            sb.append(h);
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("md5", sb.toString());
        out.put("size", Long.valueOf(data.length));
        return out;
    }

    private static byte[] readAll(File f) throws Exception {
        FileInputStream fis = new FileInputStream(f);
        try {
            byte[] buf = new byte[(int) Math.min(f.length(), Integer.MAX_VALUE)];
            int off = 0;
            int n;
            byte[] tmp = new byte[8192];
            java.io.ByteArrayOutputStream bos = new java.io.ByteArrayOutputStream();
            while ((n = fis.read(tmp)) != -1) {
                bos.write(tmp, 0, n);
            }
            return bos.toByteArray();
        } finally {
            fis.close();
        }
    }

    private static boolean less(File a, File b) {
        if (a.isDirectory() != b.isDirectory()) {
            return a.isDirectory();
        }
        return a.getName().compareToIgnoreCase(b.getName()) < 0;
    }

    private static boolean deleteRecursive(File f) {
        if (f.isDirectory()) {
            File[] children = f.listFiles();
            if (children != null) {
                for (int i = 0; i < children.length; i++) {
                    deleteRecursive(children[i]);
                }
            }
        }
        return f.delete();
    }
}
