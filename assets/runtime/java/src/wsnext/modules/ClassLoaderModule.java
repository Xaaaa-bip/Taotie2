package zq7kx.modules;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.PrintStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/**
 * ws-next runtime module: load arbitrary .class / .jar bytes into the running JVM and invoke
 * methods on the loaded classes (Godzilla NClassLoader / JarLoader equivalent).
 *
 * Single top-level class only (WsRuntime defines exactly one class per module); no inner or
 * anonymous classes are used.
 */
public class ClassLoaderModule {

    private static final Object LOCK = new Object();
    private static final Map<String, zq7kx.WsRuntime.WsClassLoader> LOADERS =
            new LinkedHashMap<String, zq7kx.WsRuntime.WsClassLoader>();
    private static final Map<String, Map<String, Class<?>>> CLASSES =
            new LinkedHashMap<String, Map<String, Class<?>>>();

    public Object info(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("module", "classloader");
        out.put("typeName", "ClassLoaderModule");
        out.put("supports", new String[] {"info", "list", "define", "load", "loadJar", "invoke",
                "run", "execute", "call"});
        out.put("note", "define a .class/.jar in a child classloader, then invoke a public method; "
                + "System.out/System.err output is captured and returned");
        Map<String, Object> loaded = new LinkedHashMap<String, Object>();
        synchronized (LOCK) {
            for (Map.Entry<String, Map<String, Class<?>>> e : CLASSES.entrySet()) {
                List<String> names = new ArrayList<String>();
                for (Map.Entry<String, Class<?>> ce : e.getValue().entrySet()) {
                    names.add(ce.getKey());
                }
                loaded.put(e.getKey(), names);
            }
        }
        out.put("loaded", loaded);
        return out;
    }

    public Object list(Map args) {
        return info(args);
    }

    /** Define a single class into the target loader. */
    public Object define(Map args) {
        return loadClassInternal(args);
    }

    public Object load(Map args) {
        return loadClassInternal(args);
    }

    /** Define every class entry of a jar/zip into the target loader. */
    public Object loadJar(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        String loaderId = loaderId(args);
        byte[] jarBytes;
        try {
            jarBytes = bytesArg(args);
        } catch (Throwable t) {
            return error("INVALID_ARGS", describe(t));
        }
        if (jarBytes == null || jarBytes.length == 0) {
            return error("INVALID_ARGS",
                    "jar bytes required (jarBase64 / jarHex / jarFile / memfile)");
        }
        boolean redefine = boolArg(args, "redefine", false);
        List<Object> loaded = new ArrayList<Object>();
        List<Object> skipped = new ArrayList<Object>();
        List<Object> errors = new ArrayList<Object>();
        synchronized (LOCK) {
            zq7kx.WsRuntime.WsClassLoader loader = prepareLoader(loaderId, redefine);
            Map<String, Class<?>> map = CLASSES.get(loaderId);
            ZipInputStream zis = new ZipInputStream(new ByteArrayInputStream(jarBytes));
            try {
                ZipEntry entry;
                while ((entry = zis.getNextEntry()) != null) {
                    String entryName = entry.getName();
                    if (entry.isDirectory() || !entryName.endsWith(".class")) {
                        continue;
                    }
                    if (entryName.startsWith("META-INF/") || entryName.startsWith("module-info")
                            || entryName.endsWith("module-info.class")
                            || entryName.endsWith("package-info.class")) {
                        continue;
                    }
                    String className = entryName.substring(0, entryName.length() - 6)
                            .replace('/', '.').replace('\\', '.');
                    if (map.containsKey(className)) {
                        skipped.add(className);
                        continue;
                    }
                    try {
                        byte[] classBytes = readAll(zis);
                        Class<?> cls = loader.define(className, classBytes);
                        map.put(className, cls);
                        loaded.add(className);
                    } catch (Throwable t) {
                        errors.add(className + ": " + describe(t));
                    }
                }
            } catch (Throwable t) {
                errors.add("zip: " + describe(t));
            } finally {
                try {
                    zis.close();
                } catch (Throwable ignore) {
                }
            }
        }
        out.put("success", Boolean.valueOf(!loaded.isEmpty() || errors.isEmpty()));
        out.put("action", "loadJar");
        out.put("loaderId", loaderId);
        out.put("classes", loaded);
        out.put("count", Integer.valueOf(loaded.size()));
        out.put("skipped", skipped);
        out.put("errors", errors);
        if (!errors.isEmpty()) {
            out.put("message", "loaded " + loaded.size() + " classes, " + errors.size() + " failed");
        }
        return out;
    }

