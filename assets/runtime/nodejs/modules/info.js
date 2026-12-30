(function (ctx) {
  const os = require('os');
  const fs = require('fs');
  const path = require('path');
  const { isWin } = ctx;
  return {
    ping: function () { return { status: 'ok', runtime: 'nodejs', version: process.version }; },
    basic: function () {
      const userInfo = (function () { try { return os.userInfo(); } catch (e) { return { username: '' }; } })();
      const ips = [];
      try {
        const ifs = os.networkInterfaces();
        Object.keys(ifs).forEach(function (name) {
          (ifs[name] || []).forEach(function (a) {
            if (a && a.address && !a.internal) ips.push(a.address);
          });
        });
      } catch (e) {}
      let drives = [];
      if (isWin()) {
        for (let c = 65; c <= 90; c++) {
          const letter = String.fromCharCode(c) + ':';
          try { if (fs.existsSync(letter + '\\')) drives.push(letter); } catch (e) {}
        }
      } else {
        drives = ['/'];
      }
      const cwd = process.cwd();
      return {
        success: true,
        machineName: os.hostname(),
        hostName: os.hostname(),
        userName: userInfo.username || '',
        domainName: '',
        osVersion: os.type() + ' ' + os.release(),
        os: os.type() + ' ' + os.release(),
        osName: os.type(),
        nodeVersion: process.version,
        javaVersion: '',
        clrVersion: '',
        is64BitProcess: process.arch.indexOf('64') >= 0 || process.arch === 'arm64',
        is64BitOS: os.arch().indexOf('64') >= 0 || os.arch() === 'arm64',
        arch: (os.arch().indexOf('64') >= 0 || os.arch() === 'arm64') ? '64' : '32',
        processId: String(process.pid),
        processorCount: os.cpus() ? os.cpus().length : 0,
        currentDir: cwd,
        cwd: cwd,
        tempDir: os.tmpdir(),
        runtimeDir: path.dirname(process.execPath),
        webDir: cwd,
        serverSoftware: 'Node.js ' + process.version,
        ips: ips,
        drives: drives,
        env: process.env,
        systemProperties: {},
        timestamp: Date.now()
      };
    },
    props: function () {
      return {
        success: true,
        properties: {
          'node.version': process.version,
          'process.platform': process.platform,
          'process.arch': process.arch,
          'process.cwd': process.cwd(),
          'process.execPath': process.execPath,
          'os.type': os.type(),
          'os.release': os.release(),
          'os.hostname': os.hostname(),
          'os.tmpdir': os.tmpdir()
        }
      };
    },
    env: function () {
      return { success: true, env: process.env };
    }
  };
})
