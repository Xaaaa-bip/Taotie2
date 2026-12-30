package zq7kx.modules;

import java.io.File;
import java.io.FileOutputStream;
import java.net.URL;
import java.net.URLClassLoader;
import java.sql.Connection;
import java.sql.Driver;
import java.sql.DriverManager;
import java.sql.ResultSet;
import java.sql.ResultSetMetaData;
import java.sql.Statement;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Properties;
import java.util.Set;

/** ws-next runtime module: complete JDBC database helper with driver-jar loading and schema inspection. */
public class DatabaseModule {

    private static final List<Driver> EXTRA_DRIVERS = new ArrayList<Driver>();
    private static final Map<String, ClassLoader> JAR_LOADERS = new LinkedHashMap<String, ClassLoader>();

    public Object drivers(Map args) {
        return detect_drivers(args);
    }

    public Object detect_drivers() {
        return detect_drivers(new LinkedHashMap());
    }

    public Object detect_drivers(Map args) {
        List<Object> list = new ArrayList<Object>();
        Set<String> seen = new HashSet<String>();
        try {
            ensureJar(config(args));
        } catch (Throwable ignore) {
        }
        try {
            Enumeration<Driver> en = DriverManager.getDrivers();
            while (en.hasMoreElements()) {
                addDriverInfo(list, en.nextElement(), seen);
            }
        } catch (Throwable ignore) {
        }
        synchronized (EXTRA_DRIVERS) {
            for (int i = 0; i < EXTRA_DRIVERS.size(); i++) {
                addDriverInfo(list, EXTRA_DRIVERS.get(i), seen);
            }
        }
        // Some containers keep JDBC drivers in WEB-INF/lib without registering them
        // with DriverManager; probe common driver classes through the payload ClassLoader.
        for (int i = 0; i < KNOWN_DRIVER_CLASSES.length; i++) {
            Driver d = instantiateKnownDriver(KNOWN_DRIVER_CLASSES[i]);
            if (d != null) {
                addDriverInfo(list, d, seen);
            }
        }
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("drivers", list);
        out.put("count", Integer.valueOf(list.size()));
        out.put("errorCode", "");
        out.put("errorMessage", "");
        return out;
    }

    private static void addDriverInfo(List<Object> list, Driver d, Set<String> seen) {
        if (d == null) {
            return;
        }
        Class<?> c = d.getClass();
        if (seen != null && !seen.add(c.getName())) {
            return;
        }
        Map<String, Object> m = new LinkedHashMap<String, Object>();
        m.put("name", c.getSimpleName());
        m.put("type", c.getName());
        Package p = c.getPackage();
        m.put("source", p == null ? "" : p.getName());
        m.put("version", d.getMajorVersion() + "." + d.getMinorVersion());
        list.add(m);
    }

    public Object test(Map args) {
        Map map = config(args);
        String sql = str(pick(map, "sql", "query"));
        if (sql.length() == 0) {
            String type = resolveDbType(map);
            sql = type.equals("oracle") ? "SELECT 1 FROM dual" : "SELECT 1";
        }
        return executeSql(map, sql, false);
    }

    public Object databases(Map args) {
        Map map = config(args);
        String type = resolveDbType(map);
        String sql;
        if (type.equals("mysql") || type.equals("mariadb")) {
            sql = "SHOW DATABASES";
        } else if (type.equals("postgres") || type.equals("postgresql") || type.equals("pgsql")) {
            sql = "SELECT datname FROM pg_database WHERE datistemplate = false ORDER BY datname";
        } else if (type.equals("sqlserver") || type.equals("mssql")) {
            sql = "SELECT name FROM sys.databases ORDER BY name";
        } else if (type.equals("oracle")) {
            sql = "SELECT username FROM all_users ORDER BY username";
        } else if (type.equals("sqlite")) {
            List<String> list = new ArrayList<String>();
            String db = str(pick(map, "database", "dbName", "db"));
            list.add(db);
            return listResult("databases", "Database", list);
        } else if (type.equals("h2")) {
            sql = "SELECT SCHEMA_NAME FROM INFORMATION_SCHEMA.SCHEMATA ORDER BY SCHEMA_NAME";
        } else {
            sql = "SELECT 1";
        }
        Map<String, Object> raw = executeSql(map, sql, false);
        if (Boolean.FALSE.equals(raw.get("success"))) {
            return raw;
        }
        List<String> names = firstColumn(raw);
        return listResult("databases", "Database", names);
    }