    public Object jar(Map args) {
        return loadJar(args);
    }

    public Object defineJar(Map args) {
        return loadJar(args);
    }

    /** Invoke a method on a loaded class (auto-defines the class first when bytes are supplied). */
    public Object invoke(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        String loaderId = loaderId(args);
        String methodName = firstStr(args, new String[] {"method", "methodName", "action"});
        if (methodName.length() == 0) {
            methodName = "run";
        }
        Map<String, Object> callArgs = callArgs(args);
        byte[] classBytes = null;
        String requestedName = firstStr(args, new String[] {"className", "class", "targetClass"});
        try {
            classBytes = tryBytesArg(args);
        } catch (Throwable ignore) {
            classBytes = null;
        }
        if (requestedName.length() == 0 && classBytes != null) {
            requestedName = classNameFromBytes(classBytes);
        }
        if (requestedName.length() == 0) {
            return error("INVALID_ARGS", "className is required");
        }

        Class<?> cls = null;
        String loadedNow = "";
        synchronized (LOCK) {
            Map<String, Class<?>> map = CLASSES.get(loaderId);
            if (map != null) {
                cls = map.get(requestedName);
            }
            if (cls == null) {
                try {
                    if (classBytes != null) {
                        zq7kx.WsRuntime.WsClassLoader loader = prepareLoader(loaderId, false);
                        Map<String, Class<?>> m2 = CLASSES.get(loaderId);
                        cls = loader.define(requestedName, classBytes);
                        m2.put(requestedName, cls);
                        loadedNow = requestedName;
                    } else if (hasValue(args, new String[] {"jarBase64", "jarBytes", "jarHex",
                            "jarFile", "jarPath"})) {
                        Map<String, Object> jarArgs = new LinkedHashMap<String, Object>();
                        jarArgs.putAll(args);
                        jarArgs.put("loaderId", loaderId);
                        loadJar(jarArgs);
                        Map<String, Class<?>> m3 = CLASSES.get(loaderId);
                        if (m3 != null) {
                            cls = m3.get(requestedName);
                        }
                        if (cls != null) {
                            loadedNow = requestedName;
                        }
                    }
                } catch (Throwable t) {
                    return error("CLASS_LOAD_ERROR", describe(t));
                }
            }
            if (cls == null) {
                try {
                    cls = Class.forName(requestedName, true,
                            Thread.currentThread().getContextClassLoader());
                    loadedNow = "classpath";
                } catch (Throwable ignore) {
                }
            }
            if (cls == null) {
                try {
                    cls = Class.forName(requestedName);
                    loadedNow = "classpath";
                } catch (Throwable ignore) {
                }
            }
        }
        if (cls == null) {
            return error("CLASS_NOT_FOUND", "class not found: " + requestedName
                    + " (load the .class/.jar first or provide classBase64/jarBase64)");
        }

        PrintStream oldOut = System.out;
        PrintStream oldErr = System.err;
        ByteArrayOutputStream captured = new ByteArrayOutputStream();
        PrintStream capture = null;
        Object result = null;
        Throwable failure = null;
        synchronized (LOCK) {
            try {
                capture = new PrintStream(captured, true, "UTF-8");
                System.setOut(capture);
                System.setErr(capture);
                result = invokeOnClass(cls, methodName, callArgs);
            } catch (Throwable t) {
                failure = unwrap(t);
            } finally {
                try {
                    System.out.flush();
                } catch (Throwable ignore) {
                }
                try {
                    System.err.flush();
                } catch (Throwable ignore) {
                }
                System.setOut(oldOut);
                System.setErr(oldErr);
                if (capture != null) {
                    try {
                        capture.close();
                    } catch (Throwable ignore) {
                    }
                }
            }
        }
        String output;
        try {
            output = new String(captured.toByteArray(), "UTF-8");
        } catch (Throwable t) {
            output = new String(captured.toByteArray());
        }
        out.put("action", "invoke");
        out.put("loaderId", loaderId);
        out.put("className", cls.getName());
        out.put("method", methodName);
        out.put("output", output);
        if (loadedNow.length() > 0) {
            out.put("loaded", loadedNow);
        }
        if (failure != null) {
            out.put("success", Boolean.FALSE);
            Map<String, Object> e = new LinkedHashMap<String, Object>();
            e.put("code", "INVOKE_ERROR");
            e.put("message", describe(failure));
            out.put("error", e);
            out.put("message", e.get("message"));
            return out;
        }
        out.put("success", Boolean.TRUE);
        if (result == null) {
            out.put("returnType", "void");
            out.put("resultText", "");
        } else if (result instanceof byte[]) {
            byte[] b = (byte[]) result;
            out.put("returnType", "byte[]");
            out.put("resultBytes", Integer.valueOf(b.length));
            out.put("resultBase64", zq7kx.Wb64.encodeToString(b));
            out.put("resultText", "(byte[] " + b.length + " bytes)");
        } else {
            out.put("returnType", result.getClass().getName());
            out.put("resultText", String.valueOf(result));
            if (result instanceof Map || result instanceof List) {
                out.put("result", result);
            } else {
                out.put("result", String.valueOf(result));
            }
        }
        return out;
    }

