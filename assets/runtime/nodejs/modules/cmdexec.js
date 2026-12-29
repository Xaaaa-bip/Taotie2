(function (ctx) {
  const cp = require('child_process');
  const { pick, isWin } = ctx;
  function runCmd(cmd) {
    const res = isWin()
      ? cp.spawnSync('cmd.exe', ['/d', '/s', '/c', cmd], {
          windowsHide: true,
          windowsVerbatimArguments: true,
          maxBuffer: 64 * 1024 * 1024
        })
      : cp.spawnSync('/bin/sh', ['-c', cmd], { maxBuffer: 64 * 1024 * 1024 });
    const out = Buffer.concat([
      res.stdout ? Buffer.from(res.stdout) : Buffer.alloc(0),
      res.stderr ? Buffer.from(res.stderr) : Buffer.alloc(0)
    ]);
    let code = res.status;
    if (code === null || code === undefined) code = res.error ? 1 : 0;
    return { out: out, code: code };
  }

  return {
    exec: function (args) {
      const cmd = pick(args, ['cmd', 'command', 'commandLine']);
      if (!cmd) return { success: false, error: 'cmd is required' };
      const r = runCmd(cmd);
      return { success: true, outputBase64: r.out.toString('base64'), exitCode: r.code };
    }
  };
})
