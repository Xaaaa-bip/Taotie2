(function (ctx) {
  const fs = require('fs');
  const path = require('path');
  const { pick, intArg, boolArg, isWin, fmtTime } = ctx;
  return {
    list: function (args) {
      const p = pick(args, ['path', 'dir', 'directory']) || '.';
      const items = fs.readdirSync(p, { withFileTypes: true });
      const entries = [];
      for (let i = 0; i < items.length; i++) {
        const it = items[i];
        const full = path.join(p, it.name);
        let st = null;
        try { st = fs.statSync(full); } catch (e) {}
        entries.push({
          name: it.name,
          path: full,
          dir: it.isDirectory(),
          isDir: it.isDirectory(),
          size: st ? st.size : 0,
          modifiedAt: st ? Math.floor(st.mtimeMs / 1000) : 0,
          lastModified: st ? fmtTime(st.mtimeMs) : '',
          permission: ''
        });
      }
      const abs = path.resolve(p);
      return { success: true, path: abs, entries: entries };
    },
    read: function (args) {
      const p = pick(args, ['path']);
      if (!p) return { success: false, error: 'path is required' };
      const st = fs.statSync(p);
      const full = boolArg(args, 'full', false);
      const maxCap = 5 * 1024 * 1024;
      let offset = intArg(args, 'offset', 0);
      if (offset < 0) offset = 0;
      if (offset > st.size) offset = st.size;
      let maxBytes = intArg(args, 'maxBytes', full ? (st.size || 1) : maxCap);
      if (maxBytes <= 0) maxBytes = maxCap;
      if (!full && maxBytes > maxCap) maxBytes = maxCap;
      const toRead = Math.min(maxBytes, st.size - offset);
      const buf = Buffer.alloc(toRead);
      if (toRead > 0) {
        const fd = fs.openSync(p, 'r');
        try { fs.readSync(fd, buf, 0, toRead, offset); } finally { fs.closeSync(fd); }
      }
      return {
        success: true,
        data_b64: buf.toString('base64'),
        size: st.size,
        offset: offset,
        returned: toRead,
        truncated: offset + toRead < st.size
      };
    },
    write: function (args) {
      const p = pick(args, ['path']);
      if (!p) return { success: false, error: 'path is required' };
      const isB64 = boolArg(args, 'base64', false);
      let buf;
      const b64 = pick(args, ['data_b64', 'dataBase64']);
      if (b64) buf = Buffer.from(b64, 'base64');
      else if (args && typeof args.data === 'string') {
        buf = isB64 ? Buffer.from(args.data, 'base64') : Buffer.from(args.data, 'utf8');
      } else if (args && typeof args.content === 'string') {
        buf = isB64 ? Buffer.from(args.content, 'base64') : Buffer.from(args.content, 'utf8');
      } else buf = Buffer.alloc(0);
      const parent = path.dirname(p);
      if (parent && parent !== '.' && !fs.existsSync(parent)) {
        fs.mkdirSync(parent, { recursive: true });
      }
      const append = boolArg(args, 'append', false);
      function doWrite() {
        if (append) fs.appendFileSync(p, buf);
        else fs.writeFileSync(p, buf);
      }
      try {
        doWrite();
      } catch (e) {
        if (e && (e.code === 'EPERM' || e.code === 'EACCES')) {
          // Windows read-only files fail with EPERM; clear the read-only bit and retry.
          try {
            if (fs.existsSync(p)) fs.chmodSync(p, 0o666);
            doWrite();
          } catch (e2) {
            throw new Error('permission denied: ' + p + ' (need administrator/SYSTEM rights, or the file is read-only/in use)');
          }
        } else {
          throw e;
        }
      }
      return { success: true, bytes: buf.length };
    },
    mkdir: function (args) {
      const p = pick(args, ['path']);
      if (!p) return { success: false, error: 'path is required' };
      fs.mkdirSync(p, { recursive: true });
      return { success: true };
    },
    delete: function (args) {
      const p = pick(args, ['path']);
      if (!p) return { success: false, error: 'path is required' };
      if (!fs.existsSync(p)) return { success: false, error: 'not found: ' + p };
      fs.rmSync(p, { recursive: true, force: true });
      return { success: true };
    },
    rename: function (args) {
      const oldPath = pick(args, ['oldPath', 'path', 'from', 'source', 'src']);
      const newPath = pick(args, ['newPath', 'target', 'to', 'dest', 'destination']);
      if (!oldPath || !newPath) return { success: false, error: 'oldPath and newPath are required' };
      fs.renameSync(oldPath, newPath);
      return { success: true };
    },
    stat: function (args) {
      const p = pick(args, ['path']);
      if (!p) return { success: false, error: 'path is required' };
      const st = fs.statSync(p);
      return {
        success: true,
        name: path.basename(p),
        path: p,
        dir: st.isDirectory(),
        size: st.size,
        modifiedAt: Math.floor(st.mtimeMs / 1000),
        lastModified: fmtTime(st.mtimeMs)
      };
    },
    setattr: function (args) {
      const p = pick(args, ['path']);
      if (!p) return { success: false, error: 'path is required' };
      if (isWin()) return { success: true, unsupported: true };
      const type = pick(args, ['type', 'attrType']).toLowerCase();
      const attr = pick(args, ['attr', 'mode', 'permission']);
      if (type === 'permission' || type === 'mode' || type === 'chmod' || type === '') {
        const mode = parseInt(attr, 8);
        if (isFinite(mode)) fs.chmodSync(p, mode);
      }
      return { success: true };
    }
  };
})
