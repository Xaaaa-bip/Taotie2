package zq7kx.modules;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.util.LinkedHashMap;
import java.util.Map;

/** ws-next runtime module: script / code evaluation (JavaScript via JSR-223, plus Java source execution). */
public class CodeRunner {

    public Object run(Map args) throws Exception {
        return execute(args);
    }

    public Object execute(Map args) throws Exception {
        String code = str(args.get("code"));
        if (code.length() == 0) {
            code = str(args.get("source"));
        }
        if (code.length() == 0) {
            code = str(args.get("script"));
        }
        String lang = str(args.get("language")).toLowerCase();
        if (lang.length() == 0) {
            lang = str(args.get("type")).toLowerCase();
        }
        if (lang.length() == 0) {
            lang = "js";
        }
        if (code.length() == 0) {
            return error("invalid_args", "code/source/script is required");
        }
        if (lang.equals("java")) {
            return runJava(code, str(args.get("className")));
        }
        return runScript(lang, code);
    }

    public Object inject(Map args) throws Exception {
        return execute(args);
    }

    public Object classloader(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("classLoader", String.valueOf(Thread.currentThread().getContextClassLoader()));
        return out;
    }

    private Object runScript(String lang, String code) throws Exception {
        String engineName = lang;
        if (lang.equals("js") || lang.equals("javascript")) {
            engineName = "JavaScript";
        } else if (lang.equals("groovy") || lang.equals("python") || lang.equals("ruby")) {
            engineName = lang;
        }
        javax.script.ScriptEngineManager mgr = new javax.script.ScriptEngineManager();
        javax.script.ScriptEngine engine = mgr.getEngineByName(engineName);
        if (engine == null) {
            return error("unsupported_language", "no script engine for language: " + lang);
        }
        try {
            Object result = engine.eval(code);
            Map<String, Object> out = new LinkedHashMap<String, Object>();
            out.put("success", Boolean.TRUE);
            out.put("result", result == null ? "" : String.valueOf(result));
            out.put("output", result == null ? "" : String.valueOf(result));
            return out;
        } catch (Throwable t) {
            return error("eval_error", String.valueOf(t));
        }
    }

    private Object runJava(String source, String requestedName) throws Exception {
        javax.tools.JavaCompiler compiler = javax.tools.ToolProvider.getSystemJavaCompiler();
        if (compiler == null) {
            return error("no_compiler", "JDK JavaCompiler is not available in this JVM");
        }
        String className = requestedName;
        if (className.length() == 0) {
            className = "WsNextSnippet" + System.currentTimeMillis();
            source = "public class " + className + " { public static void main(String[] args) throws Exception {\n" + source + "\n} }";
        }
        File dir = new File(System.getProperty("java.io.tmpdir", "."), "zq7kx_" + System.nanoTime());
        dir.mkdirs();
        File src = new File(dir, className + ".java");
        FileOutputStream fos = new FileOutputStream(src);
        try {
            fos.write(source.getBytes("UTF-8"));
        } finally {
            fos.close();
        }
        int ok = compiler.run(null, null, null, "-encoding", "UTF-8", "-d", dir.getAbsolutePath(), src.getAbsolutePath());
        if (ok != 0) {
            return error("compile_error", "javac failed with exit code " + ok);
        }
        ProcessBuilder pb = new ProcessBuilder(new String[] {new File(System.getProperty("java.home"), "bin/java").getAbsolutePath(), "-cp", dir.getAbsolutePath(), className});
        pb.redirectErrorStream(true);
        Process p = pb.start();
        InputStream in = p.getInputStream();
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[4096];
        int n;
        while ((n = in.read(buf)) != -1) {
            bos.write(buf, 0, n);
        }
        int code = p.waitFor();
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.valueOf(code == 0));
        out.put("exitCode", Integer.valueOf(code));
        out.put("output", new String(bos.toByteArray(), "UTF-8"));
        out.put("result", new String(bos.toByteArray(), "UTF-8"));
        return out;
    }

    private static String str(Object o) {
        return o == null ? "" : String.valueOf(o);
    }

    private static Map<String, Object> error(String code, String message) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.FALSE);
        Map<String, Object> err = new LinkedHashMap<String, Object>();
        err.put("code", code);
        err.put("message", message);
        out.put("error", err);
        out.put("message", message);
        return out;
    }
}
