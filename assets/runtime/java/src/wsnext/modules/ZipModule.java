package zq7kx.modules;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import java.util.zip.ZipOutputStream;

/** ws-next runtime module: zip list / compress / extract (module aliases zip_list / zip_compress / zip_extract). */
public class ZipModule {

    public Object list(Map args) throws Exception {
        String path = str(args.get("path"));
        if (path.length() == 0) {
            path = str(args.get("archivePath"));
        }
        ZipFile zf = new ZipFile(path);
        try {
            List<Object> entries = new ArrayList<Object>();
            Enumeration<? extends ZipEntry> en = zf.entries();
            while (en.hasMoreElements()) {
                ZipEntry e = en.nextElement();
                Map<String, Object> m = new LinkedHashMap<String, Object>();
                m.put("name", e.getName());
                m.put("size", Long.valueOf(Math.max(0L, e.getSize())));
                m.put("compressed", Long.valueOf(Math.max(0L, e.getCompressedSize())));
                m.put("method", Integer.valueOf(e.getMethod()));
                entries.add(m);
            }
            Map<String, Object> out = new LinkedHashMap<String, Object>();
            out.put("success", Boolean.TRUE);
            out.put("archive", path);
            out.put("entries", entries);
            return out;
        } finally {
            zf.close();
        }
    }

    public Object compress(Map args) throws Exception {
        String source = str(args.get("sourcePath"));
        String archive = str(args.get("archivePath"));
        int level = args.get("compressionLevel") == null ? 6 : Integer.parseInt(String.valueOf(args.get("compressionLevel")));
        if (level < 0) {
            level = 0;
        }
        if (level > 9) {
            level = 9;
        }
        File src = new File(source);
        File arc = new File(archive);
        File parent = arc.getParentFile();
        if (parent != null && !parent.exists()) {
            parent.mkdirs();
        }
        ZipOutputStream zos = new ZipOutputStream(new FileOutputStream(arc));
        zos.setLevel(level);
        int count = 0;
        try {
            if (src.isDirectory()) {
                count = addDir(zos, src, src.getName() + "/");
            } else {
                addFile(zos, src, src.getName());
                count = 1;
            }
        } finally {
            zos.close();
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("archive", arc.getAbsolutePath());
        out.put("entries", Integer.valueOf(count));
        return out;
    }

    public Object extract(Map args) throws Exception {
        String archive = str(args.get("archivePath"));
        if (archive.length() == 0) {
            archive = str(args.get("path"));
        }
        String dest = str(args.get("destPath"));
        if (dest.length() == 0) {
            dest = str(args.get("targetPath"));
        }
        File destDir = new File(dest);
        if (!destDir.exists()) {
            destDir.mkdirs();
        }
        ZipFile zf = new ZipFile(archive);
        int count = 0;
        try {
            Enumeration<? extends ZipEntry> en = zf.entries();
            while (en.hasMoreElements()) {
                ZipEntry e = en.nextElement();
                File outFile = new File(destDir, e.getName());
                if (e.isDirectory()) {
                    outFile.mkdirs();
                    continue;
                }
                File parent = outFile.getParentFile();
                if (parent != null && !parent.exists()) {
                    parent.mkdirs();
                }
                InputStream in = zf.getInputStream(e);
                FileOutputStream fos = new FileOutputStream(outFile);
                try {
                    byte[] buf = new byte[8192];
                    int n;
                    while ((n = in.read(buf)) != -1) {
                        fos.write(buf, 0, n);
                    }
                } finally {
                    in.close();
                    fos.close();
                }
                count++;
            }
        } finally {
            zf.close();
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("archivePath", archive);
        out.put("destPath", destDir.getAbsolutePath());
        out.put("extracted", Integer.valueOf(count));
        return out;
    }

    private static int addDir(ZipOutputStream zos, File dir, String prefix) throws Exception {
        int count = 0;
        File[] files = dir.listFiles();
        if (files == null) {
            return 0;
        }
        for (int i = 0; i < files.length; i++) {
            File f = files[i];
            if (f.isDirectory()) {
                count += addDir(zos, f, prefix + f.getName() + "/");
            } else {
                addFile(zos, f, prefix + f.getName());
                count++;
            }
        }
        return count;
    }

    private static void addFile(ZipOutputStream zos, File f, String name) throws Exception {
        zos.putNextEntry(new ZipEntry(name));
        FileInputStream fis = new FileInputStream(f);
        try {
            byte[] buf = new byte[8192];
            int n;
            while ((n = fis.read(buf)) != -1) {
                zos.write(buf, 0, n);
            }
        } finally {
            fis.close();
        }
        zos.closeEntry();
    }

    private static String str(Object o) {
        return o == null ? "" : String.valueOf(o);
    }
}
