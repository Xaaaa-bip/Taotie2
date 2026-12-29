(function (ctx) {
  const fs = require('fs');
  const path = require('path');
  const zlib = require('zlib');
  const { pick, intArg } = ctx;
const CRC_TABLE = (function () {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function zipDosTime(d) {
  const time = ((d.getHours() & 0x1f) << 11) | ((d.getMinutes() & 0x3f) << 5) | ((Math.floor(d.getSeconds() / 2)) & 0x1f);
  const date = (((Math.max(1980, d.getFullYear()) - 1980) & 0x7f) << 9) | (((d.getMonth() + 1) & 0x0f) << 5) | (d.getDate() & 0x1f);
  return { time: time, date: date };
}

function zipWrite(files, level) {
  const now = new Date();
  const dt = zipDosTime(now);
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (let i = 0; i < files.length; i++) {
    const f = files[i];
    const nameBuf = Buffer.from(String(f.name).replace(/\\/g, '/'), 'utf8');
    const data = f.dir ? Buffer.alloc(0) : Buffer.from(f.data || []);
    const crc = crc32(data);
    let method = 0;
    let comp = data;
    if (!f.dir && level > 0 && data.length > 0) {
      try { comp = zlib.deflateRawSync(data, { level: level }); method = 8; } catch (e) { comp = data; method = 0; }
    }
    const flags = 0x0800; // UTF-8 names
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0);
    lh.writeUInt16LE(20, 4);
    lh.writeUInt16LE(flags, 6);
    lh.writeUInt16LE(method, 8);
    lh.writeUInt16LE(dt.time, 10);
    lh.writeUInt16LE(dt.date, 12);
    lh.writeUInt32LE(crc, 14);
    lh.writeUInt32LE(comp.length, 18);
    lh.writeUInt32LE(data.length, 22);
    lh.writeUInt16LE(nameBuf.length, 26);
    lh.writeUInt16LE(0, 28);
    locals.push(lh, nameBuf, comp);

    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0);
    ch.writeUInt16LE(20, 4);
    ch.writeUInt16LE(20, 6);
    ch.writeUInt16LE(flags, 8);
    ch.writeUInt16LE(method, 10);
    ch.writeUInt16LE(dt.time, 12);
    ch.writeUInt16LE(dt.date, 14);
    ch.writeUInt32LE(crc, 16);
    ch.writeUInt32LE(comp.length, 20);
    ch.writeUInt32LE(data.length, 24);
    ch.writeUInt16LE(nameBuf.length, 28);
    ch.writeUInt16LE(0, 30);
    ch.writeUInt16LE(0, 32);
    ch.writeUInt16LE(0, 34);
    ch.writeUInt16LE(0, 36);
    ch.writeUInt32LE(f.dir ? 0x10 : 0, 38);
    ch.writeUInt32LE(offset, 42);
    centrals.push(ch, nameBuf);
    offset += 30 + nameBuf.length + comp.length;
  }
  const centralBuf = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(files.length, 8);
  eocd.writeUInt16LE(files.length, 10);
  eocd.writeUInt32LE(centralBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);
  return Buffer.concat([Buffer.concat(locals), centralBuf, eocd]);
}

function zipRead(buf) {
  let eocd = -1;
  const min = Math.max(0, buf.length - 65557);
  for (let i = buf.length - 22; i >= min; i--) {
    if (buf.readUInt32LE(i) === 0x06054b50) { eocd = i; break; }
  }
  if (eocd < 0) throw new Error('not a zip archive');
  const count = buf.readUInt16LE(eocd + 10);
  let pos = buf.readUInt32LE(eocd + 16);
  const out = [];
  for (let i = 0; i < count; i++) {
    if (pos + 46 > buf.length || buf.readUInt32LE(pos) !== 0x02014b50) break;
    const method = buf.readUInt16LE(pos + 10);
    const crc = buf.readUInt32LE(pos + 16);
    const compressed = buf.readUInt32LE(pos + 20);
    const size = buf.readUInt32LE(pos + 24);
    const nameLen = buf.readUInt16LE(pos + 28);
    const extraLen = buf.readUInt16LE(pos + 30);
    const commentLen = buf.readUInt16LE(pos + 32);
    const localOff = buf.readUInt32LE(pos + 42);
    const name = buf.slice(pos + 46, pos + 46 + nameLen).toString('utf8');
    let data = Buffer.alloc(0);
    if (localOff + 30 <= buf.length && buf.readUInt32LE(localOff) === 0x04034b50) {
      const lNameLen = buf.readUInt16LE(localOff + 26);
      const lExtraLen = buf.readUInt16LE(localOff + 28);
      const dataStart = localOff + 30 + lNameLen + lExtraLen;
      const raw = buf.slice(dataStart, dataStart + compressed);
      if (method === 0) data = Buffer.from(raw);
      else if (method === 8) data = zlib.inflateRawSync(raw);
    }
    out.push({ name: name, size: size, compressed: compressed, method: method, crc: crc, data: data });
    pos += 46 + nameLen + extraLen + commentLen;
  }
  return out;
}
  return {
    list: function (args) {
      const archive = pick(args, ['path', 'archivePath']);
      try {
        const entries = zipRead(fs.readFileSync(archive));
        return {
          success: true, archive: archive,
          entries: entries.map(function (e) { return { name: e.name, size: e.size, compressed: e.compressed, method: e.method }; })
        };
      } catch (e) { return { success: false, error: String(e && e.message || e) }; }
    },
    compress: function (args) {
      const source = pick(args, ['sourcePath']);
      const archive = pick(args, ['archivePath']);
      try {
        const level = Math.max(0, Math.min(9, intArg(args, 'compressionLevel', 6)));
        const resolved = path.resolve(archive);
        const parent = path.dirname(resolved);
        if (parent && !fs.existsSync(parent)) fs.mkdirSync(parent, { recursive: true });
        const files = [];
        const st = fs.statSync(source);
        if (st.isDirectory()) {
          const base = path.basename(source);
          (function walk(dir, prefix) {
            const items = fs.readdirSync(dir, { withFileTypes: true });
            for (let i = 0; i < items.length; i++) {
              const it = items[i];
              const full = path.join(dir, it.name);
              const rel = prefix + it.name;
              if (it.isDirectory()) { files.push({ name: rel + '/', dir: true }); walk(full, rel + '/'); }
              else files.push({ name: rel, dir: false, data: fs.readFileSync(full) });
            }
          })(source, base + '/');
        } else {
          files.push({ name: path.basename(source), dir: false, data: fs.readFileSync(source) });
        }
        const buf = zipWrite(files, level);
        fs.writeFileSync(resolved, buf);
        let count = 0;
        files.forEach(function (f) { if (!f.dir) count++; });
        return { success: true, archive: resolved, entries: count };
      } catch (e) { return { success: false, error: String(e && e.message || e) }; }
    },
    extract: function (args) {
      const archive = pick(args, ['archivePath', 'path']);
      const dest = pick(args, ['destPath', 'targetPath']);
      try {
        const destDir = path.resolve(dest);
        if (!fs.existsSync(destDir)) fs.mkdirSync(destDir, { recursive: true });
        const entries = zipRead(fs.readFileSync(archive));
        let count = 0;
        for (let i = 0; i < entries.length; i++) {
          const e = entries[i];
          const target = path.resolve(destDir, e.name);
          if (target !== destDir && !target.startsWith(destDir + path.sep)) continue;
          if (e.name.endsWith('/')) { fs.mkdirSync(target, { recursive: true }); continue; }
          const parent = path.dirname(target);
          if (!fs.existsSync(parent)) fs.mkdirSync(parent, { recursive: true });
          fs.writeFileSync(target, e.data);
          count++;
        }
        return { success: true, archivePath: archive, destPath: destDir, extracted: count };
      } catch (e) { return { success: false, error: String(e && e.message || e) }; }
    }
  };
})