    public Object run(Map args) {
        return invoke(args);
    }

    public Object execute(Map args) {
        return invoke(args);
    }

    public Object call(Map args) {
        return invoke(args);
    }

    // ------------------------------------------------------------------
    // internals
    // ------------------------------------------------------------------

    private static Object loadClassInternal(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        String loaderId = loaderId(args);
        byte[] bytes;
        try {
            bytes = bytesArg(args);
        } catch (Throwable t) {
            return error("INVALID_ARGS", describe(t));
        }
        if (bytes == null || bytes.length == 0) {
            return error("INVALID_ARGS",
                    "class bytes required (classBase64 / classHex / classFile / memfile)");
        }
        String className = firstStr(args, new String[] {"className", "class", "targetClass"});
        String derived = classNameFromBytes(bytes);
        if (className.length() == 0) {
            className = derived;
        }
        if (className.length() == 0) {
            return error("INVALID_ARGS", "className is required (could not parse class file)");
        }
        boolean redefine = boolArg(args, "redefine", false);
        synchronized (LOCK) {
            Map<String, Class<?>> existing = CLASSES.get(loaderId);
            if (existing != null && existing.containsKey(className) && !redefine) {
                Class<?> cls = existing.get(className);
                out.put("success", Boolean.TRUE);
                out.put("action", "load");
                out.put("loaderId", loaderId);
                out.put("className", className);
                out.put("alreadyLoaded", Boolean.TRUE);
                out.put("methods", methodNames(cls));
                return out;
            }
            try {
                zq7kx.WsRuntime.WsClassLoader loader = prepareLoader(loaderId, redefine);
                Map<String, Class<?>> map = CLASSES.get(loaderId);
                Class<?> cls = loader.define(className, bytes);
                map.put(className, cls);
                out.put("success", Boolean.TRUE);
                out.put("action", "load");
                out.put("loaderId", loaderId);
                out.put("className", className);
                out.put("bytes", Integer.valueOf(bytes.length));
                out.put("methods", methodNames(cls));
                return out;
            } catch (Throwable t) {
                String msg = describe(t);
                if (derived.length() > 0 && !derived.equals(className)) {
                    msg = msg + " (class file declares binary name: " + derived + ")";
                }
                return error("CLASS_LOAD_ERROR", msg);
            }
        }
    }