    public Object tables(Map args) {
        Map map = config(args);
        String type = resolveDbType(map);
        String database = str(pick(map, "database", "dbName", "db"));
        String sql;
        if (type.equals("mysql") || type.equals("mariadb")) {
            if (database.length() > 0) {
                sql = "SHOW TABLES FROM `" + database.replace("`", "``") + "`";
            } else {
                sql = "SHOW TABLES";
            }
        } else if (type.equals("postgres") || type.equals("postgresql") || type.equals("pgsql")) {
            sql = "SELECT table_name FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog','information_schema') ORDER BY table_name";
        } else if (type.equals("sqlserver") || type.equals("mssql")) {
            sql = "SELECT name FROM sys.tables ORDER BY name";
        } else if (type.equals("oracle")) {
            sql = "SELECT table_name FROM user_tables ORDER BY table_name";
        } else if (type.equals("sqlite")) {
            sql = "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name";
        } else if (type.equals("h2")) {
            String schema = str(pick(map, "schema"));
            if (schema.length() == 0) {
                schema = "PUBLIC";
            }
            sql = "SELECT TABLE_NAME FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = '" + schema.replace("'", "''") + "' ORDER BY TABLE_NAME";
        } else {
            sql = "SELECT 1";
        }
        Map<String, Object> raw = executeSql(map, sql, false);
        if (Boolean.FALSE.equals(raw.get("success"))) {
            return raw;
        }
        List<String> names = firstColumn(raw);
        return listResult("tables", "Table", names);
    }

