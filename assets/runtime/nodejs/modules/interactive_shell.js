(function (ctx) {
  const cp = require('child_process');
  const crypto = require('crypto');
  const { pick, intArg, isWin, SESSIONS } = ctx;
  return {
    start: function (args) {
      const program = pick(args, ['program', 'shell']).trim();
      const workdir = pick(args, ['workdir', 'cwd']).trim();
      const cwd = workdir || process.cwd();
      let cmd = program;
      let cmdArgs = [];
      if (!cmd) {
        if (isWin()) { cmd = 'cmd.exe'; cmdArgs = ['/Q']; }
        else { cmd = '/bin/sh'; cmdArgs = []; }
      }
      const child = cp.spawn(cmd, cmdArgs, { cwd: workdir || undefined, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
      const id = crypto.randomBytes(16).toString('hex');
      const sess = {
        id: id, child: child, output: Buffer.alloc(0), running: true, exitCode: null,
        cwd: cwd, prompt: cwd + '> ', program: cmd, created: Date.now()
      };
      function onData(d) { sess.output = Buffer.concat([sess.output, Buffer.isBuffer(d) ? d : Buffer.from(d)]); }
      child.stdout.on('data', onData);
      child.stderr.on('data', onData);
      child.on('exit', function (code) { sess.running = false; sess.exitCode = code === null ? 0 : code; });
      child.on('error', function () { sess.running = false; sess.exitCode = 1; });
      SESSIONS.set(id, sess);
      return {
        success: true, sessionId: id, cwd: cwd, prompt: sess.prompt,
        outputBase64: '', running: true, cursor: 0
      };
    },
    submitLine: function (args) {
      const id = pick(args, ['sessionId']);
      const line = args && args.line !== undefined && args.line !== null ? String(args.line) : '';
      const sess = SESSIONS.get(id);
      if (!sess) return { success: false, error: 'session not found: ' + id };
      if (!sess.running) return { success: false, error: 'session exited: ' + id };
      try { sess.child.stdin.write(line + '\n'); } catch (e) { return { success: false, error: String(e) }; }
      return { success: true, sessionId: id, running: sess.running, cursor: sess.output.length, prompt: sess.prompt };
    },
    poll: function (args) {
      const id = pick(args, ['sessionId']);
      let cursor = intArg(args, 'cursor', 0);
      const sess = SESSIONS.get(id);
      if (!sess) return { success: false, error: 'session not found: ' + id };
      if (cursor < 0) cursor = 0;
      if (cursor > sess.output.length) cursor = sess.output.length;
      const chunk = sess.output.slice(cursor);
      return {
        success: true, sessionId: id, cursor: sess.output.length,
        outputBase64: chunk.toString('base64'), running: sess.running,
        exitCode: sess.running ? null : sess.exitCode, prompt: sess.prompt
      };
    },
    interrupt: function (args) {
      const id = pick(args, ['sessionId']);
      const sess = SESSIONS.get(id);
      if (sess) { try { sess.child.kill(); } catch (e) {} }
      return { success: true };
    },
    stop: function (args) { return MODULES.interactive_shell.killSession(args); },
    killSession: function (args) {
      const id = pick(args, ['sessionId']);
      const sess = SESSIONS.get(id);
      if (sess) {
        try { sess.child.kill(); } catch (e) {}
        SESSIONS.delete(id);
      }
      return { success: true };
    },
    listSessions: function () {
      const list = [];
      SESSIONS.forEach(function (s) {
        list.push({
          sessionId: s.id, program: s.program, cwd: s.cwd, prompt: s.prompt,
          running: s.running, lastActivityAt: s.created
        });
      });
      return { success: true, sessions: list };
    }
  };
})