    private static zq7kx.WsRuntime.WsClassLoader prepareLoader(String loaderId, boolean fresh) {
        Map<String, Class<?>> map = CLASSES.get(loaderId);
        zq7kx.WsRuntime.WsClassLoader loader = LOADERS.get(loaderId);
        if (loader == null || fresh) {
            loader = new zq7kx.WsRuntime.WsClassLoader();
            LOADERS.put(loaderId, loader);
            map = new LinkedHashMap<String, Class<?>>();
            CLASSES.put(loaderId, map);
        } else if (map == null) {
            map = new LinkedHashMap<String, Class<?>>();
            CLASSES.put(loaderId, map);
        }
        return loader;
    }

    private static Object invokeOnClass(Class<?> cls, String methodName, Map<String, Object> args)
            throws Exception {
        Method[] methods = cls.getMethods();
        List<Method> candidates = new ArrayList<Method>();
        for (int i = 0; i < methods.length; i++) {
            if (methods[i].getName().equalsIgnoreCase(methodName)) {
                candidates.add(methods[i]);
            }
        }
        if (candidates.isEmpty()) {
            throw new NoSuchMethodException("class " + cls.getName() + " has no method '"
                    + methodName + "'; available: " + methodNames(cls));
        }
        Object instance = null;
        boolean instanceTried = false;
        String lastWhy = "arguments did not match any overload";
        for (int i = 0; i < candidates.size(); i++) {
            Method m = candidates.get(i);
            Class<?>[] pt = m.getParameterTypes();
            Object[] values = buildArgs(pt, args);
            if (values == NO_MATCH) {
                continue;
            }
            boolean isStatic = Modifier.isStatic(m.getModifiers());
            if (!isStatic) {
                if (!instanceTried) {
                    instance = createInstance(cls);
                    instanceTried = true;
                }
                if (instance == null) {
                    lastWhy = "method '" + m.getName()
                            + "' is not static and the class has no accessible no-arg constructor";
                    continue;
                }
            }
            try {
                m.setAccessible(true);
                return m.invoke(isStatic ? null : instance, values);
            } catch (InvocationTargetException ite) {
                Throwable cause = ite.getCause() != null ? ite.getCause() : ite;
                if (cause instanceof Exception) {
                    throw (Exception) cause;
                }
                throw new RuntimeException(cause);
            }
        }
        throw new IllegalArgumentException("cannot invoke " + cls.getName() + "." + methodName
                + ": " + lastWhy + " (signatures: " + methodNames(cls) + ")");
    }

    private static Object createInstance(Class<?> cls) {
        try {
            Constructor<?> c = cls.getDeclaredConstructor();
            c.setAccessible(true);
            return c.newInstance();
        } catch (Throwable ignore) {
            return null;
        }
    }

    private static final Object[] NO_MATCH = new Object[0];

    private static Object[] buildArgs(Class<?>[] pt, Map<String, Object> args) {
        if (pt.length == 0) {
            return new Object[0];
        }
        if (pt.length == 1) {
            Class<?> t = pt[0];
            if (Map.class.isAssignableFrom(t)) {
                return new Object[] {args};
            }
            if (t == String.class) {
                return new Object[] {stringArg(args)};
            }
            if (t == String[].class) {
                return new Object[] {stringArrayArg(args)};
            }
            if (t == byte[].class) {
                Object raw = firstPresent(args, new String[] {"data", "bytes", "arg", "value", "0"});
                if (raw == null) {
                    return NO_MATCH;
                }
                try {
                    return new Object[] {zq7kx.Wb64.decode(String.valueOf(raw))};
                } catch (Throwable t2) {
                    return new Object[] {String.valueOf(raw).getBytes()};
                }
            }
            if (t == Object.class) {
                return new Object[] {args};
            }
            Object raw = firstPresent(args, new String[] {"arg", "value", "0"});
            if (raw == null && args.size() == 1) {
                raw = args.values().iterator().next();
            }
            if (raw == null) {
                return NO_MATCH;
            }
            Object converted = convertValue(t, raw);
            if (converted == null) {
                return NO_MATCH;
            }
            return new Object[] {converted};
        }
        Object[] values = new Object[pt.length];
        List<?> positional = null;
        Object p = args.get("args");
        if (p instanceof List) {
            positional = (List<?>) p;
        }
        for (int i = 0; i < pt.length; i++) {
            Object raw = null;
            if (positional != null && i < positional.size()) {
                raw = positional.get(i);
            }
            if (raw == null) {
                raw = args.get(String.valueOf(i));
            }
            if (raw == null) {
                raw = args.get("arg" + i);
            }
            if (raw == null) {
                return NO_MATCH;
            }
            Object converted = convertValue(pt[i], raw);
            if (converted == null) {
                return NO_MATCH;
            }
            values[i] = converted;
        }
        return values;
    }