    private static Map<String, Object> listResult(String key, String colName, List<String> names) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put(key, new ArrayList<Object>(names));
        List<Object> rows = new ArrayList<Object>();
        for (int i = 0; i < names.size(); i++) {
            List<Object> row = new ArrayList<Object>();
            row.add(names.get(i));
            rows.add(row);
        }
        out.put("rows", rows);
        List<Object> cols = new ArrayList<Object>();
        cols.add(colName);
        out.put("columns", cols);
        out.put("count", Integer.valueOf(names.size()));
        return out;
    }

    public Object query(Map args) {
        return executeSQLQuery(args);
    }

    public Object select(Map args) {
        return executeSQLQuery(args);
    }

    public Object executeSQLQuery(Map args) {
        Map map = config(args);
        String sql = str(pick(map, "sql", "query"));
        if (sql.length() == 0) {
            return error("invalid_args", "sql is required");
        }
        String action = str(pick(map, "action", "execMode", "mode")).toLowerCase();
        boolean update = action.equals("execute") || action.equals("update") || action.equals("exec") || action.equals("nonquery");
        return executeSql(map, sql, update && !startsQuery(sql));
    }

    public Object update(Map args) {
        return executeSQLUpdate(args);
    }

    public Object executeSQLUpdate(Map args) {
        Map map = config(args);
        String sql = str(pick(map, "sql", "query"));
        if (sql.length() == 0) {
            return error("invalid_args", "sql is required");
        }
        return executeSql(map, sql, true);
    }

    public Object execute(Map args) {
        Map map = config(args);
        String sql = str(pick(map, "sql", "query"));
        if (sql.length() == 0) {
            return error("invalid_args", "sql is required");
        }
        String action = str(pick(map, "action", "execMode", "mode")).toLowerCase();
        boolean update = action.equals("execute") || action.equals("update") || action.equals("exec") || action.equals("nonquery")
                || (!action.equals("select") && !startsQuery(sql));
        return executeSql(map, sql, update);
    }

    private static boolean startsQuery(String sql) {
        String s = sql.trim().toLowerCase();
        return s.startsWith("select") || s.startsWith("show") || s.startsWith("pragma") || s.startsWith("describe") || s.startsWith("explain") || s.startsWith("with");
    }

    private Map<String, Object> executeSql(Map map, String sql, boolean update) {
        String url = buildJdbcUrl(map);
        String user = str(pick(map, "user", "username"));
        String pass = str(pick(map, "password", "pass"));
        Connection conn = null;
        try {
            ensureJar(map);
            Properties props = new Properties();
            if (user.length() > 0) {
                props.setProperty("user", user);
            }
            if (pass.length() > 0) {
                props.setProperty("password", pass);
            }
            String explicitDriver = str(pick(map, "driverClassName", "driverClass"));
            if (explicitDriver.length() == 0) {
                String d = str(pick(map, "driver"));
                if (d.indexOf('.') > 0 && !d.toLowerCase().startsWith("jdbc:")) {
                    explicitDriver = d;
                }
            }
            if (explicitDriver.length() > 0) {
                try {
                    Class.forName(explicitDriver.trim(), true, classLoader());
                } catch (Throwable ignore) {
                }
            }
            conn = openConnection(url, props, explicitDriver);
            Statement st = conn.createStatement();
            try {
                if (update) {
                    int count = st.executeUpdate(sql);
                    Map<String, Object> out = new LinkedHashMap<String, Object>();
                    out.put("success", Boolean.TRUE);
                    out.put("affectedRows", Integer.valueOf(count));
                    out.put("updateCount", Integer.valueOf(count));
                    out.put("errorCode", "");
                    out.put("errorMessage", "");
                    return out;
                }
                boolean has = st.execute(sql);
                Map<String, Object> out = new LinkedHashMap<String, Object>();
                out.put("success", Boolean.TRUE);
                if (has) {
                    ResultSet rs = st.getResultSet();
                    try {
                        ResultSetMetaData md = rs.getMetaData();
                        int cols = md.getColumnCount();
                        List<Object> headers = new ArrayList<Object>();
                        List<Object> columns = new ArrayList<Object>();
                        List<Object> table = new ArrayList<Object>();
                        for (int i = 1; i <= cols; i++) {
                            String label = md.getColumnLabel(i);
                            if (label == null || label.length() == 0) {
                                label = md.getColumnName(i);
                            }
                            headers.add(label);
                            columns.add(label);
                            Map<String, Object> col = new LinkedHashMap<String, Object>();
                            col.put("name", label);
                            col.put("type", Integer.valueOf(md.getColumnType(i)));
                            col.put("typeName", md.getColumnTypeName(i));
                            table.add(col);
                        }
                        List<Object> rows = new ArrayList<Object>();
                        while (rs.next()) {
                            List<Object> row = new ArrayList<Object>();
                            for (int i = 1; i <= cols; i++) {
                                Object v = rs.getObject(i);
                                if (v == null) {
                                    row.add(null);
                                } else if (v instanceof byte[]) {
                                    row.add(new String((byte[]) v, "UTF-8"));
                                } else if (v instanceof java.sql.Clob) {
                                    row.add(clobToString((java.sql.Clob) v));
                                } else {
                                    row.add(String.valueOf(v));
                                }
                            }
                            rows.add(row);
                        }
                        out.put("headers", headers);
                        out.put("columns", columns);
                        out.put("table", table);
                        out.put("rows", rows);
                        out.put("rowCount", Integer.valueOf(rows.size()));
                    } finally {
                        rs.close();
                    }
                } else {
                    int count = st.getUpdateCount();
                    out.put("headers", new ArrayList<Object>());
                    out.put("columns", new ArrayList<Object>());
                    out.put("rows", new ArrayList<Object>());
                    out.put("rowCount", Integer.valueOf(0));
                    out.put("affectedRows", Integer.valueOf(count));
                }
                out.put("errorCode", "");
                out.put("errorMessage", "");
                return out;
            } finally {
                st.close();
            }
        } catch (Throwable t) {
            Map<String, Object> out = error("error", String.valueOf(t));
            out.put("errorCode", t.getClass().getName());
            out.put("errorMessage", t.getMessage() == null ? String.valueOf(t) : t.getMessage());
            return out;
        } finally {
            if (conn != null) {
                try {
                    conn.close();
                } catch (Throwable ignore) {
                }
            }
        }
    }

    private static String clobToString(java.sql.Clob clob) throws Exception {
        java.io.Reader r = clob.getCharacterStream();
        StringBuilder sb = new StringBuilder();
        char[] buf = new char[1024];
        int n;
        while ((n = r.read(buf)) != -1) {
            sb.append(buf, 0, n);
        }
        r.close();
        return sb.toString();
    }

    private Connection openConnection(String url, Properties props, String explicitDriver) throws Exception {
        Throwable last = null;
        try {
            if (explicitDriver.length() > 0) {
                Class<?> c = Class.forName(explicitDriver.trim(), true, classLoader());
                Driver d = (Driver) c.newInstance();
                if (d.acceptsURL(url)) {
                    return d.connect(url, props);
                }
            }
        } catch (Throwable t) {
            last = t;
        }
        List<Driver> candidates = new ArrayList<Driver>();
        synchronized (EXTRA_DRIVERS) {
            candidates.addAll(EXTRA_DRIVERS);
        }
        try {
            Enumeration<Driver> en = DriverManager.getDrivers();
            while (en.hasMoreElements()) {
                candidates.add(en.nextElement());
            }
        } catch (Throwable ignore) {
        }
        for (int i = 0; i < candidates.size(); i++) {
            try {
                Driver d = candidates.get(i);
                if (d.acceptsURL(url)) {
                    Connection c = d.connect(url, props);
                    if (c != null) {
                        return c;
                    }
                }
            } catch (Throwable t) {
                last = t;
            }
        }
        // Load a matching driver class from the target classpath even if the
        // container never registered it with DriverManager (common for WEB-INF/lib jars).
        String[] urlCandidates = driverClassCandidatesForUrl(url);
        for (int i = 0; i < urlCandidates.length; i++) {
            Driver d = instantiateKnownDriver(urlCandidates[i]);
            if (d == null) {
                continue;
            }
            try {
                if (d.acceptsURL(url)) {
                    Connection c = d.connect(url, props);
                    if (c != null) {
                        return c;
                    }
                }
            } catch (Throwable t) {
                last = t;
            }
        }
        try {
            return DriverManager.getConnection(url, props);
        } catch (Throwable t) {
            last = t;
        }
        if (url != null && url.toLowerCase().startsWith("jdbc:sqlserver:")) {
            String jtdsUrl = toJtdsUrl(url);
            if (jtdsUrl != null) {
                Driver jtds = instantiateKnownDriver("net.sourceforge.jtds.jdbc.Driver");
                if (jtds == null) {
                    synchronized (EXTRA_DRIVERS) {
                        for (int i = 0; i < EXTRA_DRIVERS.size(); i++) {
                            Driver d = EXTRA_DRIVERS.get(i);
                            if ("net.sourceforge.jtds.jdbc.Driver".equals(d.getClass().getName())) {
                                jtds = d;
                                break;
                            }
                        }
                    }
                }
                if (jtds != null) {
                    try {
                        if (jtds.acceptsURL(jtdsUrl)) {
                            Connection c = jtds.connect(jtdsUrl, props);
                            if (c != null) {
                                return c;
                            }
                        }
                    } catch (Throwable t) {
                        last = t;
                    }
                }
            }
        }
        throw new java.sql.SQLException("no suitable driver for " + url + (last == null ? "" : " (" + last + ")"));
    }

    private static void ensureJar(Map map) throws Exception {
        String hint = str(pick(map, "driver", "type", "dbType", "driverClassName"));
        if (hint.length() == 0) {
            hint = "mysql";
        }
        loadDriverJar(str(pick(map, "driverJarBase64", "driverJar", "jarBase64")), str(pick(map, "driverJarName", "jarName")), hint);
        String fb = str(pick(map, "fallbackJarBase64", "fallbackJar", "extraJarBase64", "extraJar"));
        if (fb.length() > 0) {
            loadDriverJar(fb, str(pick(map, "fallbackJarName", "extraJarName", "fallbackJarFilename")), hint);
        }
        String fb2 = str(pick(map, "fallbackJar2Base64", "fallbackJar2", "extraJar2Base64", "extraJar2"));
        if (fb2.length() > 0) {
            loadDriverJar(fb2, str(pick(map, "fallbackJar2Name", "extraJar2Name")), hint);
        }
    }

    private static void loadDriverJar(String b64, String name, String hint) throws Exception {
        if (b64 == null || b64.length() == 0) {
            return;
        }
        if (name == null || name.length() == 0) {
            name = "driver_" + Integer.toHexString(b64.hashCode()) + ".jar";
        }
        if (JAR_LOADERS.containsKey(name)) {
            return;
        }
        byte[] bytes = zq7kx.Wb64.decode(b64.replaceAll("\\s+", ""));
        File f = File.createTempFile("zq7kx_driver_", ".jar");
        FileOutputStream fos = new FileOutputStream(f);
        try {
            fos.write(bytes);
        } finally {
            fos.close();
        }
        f.deleteOnExit();
        URLClassLoader cl = new URLClassLoader(new URL[] {f.toURI().toURL()}, DatabaseModule.class.getClassLoader());
        JAR_LOADERS.put(name, cl);
        String[] candidates = driverClassCandidates(hint);
        for (int i = 0; i < candidates.length; i++) {
            loadDriverClass(candidates[i], cl);
        }
        // Also scan all known driver classes in the jar so the jar works even
        // when the requested hint (e.g. fallback jTDS/old mssql) is approximate.
        for (int i = 0; i < KNOWN_DRIVER_CLASSES.length; i++) {
            loadDriverClass(KNOWN_DRIVER_CLASSES[i], cl);
        }
    }

    private static void loadDriverClass(String className, ClassLoader cl) {
        try {
            Class<?> dc = Class.forName(className, true, cl);
            Object o = dc.newInstance();
            if (!(o instanceof Driver)) {
                return;
            }
            Driver d = (Driver) o;
            synchronized (EXTRA_DRIVERS) {
                for (int i = 0; i < EXTRA_DRIVERS.size(); i++) {
                    if (EXTRA_DRIVERS.get(i).getClass().getName().equals(d.getClass().getName())) {
                        return;
                    }
                }
                EXTRA_DRIVERS.add(d);
            }
        } catch (Throwable ignore) {
        }
    }

    private static ClassLoader classLoader() {
        ClassLoader cl = Thread.currentThread().getContextClassLoader();
        if (cl == null) {
            cl = DatabaseModule.class.getClassLoader();
        }
        return cl;
    }

    private static final String[] KNOWN_DRIVER_CLASSES = new String[] {
        "com.mysql.jdbc.Driver",
        "com.mysql.cj.jdbc.Driver",
        "com.mysql.fabric.jdbc.FabricMySQLDriver",
        "org.mariadb.jdbc.Driver",
        "org.postgresql.Driver",
        "org.h2.Driver",
        "org.sqlite.JDBC",
        "com.microsoft.sqlserver.jdbc.SQLServerDriver",
        "oracle.jdbc.OracleDriver",
        "oracle.jdbc.driver.OracleDriver",
        "dm.jdbc.driver.DmDriver",
        "com.kingbase8.Driver",
        "com.kingbase.Driver",
        "net.sourceforge.jtds.jdbc.Driver",
        "com.ibm.db2.jcc.DB2Driver"
    };

    private static Driver instantiateKnownDriver(String className) {
        if (className == null || className.trim().length() == 0) {
            return null;
        }
        ClassLoader[] loaders = new ClassLoader[] { classLoader(), DatabaseModule.class.getClassLoader(), ClassLoader.getSystemClassLoader() };
        for (int i = 0; i < loaders.length; i++) {
            ClassLoader cl = loaders[i];
            if (cl == null) {
                continue;
            }
            boolean dup = false;
            for (int j = 0; j < i; j++) {
                if (loaders[j] == cl) {
                    dup = true;
                    break;
                }
            }
            if (dup) {
                continue;
            }
            try {
                Class<?> c = Class.forName(className.trim(), true, cl);
                Object o = c.newInstance();
                if (o instanceof Driver) {
                    return (Driver) o;
                }
            } catch (Throwable ignore) {
            }
        }
        return null;
    }

    private static String[] driverClassCandidatesForUrl(String url) {
        String u = url == null ? "" : url.toLowerCase();
        if (u.startsWith("jdbc:mysql:") || u.startsWith("jdbc:mariadb:")) {
            return new String[] {"com.mysql.cj.jdbc.Driver", "com.mysql.jdbc.Driver", "org.mariadb.jdbc.Driver"};
        }
        if (u.startsWith("jdbc:postgresql:")) {
            return new String[] {"org.postgresql.Driver"};
        }
        if (u.startsWith("jdbc:sqlserver:") || u.startsWith("jdbc:jtds:")) {
            return new String[] {"com.microsoft.sqlserver.jdbc.SQLServerDriver", "net.sourceforge.jtds.jdbc.Driver"};
        }
        if (u.startsWith("jdbc:oracle:")) {
            return new String[] {"oracle.jdbc.OracleDriver", "oracle.jdbc.driver.OracleDriver"};
        }
        if (u.startsWith("jdbc:h2:")) {
            return new String[] {"org.h2.Driver"};
        }
        if (u.startsWith("jdbc:sqlite:")) {
            return new String[] {"org.sqlite.JDBC"};
        }
        if (u.startsWith("jdbc:dm:")) {
            return new String[] {"dm.jdbc.driver.DmDriver"};
        }
        if (u.startsWith("jdbc:kingbase")) {
            return new String[] {"com.kingbase8.Driver", "com.kingbase.Driver"};
        }
        return driverClassCandidates(u);
    }

    private static String[] driverClassCandidates(String hint) {
        String h = hint.toLowerCase();
        if (h.indexOf("mysql") >= 0 || h.indexOf("mariadb") >= 0) {
            return new String[] {"com.mysql.jdbc.Driver", "com.mysql.cj.jdbc.Driver", "com.mysql.fabric.jdbc.FabricMySQLDriver"};
        }
        if (h.indexOf("postgres") >= 0 || h.indexOf("pgsql") >= 0) {
            return new String[] {"org.postgresql.Driver"};
        }
        if (h.indexOf("h2") >= 0) {
            return new String[] {"org.h2.Driver"};
        }
        if (h.indexOf("sqlite") >= 0) {
            return new String[] {"org.sqlite.JDBC"};
        }
        if (h.indexOf("jtds") >= 0) {
            return new String[] {"net.sourceforge.jtds.jdbc.Driver"};
        }
        if (h.indexOf("sqlserver") >= 0 || h.indexOf("mssql") >= 0) {
            return new String[] {"com.microsoft.sqlserver.jdbc.SQLServerDriver", "net.sourceforge.jtds.jdbc.Driver"};
        }
        if (h.indexOf("oracle") >= 0) {
            return new String[] {"oracle.jdbc.OracleDriver", "oracle.jdbc.driver.OracleDriver"};
        }
        if (h.equals("dm") || h.indexOf("dameng") >= 0 || h.indexOf("dm dbms") >= 0) {
            return new String[] {"dm.jdbc.driver.DmDriver"};
        }
        if (h.indexOf("kingbase") >= 0) {
            return new String[] {"com.kingbase8.Driver", "com.kingbase.Driver"};
        }
        return new String[0];
    }

    private static String toJtdsUrl(String url) {
        if (url == null) {
            return null;
        }
        String lower = url.toLowerCase();
        if (!lower.startsWith("jdbc:sqlserver://")) {
            return null;
        }
        String rest = url.substring("jdbc:sqlserver://".length());
        String[] parts = rest.split(";");
        if (parts.length == 0 || parts[0].trim().length() == 0) {
            return null;
        }
        String addr = parts[0].trim();
        String instance = "";
        int bs = addr.indexOf('\\');
        if (bs >= 0) {
            instance = addr.substring(bs + 1).trim();
            addr = addr.substring(0, bs).trim();
        }
        String db = "";
        for (int i = 1; i < parts.length; i++) {
            String p = parts[i];
            int eq = p.indexOf('=');
            if (eq <= 0) {
                continue;
            }
            String k = p.substring(0, eq).trim().toLowerCase();
            String v = p.substring(eq + 1).trim();
            if ((k.equals("databasename") || k.equals("database")) && db.length() == 0) {
                db = v;
            }
        }
        String jtds = "jdbc:jtds:sqlserver://" + addr + "/" + db;
        if (instance.length() > 0) {
            jtds += ";instance=" + instance;
        }
        return jtds + ";useUnicode=true;characterEncoding=UTF-8";
    }

    private static Map config(Map args) {
        if (args == null) {
            return new LinkedHashMap();
        }
        Map merged = new LinkedHashMap();
        Object cobj = args.get("connection");
        if (cobj instanceof Map) {
            merged.putAll((Map) cobj);
        }
        merged.putAll(args);
        return merged;
    }

    private static String resolveDbType(Map map) {
        String hint = str(pick(map, "driver", "type", "dbType", "driverClassName")).toLowerCase();
        String url = str(pick(map, "jdbcUrl", "url", "connectionString")).toLowerCase();
        String s = hint + " " + url;
        if (s.indexOf("mysql") >= 0 || s.indexOf("mariadb") >= 0) return "mysql";
        if (s.indexOf("postgres") >= 0 || s.indexOf("pgsql") >= 0) return "postgres";
        if (s.indexOf("sqlserver") >= 0 || s.indexOf("mssql") >= 0 || s.indexOf("jtds") >= 0) return "sqlserver";
        if (s.indexOf("oracle") >= 0) return "oracle";
        if (s.indexOf("sqlite") >= 0) return "sqlite";
        if (s.indexOf("h2") >= 0) return "h2";
        if (s.indexOf("dameng") >= 0 || hint.equals("dm")) return "dm";
        if (s.indexOf("kingbase") >= 0) return "kingbase";
        return hint;
    }

    private static String buildJdbcUrl(Map map) {
        String url = str(pick(map, "jdbcUrl", "url", "connectionString"));
        if (url.startsWith("jdbc:")) {
            return url;
        }
        String driver = str(pick(map, "driver", "type", "dbType", "driverClassName"));
        if (driver.startsWith("jdbc:")) {
            return driver;
        }
        String type = resolveDbType(map);
        String host = str(pick(map, "host", "hostname"));
        if (host.length() == 0) {
            host = "127.0.0.1";
        }
        int port = 0;
        Object portObj = pick(map, "port");
        if (portObj != null) {
            try {
                port = Integer.parseInt(String.valueOf(portObj).trim());
            } catch (Throwable ignore) {
            }
        }
        String db = str(pick(map, "database", "dbName", "db", "schema"));
        String charset = str(pick(map, "charset", "encoding"));
        if (charset.length() == 0) {
            charset = "utf8";
        }
        if (type.equals("mysql") || type.equals("mariadb")) {
            if (port <= 0) port = 3306;
            return "jdbc:mysql://" + host + ":" + port + "/" + db + "?useUnicode=true&characterEncoding=" + charset + "&useSSL=false&allowPublicKeyRetrieval=true&serverTimezone=UTC";
        }
        if (type.equals("postgres") || type.equals("postgresql") || type.equals("pgsql")) {
            if (port <= 0) port = 5432;
            return "jdbc:postgresql://" + host + ":" + port + "/" + db;
        }
        if (type.equals("sqlserver") || type.equals("mssql")) {
            if (port <= 0) port = 1433;
            String jdbc = "jdbc:sqlserver://" + host + ":" + port;
            if (db.length() > 0) jdbc += ";databaseName=" + db;
            // mssql-jdbc 10.2+ defaults to encrypt=true with strict certificate checks;
            // allow self-signed/local SQL Server certificates like the other drivers.
            jdbc += ";encrypt=false;trustServerCertificate=true";
            return jdbc;
        }
        if (type.equals("oracle")) {
            if (port <= 0) port = 1521;
            return "jdbc:oracle:thin:@" + host + ":" + port + ":" + db;
        }
        if (type.equals("sqlite")) {
            return "jdbc:sqlite:" + db;
        }
        if (type.equals("h2")) {
            if (db.length() == 0) {
                db = "mem:zq7kx";
            }
            if (db.startsWith("jdbc:h2:")) {
                return db;
            }
            if (db.startsWith("mem:") && db.indexOf(';') < 0) {
                return "jdbc:h2:" + db + ";DB_CLOSE_DELAY=-1";
            }
            return "jdbc:h2:" + db;
        }
        if (type.equals("dm")) {
            if (port <= 0) port = 5236;
            return "jdbc:dm://" + host + ":" + port + "/" + db;
        }
        if (type.equals("kingbase")) {
            if (port <= 0) port = 54321;
            return "jdbc:kingbase8://" + host + ":" + port + "/" + db;
        }
        return "jdbc:" + type + "://" + host + ":" + port + "/" + db;
    }

    private static Object pick(Map map, String... keys) {
        if (map == null) {
            return null;
        }
        for (int i = 0; i < keys.length; i++) {
            Object v = map.get(keys[i]);
            if (v != null && String.valueOf(v).length() > 0) {
                return v;
            }
        }
        return null;
    }

    private static List<String> firstColumn(Map<String, Object> raw) {
        List<String> names = new ArrayList<String>();
        Object rowsObj = raw.get("rows");
        if (rowsObj instanceof List) {
            List rows = (List) rowsObj;
            for (int i = 0; i < rows.size(); i++) {
                Object r = rows.get(i);
                if (r instanceof List && !((List) r).isEmpty()) {
                    Object v = ((List) r).get(0);
                    if (v != null) {
                        names.add(String.valueOf(v));
                    }
                }
            }
        }
        return names;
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
        out.put("errorCode", code);
        out.put("errorMessage", message);
        return out;
    }
}
