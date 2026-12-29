(function (ctx) {
  const cp = require('child_process');
  const { pick, intArg, boolArg } = ctx;
  function normalizeRowValue(v) {
    if (v === null || v === undefined) return null;
    if (Buffer.isBuffer(v)) return v.toString('utf8');
    if (v instanceof Date) return v.toISOString();
    if (typeof v === 'object') {
      try { return JSON.stringify(v); } catch (e) { return String(v); }
    }
    return String(v);
  }

function dbConfig(args) {
  const map = {};
  if (args && args.connection && typeof args.connection === 'object') {
    Object.keys(args.connection).forEach(function (k) { map[k] = args.connection[k]; });
  }
  if (args && typeof args === 'object') {
    Object.keys(args).forEach(function (k) { if (k !== 'connection') map[k] = args[k]; });
  }
  return map;
}

function dbResolveType(map) {
  const hint = pick(map, ['driver', 'type', 'dbType', 'driverClassName']).toLowerCase();
  const url = pick(map, ['jdbcUrl', 'url', 'connectionString']).toLowerCase();
  const s = hint + ' ' + url;
  if (s.indexOf('mysql') >= 0 || s.indexOf('mariadb') >= 0) return 'mysql';
  if (s.indexOf('postgres') >= 0 || s.indexOf('pgsql') >= 0) return 'postgres';
  if (s.indexOf('sqlserver') >= 0 || s.indexOf('mssql') >= 0 || s.indexOf('jtds') >= 0) return 'sqlserver';
  if (s.indexOf('oracle') >= 0) return 'oracle';
  if (s.indexOf('sqlite') >= 0) return 'sqlite';
  if (s.indexOf('h2') >= 0) return 'h2';
  if (s.indexOf('dameng') >= 0 || hint === 'dm') return 'dm';
  if (s.indexOf('kingbase') >= 0) return 'kingbase';
  if (hint === 'pg') return 'postgres';
  if (hint === 'mysql2') return 'mysql';
  return hint;
}

function dbStartsQuery(sql) {
  const s = String(sql || '').trim().toLowerCase();
  return s.indexOf('select') === 0 || s.indexOf('show') === 0 || s.indexOf('pragma') === 0 ||
    s.indexOf('describe') === 0 || s.indexOf('explain') === 0 || s.indexOf('with') === 0;
}

function dbErr(code, message) {
  return {
    success: false, error: message, errorCode: code, errorMessage: message
  };
}

function dbQueryResult(cols, rows) {
  return {
    success: true,
    headers: cols,
    columns: cols,
    table: cols.map(function (c) { return { name: c, type: 0, typeName: '' }; }),
    rows: rows,
    rowCount: rows.length,
    errorCode: '', errorMessage: ''
  };
}

function dbUpdateResult(count) {
  return {
    success: true, affectedRows: count, updateCount: count,
    errorCode: '', errorMessage: ''
  };
}

function dbListResult(key, colName, names) {
  return {
    success: true,
    [key]: names,
    rows: names.map(function (n) { return [n]; }),
    columns: [colName],
    count: names.length,
    errorCode: '', errorMessage: ''
  };
}

function dbFirstColumn(raw) {
  const out = [];
  const rows = raw && raw.rows;
  if (Array.isArray(rows)) {
    rows.forEach(function (r) {
      if (Array.isArray(r) && r.length > 0 && r[0] !== null && r[0] !== undefined) out.push(String(r[0]));
    });
  }
  return out;
}

function tryRequire(name) {
  try { return require(name); } catch (e) { return null; }
}

function dbDrivers() {
  const list = [];
  const nodeSqlite = tryRequire('node:sqlite');
  if (nodeSqlite && nodeSqlite.DatabaseSync) {
    list.push({ name: 'node:sqlite', type: 'sqlite', source: 'builtin', version: process.version });
  } else {
    const t = cp.spawnSync('sqlite3', ['-version'], { windowsHide: true });
    if (t.status === 0) list.push({ name: 'sqlite3', type: 'sqlite', source: 'cli', version: '' });
  }
  if (tryRequire('mysql2')) list.push({ name: 'mysql2', type: 'mysql', source: 'npm', version: '' });
  if (tryRequire('mysql')) list.push({ name: 'mysql', type: 'mysql', source: 'npm', version: '' });
  if (tryRequire('pg')) list.push({ name: 'pg', type: 'postgres', source: 'npm', version: '' });
  if (tryRequire('mssql')) list.push({ name: 'mssql', type: 'sqlserver', source: 'npm', version: '' });
  if (tryRequire('oracledb')) list.push({ name: 'oracledb', type: 'oracle', source: 'npm', version: '' });
  return { success: true, drivers: list, count: list.length, errorCode: '', errorMessage: '' };
}

async function dbExecute(map, sql, update) {
  if (!sql) return dbErr('invalid_args', 'sql is required');
  const type = dbResolveType(map);
  try {
    if (type === 'sqlite') return await dbExecuteSqlite(map, sql, update);
    if (type === 'mysql' || type === 'mariadb') return await dbExecuteMysql(map, sql, update);
    if (type === 'postgres' || type === 'postgresql' || type === 'pgsql') return await dbExecutePostgres(map, sql, update);
    if (type === 'sqlserver' || type === 'mssql') return await dbExecuteMssql(map, sql, update);
    if (type === 'oracle') return await dbExecuteOracle(map, sql, update);
    return dbErr('DRIVER_MISSING', 'database driver not available on target for type: ' + (type || '(empty)'));
  } catch (e) {
    const msg = e && e.message ? e.message : String(e);
    return dbErr('error', msg);
  }
}

async function dbExecuteSqlite(map, sql, update) {
  let file = pick(map, ['database', 'dbName', 'db', 'path', 'file']);
  if (!file) {
    const url = pick(map, ['jdbcUrl', 'url', 'connectionString']);
    if (url.indexOf('jdbc:sqlite:') === 0) file = url.slice('jdbc:sqlite:'.length);
    else if (url) file = url;
  }
  if (!file) file = ':memory:';
  const nodeSqlite = tryRequire('node:sqlite');
  if (nodeSqlite && nodeSqlite.DatabaseSync) {
    const db = new nodeSqlite.DatabaseSync(file);
    try {
      if (update) {
        db.exec(sql);
        let count = 0;
        try { count = Number(db.prepare('SELECT changes() AS c').get().c); } catch (e) {}
        return dbUpdateResult(count);
      }
      const stmt = db.prepare(sql);
      const rawRows = stmt.all();
      let cols = [];
      if (typeof stmt.columns === 'function') {
        try { cols = stmt.columns().map(function (c) { return c.name; }); } catch (e) {}
      }
      if (cols.length === 0 && rawRows.length > 0) cols = Object.keys(rawRows[0]);
      const rows = rawRows.map(function (r) { return cols.map(function (c) { return normalizeRowValue(r[c]); }); });
      return dbQueryResult(cols, rows);
    } finally {
      try { db.close(); } catch (e) {}
    }
  }
  // Fallback: sqlite3 CLI
  const probe = cp.spawnSync('sqlite3', ['-version'], { windowsHide: true });
  if (probe.status !== 0) return dbErr('DRIVER_MISSING', 'sqlite driver unavailable on target (requires Node >= 22.5 node:sqlite or sqlite3 CLI)');
  if (update) {
    const r = cp.spawnSync('sqlite3', [file, sql], { windowsHide: true, maxBuffer: 32 * 1024 * 1024 });
    if (r.status !== 0) return dbErr('error', r.stderr ? r.stderr.toString('utf8') : 'sqlite3 failed');
    let count = 0;
    const c = cp.spawnSync('sqlite3', [file, 'SELECT changes()'], { windowsHide: true });
    if (c.status === 0) count = parseInt(String(c.stdout || '').trim(), 10) || 0;
    return dbUpdateResult(count);
  }
  const r = cp.spawnSync('sqlite3', ['-json', file, sql], { windowsHide: true, maxBuffer: 32 * 1024 * 1024 });
  if (r.status !== 0) return dbErr('error', r.stderr ? r.stderr.toString('utf8') : 'sqlite3 failed');
  const text = String(r.stdout || '').trim();
  if (!text) return dbQueryResult([], []);
  let arr;
  try { arr = JSON.parse(text); } catch (e) { return dbErr('error', 'sqlite3 json output invalid'); }
  const cols = arr.length > 0 ? Object.keys(arr[0]) : [];
  const rows = arr.map(function (o) { return cols.map(function (c) { return normalizeRowValue(o[c]); }); });
  return dbQueryResult(cols, rows);
}

async function dbExecuteMysql(map, sql, update) {
  const host = pick(map, ['host', 'hostname']) || '127.0.0.1';
  const port = intArg(map, 'port', 3306) || 3306;
  const user = pick(map, ['user', 'username']);
  const password = pick(map, ['password', 'pass']);
  const database = pick(map, ['database', 'dbName', 'db']);
  const mysql2 = tryRequire('mysql2/promise');
  if (mysql2) {
    const conn = await mysql2.createConnection({ host: host, port: port, user: user, password: password, database: database || undefined });
    try {
      const [rows, fields] = await conn.execute(sql);
      if (Array.isArray(rows)) {
        const cols = fields ? fields.map(function (f) { return f.name; }) : (rows.length ? Object.keys(rows[0]) : []);
        const table = rows.map(function (r) { return cols.map(function (c) { return normalizeRowValue(r[c]); }); });
        return dbQueryResult(cols, table);
      }
      const affected = rows && typeof rows.affectedRows === 'number' ? rows.affectedRows : 0;
      return dbUpdateResult(affected);
    } finally { try { await conn.end(); } catch (e) {} }
  }
  const mysqlLegacy = tryRequire('mysql');
  if (mysqlLegacy) {
    const conn = mysqlLegacy.createConnection({ host: host, port: port, user: user, password: password, database: database || undefined });
    return await new Promise(function (resolve) {
      conn.connect(function (err) {
        if (err) { resolve(dbErr('error', String(err.message || err))); return; }
        conn.query(sql, function (err2, rows, fields) {
          try { conn.end(); } catch (e) {}
          if (err2) { resolve(dbErr('error', String(err2.message || err2))); return; }
          if (Array.isArray(rows)) {
            const cols = fields ? fields.map(function (f) { return f.name; }) : (rows.length ? Object.keys(rows[0]) : []);
            const table = rows.map(function (r) { return cols.map(function (c) { return normalizeRowValue(r[c]); }); });
            resolve(dbQueryResult(cols, table));
          } else {
            resolve(dbUpdateResult(rows && typeof rows.affectedRows === 'number' ? rows.affectedRows : 0));
          }
        });
      });
    });
  }
  return dbErr('DRIVER_MISSING', 'mysql driver not installed on target (npm i mysql2 or mysql)');
}

async function dbExecutePostgres(map, sql, update) {
  const pg = tryRequire('pg');
  if (!pg) return dbErr('DRIVER_MISSING', 'postgres driver not installed on target (npm i pg)');
  const host = pick(map, ['host', 'hostname']) || '127.0.0.1';
  const port = intArg(map, 'port', 5432) || 5432;
  const user = pick(map, ['user', 'username']);
  const password = pick(map, ['password', 'pass']);
  const database = pick(map, ['database', 'dbName', 'db']);
  const client = new pg.Client({ host: host, port: port, user: user, password: password, database: database || undefined });
  await client.connect();
  try {
    const result = await client.query(sql);
    if (Array.isArray(result.rows)) {
      const cols = result.fields ? result.fields.map(function (f) { return f.name; }) : (result.rows.length ? Object.keys(result.rows[0]) : []);
      const table = result.rows.map(function (r) { return cols.map(function (c) { return normalizeRowValue(r[c]); }); });
      return dbQueryResult(cols, table);
    }
    return dbUpdateResult(result.rowCount || 0);
  } finally { try { await client.end(); } catch (e) {} }
}

async function dbExecuteMssql(map, sql, update) {
  const mssql = tryRequire('mssql');
  if (!mssql) return dbErr('DRIVER_MISSING', 'sqlserver driver not installed on target (npm i mssql)');
  const host = pick(map, ['host', 'hostname']) || '127.0.0.1';
  const port = intArg(map, 'port', 1433) || 1433;
  const pool = await mssql.connect({
    server: host, port: port,
    user: pick(map, ['user', 'username']),
    password: pick(map, ['password', 'pass']),
    database: pick(map, ['database', 'dbName', 'db']) || undefined,
    options: { trustServerCertificate: true, encrypt: false }
  });
  try {
    const result = await pool.request().query(sql);
    if (result.recordset) {
      const cols = result.recordset.columns ? Object.keys(result.recordset.columns) : (result.recordset.length ? Object.keys(result.recordset[0]) : []);
      const table = result.recordset.map(function (r) { return cols.map(function (c) { return normalizeRowValue(r[c]); }); });
      return dbQueryResult(cols, table);
    }
    return dbUpdateResult(result.rowsAffected && result.rowsAffected[0] ? result.rowsAffected[0] : 0);
  } finally { try { await pool.close(); } catch (e) {} }
}

async function dbExecuteOracle(map, sql, update) {
  const oracledb = tryRequire('oracledb');
  if (!oracledb) return dbErr('DRIVER_MISSING', 'oracle driver not installed on target (npm i oracledb)');
  const host = pick(map, ['host', 'hostname']) || '127.0.0.1';
  const port = intArg(map, 'port', 1521) || 1521;
  const database = pick(map, ['database', 'dbName', 'db', 'serviceName']);
  const conn = await oracledb.getConnection({
    user: pick(map, ['user', 'username']),
    password: pick(map, ['password', 'pass']),
    connectString: host + ':' + port + '/' + database
  });
  try {
    const result = await conn.execute(sql, [], { outFormat: oracledb.OUT_FORMAT_ARRAY, autoCommit: true });
    if (result.rows) {
      const cols = result.metaData ? result.metaData.map(function (m) { return m.name; }) : [];
      const table = result.rows.map(function (r) { return r.map(normalizeRowValue); });
      return dbQueryResult(cols, table);
    }
    return dbUpdateResult(result.rowsAffected || 0);
  } finally { try { await conn.close(); } catch (e) {} }
}
  return {
    drivers: function () { return dbDrivers(); },
    detect_drivers: function () { return dbDrivers(); },
    test: async function (args) {
      const map = dbConfig(args);
      const sql = pick(map, ['sql', 'query']) || 'SELECT 1';
      return await dbExecute(map, sql, false);
    },
    databases: async function (args) {
      const map = dbConfig(args);
      const type = dbResolveType(map);
      if (type === 'sqlite') {
        const db = pick(map, ['database', 'dbName', 'db', 'path']);
        return dbListResult('databases', 'Database', [db]);
      }
      let sql = 'SELECT 1';
      if (type === 'mysql' || type === 'mariadb') sql = 'SHOW DATABASES';
      else if (type === 'postgres' || type === 'postgresql' || type === 'pgsql') sql = 'SELECT datname FROM pg_database WHERE datistemplate = false ORDER BY datname';
      else if (type === 'sqlserver' || type === 'mssql') sql = 'SELECT name FROM sys.databases ORDER BY name';
      else if (type === 'oracle') sql = 'SELECT username FROM all_users ORDER BY username';
      else if (type === 'h2') sql = 'SELECT SCHEMA_NAME FROM INFORMATION_SCHEMA.SCHEMATA ORDER BY SCHEMA_NAME';
      const raw = await dbExecute(map, sql, false);
      if (raw.success === false) return raw;
      return dbListResult('databases', 'Database', dbFirstColumn(raw));
    },
    tables: async function (args) {
      const map = dbConfig(args);
      const type = dbResolveType(map);
      const database = pick(map, ['database', 'dbName', 'db']);
      let sql = 'SELECT 1';
      if (type === 'mysql' || type === 'mariadb' || type === 'mysql2') {
        sql = database ? 'SHOW TABLES FROM `' + database.replace(/`/g, '``') + '`' : 'SHOW TABLES';
      } else if (type === 'postgres' || type === 'postgresql' || type === 'pgsql' || type === 'pg') {
        sql = "SELECT table_name FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog','information_schema') ORDER BY table_name";
      } else if (type === 'sqlserver' || type === 'mssql') {
        sql = 'SELECT name FROM sys.tables ORDER BY name';
      } else if (type === 'oracle') {
        sql = 'SELECT table_name FROM user_tables ORDER BY table_name';
      } else if (type === 'sqlite') {
        sql = "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name";
      } else if (type === 'h2') {
        const schema = pick(map, ['schema']) || 'PUBLIC';
        sql = "SELECT TABLE_NAME FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = '" + schema.replace(/'/g, "''") + "' ORDER BY TABLE_NAME";
      }
      const raw = await dbExecute(map, sql, false);
      if (raw.success === false) return raw;
      return dbListResult('tables', 'Table', dbFirstColumn(raw));
    },
    query: async function (args) { return await dbExecute(dbConfig(args), pick(dbConfig(args), ['sql', 'query']), false); },
    select: async function (args) { return await MODULES.database.query(args); },
    update: async function (args) { return await dbExecute(dbConfig(args), pick(dbConfig(args), ['sql', 'query']), true); },
    execute: async function (args) {
      const map = dbConfig(args);
      const sql = pick(map, ['sql', 'query']);
      if (!sql) return dbErr('invalid_args', 'sql is required');
      const action = pick(map, ['action', 'execMode', 'mode']).toLowerCase();
      const update = action === 'execute' || action === 'update' || action === 'exec' || action === 'nonquery' ||
        (action !== 'select' && !dbStartsQuery(sql));
      return await dbExecute(map, sql, update);
    }
  };
})