    private static Object convertValue(Class<?> target, Object value) {
        if (value == null) {
            return null;
        }
        if (target.isInstance(value)) {
            return value;
        }
        String text = String.valueOf(value);
        try {
            if (target == String.class) {
                return text;
            }
            if (target == int.class || target == Integer.class) {
                return Integer.valueOf(text.trim());
            }
            if (target == long.class || target == Long.class) {
                return Long.valueOf(text.trim());
            }
            if (target == boolean.class || target == Boolean.class) {
                return Boolean.valueOf(text.trim());
            }
            if (target == double.class || target == Double.class) {
                return Double.valueOf(text.trim());
            }
            if (target == float.class || target == Float.class) {
                return Float.valueOf(text.trim());
            }
            if (target == short.class || target == Short.class) {
                return Short.valueOf(text.trim());
            }
            if (target == byte.class || target == Byte.class) {
                return Byte.valueOf(text.trim());
            }
            if (target == char.class || target == Character.class) {
                return Character.valueOf(text.length() > 0 ? text.charAt(0) : '\0');
            }
            if (target == byte[].class) {
                try {
                    return zq7kx.Wb64.decode(text);
                } catch (Throwable ignore) {
                    return text.getBytes();
                }
            }
            if (target == String[].class) {
                return splitArray(text);
            }
        } catch (Throwable ignore) {
            return null;
        }
        return null;
    }

    private static String stringArg(Map<String, Object> args) {
        Object v = firstPresent(args, new String[] {"arg", "args", "text", "value", "0"});
        if (v == null && args.size() == 1) {
            v = args.values().iterator().next();
        }
        return v == null ? "" : String.valueOf(v);
    }

    private static String[] stringArrayArg(Map<String, Object> args) {
        Object v = firstPresent(args, new String[] {"args", "params", "argv"});
        if (v == null) {
            return new String[0];
        }
        if (v instanceof List) {
            List<?> list = (List<?>) v;
            String[] out = new String[list.size()];
            for (int i = 0; i < out.length; i++) {
                out[i] = list.get(i) == null ? "" : String.valueOf(list.get(i));
            }
            return out;
        }
        return splitArray(String.valueOf(v));
    }

    private static String[] splitArray(String text) {
        if (text == null || text.trim().length() == 0) {
            return new String[0];
        }
        return text.trim().split("\\s+");
    }

    private static Object firstPresent(Map<String, Object> args, String[] keys) {
        if (args == null) {
            return null;
        }
        for (int i = 0; i < keys.length; i++) {
            if (args.containsKey(keys[i])) {
                Object v = args.get(keys[i]);
                if (v != null) {
                    return v;
                }
            }
        }
        return null;
    }

