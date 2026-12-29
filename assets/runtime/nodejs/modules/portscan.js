(function (ctx) {
  const net = require('net');
  const { pick, intArg, boolArg } = ctx;
  return {
    info: function () {
      return { success: true, module: 'portscan', typeName: 'NodePortScan', supports: ['info', 'scan', 'portscan'], args: ['host/hosts', 'ports', 'timeoutMs', 'threads', 'banner'] };
    },
    scan: async function (args) {
      const hosts = [];
      function addHosts(text) {
        String(text || '').split(/[,;\s]+/).forEach(function (p) {
          const h = p.trim();
          if (h && hosts.indexOf(h) < 0) hosts.push(h);
        });
      }
      if (args && Array.isArray(args.hosts)) args.hosts.forEach(addHosts);
      else if (args && args.hosts !== undefined) addHosts(args.hosts);
      if (args && args.host !== undefined) addHosts(args.host);

      const ports = [];
      function addPort(p) {
        const n = Number(p);
        if (n >= 1 && n <= 65535 && Number.isInteger(n) && ports.indexOf(n) < 0) ports.push(n);
      }
      function parsePortSpec(text) {
        String(text || '').split(/[,;\s]+/).forEach(function (part) {
          const s = part.trim();
          if (!s) return;
          const dash = s.indexOf('-');
          if (dash > 0) {
            const a = Number(s.slice(0, dash).trim());
            const b = Number(s.slice(dash + 1).trim());
            if (Number.isInteger(a) && Number.isInteger(b) && a >= 1 && b <= 65535 && a <= b) {
              for (let p = a; p <= b; p++) addPort(p);
            }
          } else addPort(s);
        });
      }
      const portsArg = args ? args.ports : null;
      if (Array.isArray(portsArg)) portsArg.forEach(function (p) { if (typeof p === 'number') addPort(p); else parsePortSpec(p); });
      else if (portsArg !== undefined && portsArg !== null) parsePortSpec(portsArg);

      if (hosts.length === 0) return { success: false, error: 'host/hosts is required' };
      if (ports.length === 0) return { success: false, error: 'ports is required' };
      let timeoutMs = intArg(args, 'timeoutMs', 500);
      if (timeoutMs < 50) timeoutMs = 50;
      if (timeoutMs > 10000) timeoutMs = 10000;
      let threads = intArg(args, 'threads', 64);
      if (threads < 1) threads = 1;
      if (threads > 256) threads = 256;
      const banner = boolArg(args, 'banner', false);
      const total = hosts.length * ports.length;
      if (total > 65536) return { success: false, error: 'scan too large (max 65536 probes)' };

      const results = [];
      let next = 0;
      function probe(host, port) {
        return new Promise(function (resolve) {
          const t0 = Date.now();
          const sock = new net.Socket();
          let done = false;
          function finish(val) {
            if (done) return;
            done = true;
            try { sock.destroy(); } catch (e) {}
            resolve(val);
          }
          sock.setTimeout(timeoutMs, function () { finish(null); });
          sock.on('error', function () { finish(null); });
          sock.on('connect', function () {
            const latency = Date.now() - t0;
            if (!banner) {
              finish({ host: host, port: port, latencyMs: latency, open: true });
              return;
            }
            let data = Buffer.alloc(0);
            sock.setTimeout(Math.min(300, timeoutMs), function () {
              finish({ host: host, port: port, latencyMs: latency, banner: data.toString('latin1') });
            });
            sock.on('data', function (d) {
              data = Buffer.concat([data, d]).slice(0, 256);
              finish({ host: host, port: port, latencyMs: latency, banner: data.toString('latin1') });
            });
          });
          sock.connect(port, host);
        });
      }
      async function worker() {
        while (true) {
          const idx = next++;
          if (idx >= total) return;
          const host = hosts[Math.floor(idx / ports.length)];
          const port = ports[idx % ports.length];
          const r = await probe(host, port);
          if (r) results.push(r);
        }
      }
      const n = Math.min(threads, total);
      const workers = [];
      for (let i = 0; i < n; i++) workers.push(worker());
      await Promise.all(workers);
      return {
        success: true, hosts: hosts, portCount: ports.length, probes: total,
        openCount: results.length, results: results
      };
    },
    portscan: async function (args) { return MODULES.portscan.scan(args); },
    run: async function (args) { return MODULES.portscan.scan(args); }
  };
})
