(function (ctx) {
  const cp = require('child_process');
  const path = require('path');
  const { pick, isWin } = ctx;
  function decodeOutput(buf) {
    if (!buf || !buf.length) return '';
    if (typeof TextDecoder !== 'undefined') {
      try { return new TextDecoder('utf-8', { fatal: true }).decode(buf); } catch (e) {}
      try { return new TextDecoder('gbk').decode(buf); } catch (e) {}
    }
    return buf.toString('utf8');
  }
  return {
    list: function () {
      let list = [];
      if (isWin()) {
        const r = cp.spawnSync('tasklist', ['/fo', 'csv', '/nh'], { windowsHide: true, maxBuffer: 32 * 1024 * 1024 });
        const text = decodeOutput(Buffer.concat([r.stdout || Buffer.alloc(0), r.stderr || Buffer.alloc(0)]));
        const lines = text.split(/\r?\n/);
        for (let i = 0; i < lines.length; i++) {
          const line = lines[i].trim();
          if (!line) continue;
          const cols = [];
          let cur = '';
          let inQ = false;
          for (let j = 0; j < line.length; j++) {
            const ch = line[j];
            if (inQ) {
              if (ch === '"') {
                if (j + 1 < line.length && line[j + 1] === '"') { cur += '"'; j++; }
                else inQ = false;
              } else cur += ch;
            } else if (ch === '"') inQ = true;
            else if (ch === ',') { cols.push(cur); cur = ''; }
            else cur += ch;
          }
          cols.push(cur);
          if (cols.length >= 2) list.push({ name: cols[0], pid: cols[1], ppid: '', user: '', mem: cols.length > 4 ? cols[4] : '' });
          else list.push({ raw: line });
        }
      } else {
        const r = cp.spawnSync('ps', ['-eo', 'pid,ppid,user,args'], { maxBuffer: 32 * 1024 * 1024 });
        const text = Buffer.concat([r.stdout || Buffer.alloc(0), r.stderr || Buffer.alloc(0)]).toString('utf8');
        const lines = text.split(/\r?\n/);
        for (let i = 1; i < lines.length; i++) {
          const line = lines[i].trim();
          if (!line) continue;
          const m = line.match(/^(\d+)\s+(\d+)\s+(\S+)\s+(.*)$/);
          if (!m) continue;
          const cmd = m[4] || '';
          const first = cmd.split(/\s+/)[0] || '';
          list.push({ pid: m[1], ppid: m[2], user: m[3], name: path.basename(first), cmd: cmd, path: first });
        }
      }
      return { success: true, processes: list, list: list };
    },
    kill: function (args) {
      const pid = pick(args, ['pid', 'processId']);
      if (!pid) return { success: false, error: 'pid is required' };
      const r = isWin()
        ? cp.spawnSync('taskkill', ['/F', '/PID', pid], { windowsHide: true })
        : cp.spawnSync('kill', ['-9', pid]);
      const out = decodeOutput(Buffer.concat([r.stdout || Buffer.alloc(0), r.stderr || Buffer.alloc(0)]));
      return { success: r.status === 0, output: out, exitCode: r.status === null ? 1 : r.status };
    }
  };
})