    private static Map<String, Object> callArgs(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        Object nested = args == null ? null : args.get("args");
        if (nested instanceof Map) {
            Map<?, ?> m = (Map<?, ?>) nested;
            for (Map.Entry<?, ?> e : m.entrySet()) {
                out.put(String.valueOf(e.getKey()), e.getValue());
            }
            return out;
        }
        Object params = args == null ? null : args.get("params");
        if (params instanceof List) {
            List<?> list = (List<?>) params;
            for (int i = 0; i < list.size(); i++) {
                out.put(String.valueOf(i), list.get(i));
            }
            return out;
        }
        if (nested != null && !(nested instanceof Map) && !(nested instanceof List)) {
            out.put("arg", nested);
        }
        String argText = firstStr(args, new String[] {"argText", "arg"});
        if (argText.length() > 0 && !out.containsKey("arg") && !out.containsKey("0")) {
            out.put("arg", argText);
        }
        // Allow direct positional / named parameters when "args" is not nested.
        if (args != null) {
            for (Map.Entry<?, ?> e : ((Map<?, ?>) args).entrySet()) {
                String k = String.valueOf(e.getKey());
                if ("loaderId".equals(k) || "method".equals(k) || "methodName".equals(k)
                        || "action".equals(k) || "className".equals(k) || "class".equals(k)
                        || "targetClass".equals(k) || "classBase64".equals(k)
                        || "classBytes".equals(k) || "classHex".equals(k) || "jarBase64".equals(k)
                        || "jarBytes".equals(k) || "jarHex".equals(k) || "classFile".equals(k)
                        || "jarFile".equals(k) || "classPath".equals(k) || "jarPath".equals(k)
                        || "file".equals(k) || "path".equals(k) || "memfile".equals(k)
                        || "memFile".equals(k) || "mem_file".equals(k) || "redefine".equals(k)
                        || "args".equals(k) || "params".equals(k) || "argText".equals(k)
                        || "arg".equals(k)) {
                    continue;
                }
                out.put(k, e.getValue());
            }
        }
        return out;
    }

    private static String loaderId(Map args) {
        String id = firstStr(args, new String[] {"loaderId", "loader", "contextId"});
        return id.length() == 0 ? "default" : id;
    }

    private static byte[] bytesArg(Map args) throws Exception {
        byte[] mem = memfileArg(args);
        if (mem != null) {
            return mem;
        }
        String b64 = firstStr(args, new String[] {"classBase64", "jarBase64", "classBytes",
                "jarBytes", "bytes", "base64", "data"});
        if (b64.length() > 0) {
            return zq7kx.Wb64.decode(clean(b64));
        }
        String hex = firstStr(args, new String[] {"classHex", "jarHex", "hex"});
        if (hex.length() > 0) {
            return hexBytes(clean(hex));
        }
        String path = firstStr(args, new String[] {"classFile", "jarFile", "classPath",
                "jarPath", "file", "path"});
        if (path.length() > 0) {
            return readFile(new File(path));
        }
        throw new IllegalArgumentException(
                "missing class bytes: use classBase64 / classHex / classFile / memfile");
    }

    private static byte[] tryBytesArg(Map args) throws Exception {
        if (memfileArg(args) != null) {
            return bytesArg(args);
        }
        String b64 = firstStr(args, new String[] {"classBase64", "classBytes", "class_b64"});
        if (b64.length() > 0) {
            return zq7kx.Wb64.decode(clean(b64));
        }
        String hex = firstStr(args, new String[] {"classHex", "bytecodeHex"});
        if (hex.length() > 0) {
            return hexBytes(clean(hex));
        }
        String path = firstStr(args, new String[] {"classFile", "classPath"});
        if (path.length() > 0) {
            return readFile(new File(path));
        }
        return null;
    }

    private static byte[] memfileArg(Map args) {
        String name = firstStr(args, new String[] {"memfile", "memFile", "mem_file"});
        if (name.length() == 0) {
            return null;
        }
        return zq7kx.WsRuntime.takeAsset(name);
    }

    private static byte[] readFile(File f) throws Exception {
        FileInputStream in = new FileInputStream(f);
        try {
            return readAll(in);
        } finally {
            try {
                in.close();
            } catch (Throwable ignore) {
            }
        }
    }

    private static byte[] readAll(InputStream in) throws Exception {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = in.read(buf)) != -1) {
            bos.write(buf, 0, n);
        }
        return bos.toByteArray();
    }

    private static String clean(String text) {
        return text.replaceAll("\\s+", "");
    }

    private static byte[] hexBytes(String hex) {
        int n = hex.length() / 2;
        byte[] out = new byte[n];
        for (int i = 0; i < n; i++) {
            out[i] = (byte) Integer.parseInt(hex.substring(i * 2, i * 2 + 2), 16);
        }
        return out;
    }

    /** Minimal class-file parser: returns the binary name declared by `this_class`. */
    public static String classNameFromBytes(byte[] bytes) {
        if (bytes == null || bytes.length < 10) {
            return "";
        }
        try {
            DataInputStream in = new DataInputStream(new ByteArrayInputStream(bytes));
            if (in.readInt() != 0xCAFEBABE) {
                return "";
            }
            in.readUnsignedShort();
            in.readUnsignedShort();
            int cpCount = in.readUnsignedShort();
            String[] utf8 = new String[cpCount];
            int[] classNames = new int[cpCount];
            for (int i = 1; i < cpCount; i++) {
                int tag = in.readUnsignedByte();
                switch (tag) {
                    case 1:
                        utf8[i] = in.readUTF();
                        break;
                    case 3:
                    case 4:
                        in.readInt();
                        break;
                    case 5:
                    case 6:
                        in.readLong();
                        i++;
                        break;
                    case 7:
                        classNames[i] = in.readUnsignedShort();
                        break;
                    case 8:
                    case 16:
                    case 19:
                    case 20:
                        in.readUnsignedShort();
                        break;
                    case 9:
                    case 10:
                    case 11:
                    case 12:
                    case 17:
                    case 18:
                        in.readUnsignedShort();
                        in.readUnsignedShort();
                        break;
                    case 15:
                        in.readUnsignedByte();
                        in.readUnsignedShort();
                        break;
                    default:
                        return "";
                }
            }
            in.readUnsignedShort(); // access_flags
            int thisClass = in.readUnsignedShort();
            if (thisClass <= 0 || thisClass >= cpCount) {
                return "";
            }
            int nameIdx = classNames[thisClass];
            if (nameIdx <= 0 || nameIdx >= cpCount || utf8[nameIdx] == null) {
                return "";
            }
            return utf8[nameIdx].replace('/', '.');
        } catch (Throwable ignore) {
            return "";
        }
    }

    private static List<Object> methodNames(Class<?> cls) {
        List<String> names = new ArrayList<String>();
        try {
            Method[] methods = cls.getMethods();
            for (int i = 0; i < methods.length; i++) {
                Method m = methods[i];
                if (m.getDeclaringClass() == Object.class || m.isSynthetic()) {
                    continue;
                }
                String name = m.getName();
                if (!names.contains(name)) {
                    names.add(name);
                }
            }
        } catch (Throwable ignore) {
        }
        java.util.Collections.sort(names);
        List<Object> out = new ArrayList<Object>();
        out.addAll(names);
        return out;
    }

    private static boolean hasValue(Map args, String[] keys) {
        if (args == null) {
            return false;
        }
        for (int i = 0; i < keys.length; i++) {
            Object v = args.get(keys[i]);
            if (v != null && String.valueOf(v).length() > 0) {
                return true;
            }
        }
        return false;
    }

    private static String firstStr(Map args, String[] keys) {
        Object v = firstPresent(args, keys);
        return v == null ? "" : String.valueOf(v).trim();
    }

    private static boolean boolArg(Map args, String key, boolean def) {
        if (args == null) {
            return def;
        }
        Object v = args.get(key);
        if (v == null) {
            return def;
        }
        if (v instanceof Boolean) {
            return ((Boolean) v).booleanValue();
        }
        return Boolean.parseBoolean(String.valueOf(v));
    }

    private static Throwable unwrap(Throwable t) {
        Throwable cur = t;
        while (cur instanceof InvocationTargetException && cur.getCause() != null) {
            cur = cur.getCause();
        }
        return cur;
    }

    private static String describe(Throwable t) {
        Throwable cur = unwrap(t);
        String msg = cur.getMessage();
        return cur.getClass().getSimpleName() + (msg == null ? "" : ": " + msg);
    }

    private static Map<String, Object> error(String code, String message) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.FALSE);
        Map<String, Object> e = new LinkedHashMap<String, Object>();
        e.put("code", code);
        e.put("message", message);
        out.put("error", e);
        out.put("message", message);
        return out;
    }
}
