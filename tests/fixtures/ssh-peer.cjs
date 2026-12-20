'use strict';
// Loopback-only fixture with synthetic identities. Never use this as an SSH service.
const { Server, utils } = require('ssh2');
const fs = require('node:fs');
const crypto = require('node:crypto');
const publicBytes = Buffer.from('d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a', 'hex');
let publicBlob = Buffer.concat([Buffer.from('0000000b7373682d6564323535313900000020', 'hex'), publicBytes]);
let publicKey = crypto.createPublicKey({ type: 'spki', format: 'der',
  key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), publicBytes]) });
let fixtureParsed;
if (process.env.TABTTY_INTEROP_USER_KEY) {
  publicBlob = fs.readFileSync(process.env.TABTTY_INTEROP_USER_KEY + '.pubblob');
  const typeLength = publicBlob.readUInt32BE(0);
  const type = publicBlob.subarray(4, 4 + typeLength).toString();
  fixtureParsed = utils.parseKey(type + ' ' + publicBlob.toString('base64'));
  if (fixtureParsed instanceof Error) throw fixtureParsed;
}
// ssh2 occasionally cannot parse its own generated OpenSSH encoding. Validate
// the synthetic key before starting a listener or replacing a working key.
function ephemeralHostKey() {
  let parsed;
  for (let attempt = 0; attempt < 3; attempt++) {
    parsed = utils.parseKey(utils.generateKeyPairSync('ed25519').private);
    if (!(parsed instanceof Error)) return parsed;
  }
  throw parsed;
}
const key = process.env.TABTTY_INTEROP_EPHEMERAL_HOST === '1'
  ? { key: ephemeralHostKey() }
  : fs.readFileSync(require('node:path').join(__dirname, process.env.TABTTY_INTEROP_HOST_FILE || 'fixture_host'));
const algorithms = {};
if (process.env.TABTTY_INTEROP_KEX) algorithms.kex = [process.env.TABTTY_INTEROP_KEX];
if (process.env.TABTTY_INTEROP_HOST_SIGNATURE) algorithms.serverHostKey = [process.env.TABTTY_INTEROP_HOST_SIGNATURE];
if (process.env.TABTTY_INTEROP_CIPHER) algorithms.cipher = [process.env.TABTTY_INTEROP_CIPHER];
if (process.env.TABTTY_INTEROP_MAC) algorithms.hmac = [process.env.TABTTY_INTEROP_MAC];
function serve(client) {
  const rekeyTrial = process.env.TABTTY_INTEROP_REKEY_PROMPTS;
  if (rekeyTrial === 'ssh-rekey-initial' || rekeyTrial === 'ssh-rekey-stalled')
    client.once('handshake', () => setTimeout(() => {
      if (rekeyTrial === 'ssh-rekey-stalled') client._sock.pause();
      client.rekey(() => {});
    }, 100));
  if (rekeyTrial === 'ssh-rekey-service') {
    const accept = client._protocol.serviceAccept.bind(client._protocol);
    client._protocol.serviceAccept = name => rotateHost(() => setTimeout(() => accept(name), 3000));
  }
  function rotateHost(afterExchange) {
    client._protocol._hostKeys['ssh-ed25519'] = ephemeralHostKey();
    client.rekey(error => { if (!error) afterExchange(); });
  }
  let username;
  let keyFactorComplete = false;
  let refusedSignature = false;
  let refusedProbe = false;
  let ownedTerminal;
  let clipboardTerminal;
  let pasted = Buffer.alloc(0);
  let pasteObserved;
  let ownedSessions = 0;
  let delayedSessionCount = 0;
  let openLate, closeLate, delayedTerminal;
  let transferShell;
  let transfersOnShell = 0;
  let splitMkdirCount = 0;
  let splitMkdirReplies = 0;
  const transferFollowups = process.env.TABTTY_TRANSFER_FOLLOWUPS === '1';
  const followupFiles = new Map();
  const followupTimes = new Map();
  const followupDirectories = new Set(['/', '/home', '/home/copies', '/home/lost-create', '/home/refuse-create', '/home/lost-rename', '/home/lost-cleanup']);
  let failNextRemoteListing = false;
  let finalRenameCalls = 0;
  let reopenRequests = 0;
  let heldTransferClose;
  let requestedCloseRelease;
  client.on('error', error => console.error(error.message));
  if (process.env.TABTTY_INTEROP_CLOSE_PROMPT === '1')
    client.once('handshake', () => setTimeout(() => client.end(), 450));
  client.on('authentication', ctx => {
    username = ctx.username;
    if (username === 'tabtty-cross-open' && ctx.method === 'password') {
      // The last allowed control slot contains the final extension. Its
      // required success packet must still be read before opening the shell.
      const writer = client._protocol._packetRW.write;
      const finalize = writer.finalize;
      let type = 2;
      writer.finalize = function (packet) {
        packet[this.allocStart] = type;
        return finalize.call(this, packet);
      };
      try {
        for (let i = 0; i < 127; ++i) client._protocol.channelSuccess(0);
        type = 7;
        client._protocol.channelSuccess(0);
      } finally { writer.finalize = finalize; }
      return ctx.accept();
    }
    if (['tabtty-short-confirm', 'tabtty-short-global', 'tabtty-refuse-open', 'tabtty-cross-open',
         'tabtty-rekey-service', 'tabtty-rekey-disconnect', 'tabtty-rekey-history',
         'tabtty-rekey-open-history', 'tabtty-rekey-open-close', 'tabtty-rekey-close', 'tabtty-rekey-pty', 'tabtty-rekey-shell'].includes(username))
      return ctx.method === 'password' ? ctx.accept() : ctx.reject(['password']);
    if (username === 'tabtty-rekey-cancel') {
      ctx.reject(['password']);
      setTimeout(() => rotateHost(() => {}), 120);
      return;
    }
    if (username === 'tabtty-rekey-auth') {
      if (ctx.method === 'none') return rotateHost(() => ctx.reject(['password']));
      if (ctx.method === 'password') return ctx.accept();
      return ctx.reject(['password']);
    }
    if (username === 'tabtty-close-prompt') {
      ctx.reject(['password']);
      setTimeout(() => client.end(), 450);
      return;
    }
    if (username === 'tabtty-status' || username === 'tabtty-signal') {
      if (ctx.method !== 'password') return ctx.reject(['password']);
      if (username === 'tabtty-status') return setTimeout(() => ctx.accept(), 1800);
      return ctx.accept();
    }
    if (username === 'tabtty-expired' || username === 'tabtty-rejected') {
      if (keyFactorComplete) return ctx.reject(['password']);
      if (ctx.method === 'password') {
        if (username === 'tabtty-rejected') return ctx.reject(['publickey']);
        // ssh2 1.17 does not mark requestChange as an initial response.
        // Let the next method replace the unsupported change conversation.
        ctx._initialResponse = true;
        ctx.requestChange('Expired', () => ctx.reject());
        ctx._protocol._authsQueue.shift();
        return;
      }
      if (ctx.method !== 'publickey') return ctx.reject(['password', 'publickey']);
    }
    if (username === 'tabtty-reprobe' && !keyFactorComplete) {
      if (!refusedProbe && ctx.method === 'publickey' && !ctx.signature && ctx.key.data.equals(publicBlob)) {
        refusedProbe = true;
        return ctx.reject(['password']);
      }
      if (refusedProbe && ctx.method === 'password' && ctx.password === 'local-test-password') {
        keyFactorComplete = true;
        return ctx.reject(['publickey'], true);
      }
      return ctx.reject(['publickey', 'password']);
    }
    if (username === 'tabtty-auth-fallback') {
      if (ctx.method === 'password' && ctx.password === 'local-test-password') return ctx.accept();
      return ctx.reject(['publickey', 'password']);
    }
    if (ctx.username === 'tabtty-mfa' && keyFactorComplete) {
      if (ctx.method !== 'keyboard-interactive') return ctx.reject(['keyboard-interactive']);
      return ctx.prompt([{prompt: 'Second factor', echo: false}], 'Verification', '', answers => {
        if (answers.length === 1 && answers[0] === 'local-second-factor') ctx.accept();
        else ctx.reject(['keyboard-interactive']);
      });
    }
    if (ctx.username === 'tabtty-denied-signature' && refusedSignature) {
      if (ctx.method === 'password' && ctx.password === 'local-test-password') return ctx.accept();
      return ctx.reject(['password']);
    }
    if (['tabtty-key', 'tabtty-mfa', 'tabtty-denied-signature', 'tabtty-expired', 'tabtty-rejected', 'tabtty-reprobe'].includes(username)) {
      if (ctx.method !== 'publickey' || !ctx.key.data.equals(publicBlob)) {
        if (ctx.method === 'publickey') console.error('Fixture public key mismatch', ctx.key.algo, ctx.key.data.length, publicBlob.length);
        return ctx.reject(ctx.username === 'tabtty-denied-signature' ? ['publickey', 'password'] : ['publickey']);
      }
      // ssh2 1.17 normalizes this name before PK_OK. Echo the requested RSA SHA-2 name.
      if (!ctx.signature && ctx.key.algo === 'ssh-rsa')
        ctx.key.algo = ctx.hashAlgo === 'sha512' ? 'rsa-sha2-512' : 'rsa-sha2-256';
      const verified = !ctx.signature || (fixtureParsed ? fixtureParsed.verify(ctx.blob, ctx.signature, ctx.hashAlgo) === true :
          crypto.verify(null, ctx.blob, publicKey, ctx.signature));
      if (verified && ctx.signature && ctx.username === 'tabtty-denied-signature') {
        refusedSignature = true;
        return ctx.reject(['password']);
      }
      if (verified && ctx.signature && (username === 'tabtty-expired' || username === 'tabtty-rejected')) {
        keyFactorComplete = true;
        return ctx.reject(['password'], true);
      }
      if (verified && ctx.signature && ctx.username === 'tabtty-mfa') {
        keyFactorComplete = true;
        return ctx.reject(['keyboard-interactive'], true);
      }
      if (verified)
        return ctx.accept();
      console.error('Fixture signature verification failed', ctx.key.algo, ctx.hashAlgo, ctx.signature.length);
      return ctx.reject(['publickey']);
    }
    if (ctx.method === 'password' && ['tabtty-ownership', 'tabtty-eof', 'tabtty-early-eof', 'tabtty-clipboard',
        'tabtty-send-progress', 'tabtty-paste-progress', 'tabtty-delayed-sftp', 'tabtty-transfer-eof', 'tabtty-window-stop', 'tabtty-split-mkdir',
        'tabtty-key-timeout', 'tabtty-mouse-eof', 'tabtty-macro-fast', 'tabtty-macro-slow',
        'tabtty-shell-refused', 'tabtty-shell-cancelled', 'tabtty-stderr-burst', 'tabtty-startup-order',
        'tabtty-startup-credit', 'tabtty-startup-timeout', 'tabtty-startup-limit', 'tabtty-startup-drain'].includes(ctx.username)
        && ctx.password === 'local-test-password')
      return ctx.accept();
    if (ctx.method === 'password' && ['tabtty-interop', 'tabtty-sftp', 'tabtty-sftp-denied'].includes(ctx.username) && ctx.password === 'local-test-password')
      ctx.accept();
    else if (ctx.username === 'tabtty-interactive') {
      if (ctx.method !== 'keyboard-interactive') return ctx.reject(['keyboard-interactive']);
      ctx.prompt([{ prompt: 'User', echo: true }, { prompt: 'Optional', echo: false }], 'Example', 'First round', answers => {
        if (answers[0] !== 'local-user' || answers[1] !== '') return ctx.reject(['keyboard-interactive']);
        ctx.prompt([{ prompt: 'Code', echo: false }], 'Example', 'Second round', responses => {
          if (responses[0] === 'local-response') ctx.accept();
          else ctx.reject(['keyboard-interactive']);
        });
      });
    } else ctx.reject(['password']);
  });
  client.on('ready', () => client.on('session', function acceptSession(accept, reject, openingLate = false) {
    if (transferFollowups) reopenRequests++;
    if (username === 'tabtty-refuse-open') return reject();
    if (username === 'tabtty-cross-open') {
      client._protocol.openssh_authAgent(50, 32768, 32768);
      const terminal = accept();
      terminal.on('pty', yes => yes());
      terminal.on('shell', yes => yes().write('crossed'));
      return;
    }
    if (username === 'tabtty-short-confirm' || username === 'tabtty-short-global') {
      // Send only the message type and a zero uint32, using the fixture's
      // ordinary packet protection for this five-byte payload.
      const writer = client._protocol._packetRW.write;
      const finalize = writer.finalize;
      writer.finalize = function (packet) {
        packet[this.allocStart] = username === 'tabtty-short-global' ? 80 : 91;
        return finalize.call(this, packet);
      };
      try { client._protocol.channelSuccess(0); }
      finally { writer.finalize = finalize; }
      return;
    }
    if (username === 'tabtty-rekey-open-history' || username === 'tabtty-rekey-open-close') {
      return rotateHost(() => {
        const id = accept()._chanInfo.outgoing.id;
        client._protocol.channelData(id, Buffer.from('trusted'));
        setTimeout(() => {
          if (username === 'tabtty-rekey-open-close') client._protocol.channelClose(id);
          else rotateHost(() => client._protocol.channelData(id, Buffer.from('withheld')));
        }, 180);
      });
    }
    const ownership = username === 'tabtty-ownership';
    const clipboard = username === 'tabtty-clipboard';
    const pasteProgress = username === 'tabtty-paste-progress';
    const tinyWindow = username === 'tabtty-window-stop';
    const splitMkdir = username === 'tabtty-split-mkdir';
    const delayedSftp = username === 'tabtty-delayed-sftp';
    const transferEof = username === 'tabtty-transfer-eof';
    if (delayedSftp && !openingLate && delayedSessionCount++ === 1) {
      openLate = () => acceptSession(accept, reject, true);
      delayedTerminal.write('old open pending\n');
      return;
    }
    const originalConfirm = client._protocol.channelOpenConfirm;
    let session;
    if (username === 'tabtty-startup-credit' || username === 'tabtty-startup-timeout' || (ownership && ownedSessions++ === 0)) {
      client._protocol.channelOpenConfirm = function (recipient, sender, window, limit) {
        return originalConfirm.call(this, recipient, sender, 0, limit);
      };
    }
    if (splitMkdir) {
      client._protocol.channelOpenConfirm = function (recipient, sender, window, limit) {
        return originalConfirm.call(this, recipient, sender, window, recipient === 0 ? limit : 16);
      };
    }
    const macroWindow = username === 'tabtty-macro-fast' || username === 'tabtty-macro-slow';
    if (tinyWindow || username === 'tabtty-key-timeout' || macroWindow) {
      client._protocol.channelOpenConfirm = function (recipient, sender, window, limit) {
        return originalConfirm.call(this, recipient, sender, 2, limit);
      };
    }
    if (pasteProgress) {
      client._protocol.channelOpenConfirm = function (recipient, sender, window) {
        return originalConfirm.call(this, recipient, sender, window, 2);
      };
    }
    try { session = accept(); }
    finally { client._protocol.channelOpenConfirm = originalConfirm; }
    if (username === 'tabtty-startup-order') {
      const id = session._chanInfo.outgoing.id;
      client._protocol.channelData(id, Buffer.from('open'));
      rotateHost(() => {});
      session.on('pty', acceptPty => acceptPty());
      session.on('shell', acceptShell => {
        client._protocol.channelData(id, Buffer.from('pri'));
        client._protocol.channelExtData(id, Buffer.from('or'), 1);
        acceptShell().on('error', () => {});
        client._protocol.channelData(id, Buffer.from('later'));
        rotateHost(() => {});
      });
      return;
    }
    if (openingLate) {
      session.once('close', () => {
        closeLate = () => client._protocol.channelClose(session._chanInfo.outgoing.id);
        delayedTerminal.write('old close pending\n');
      });
    }
    session.on('sftp', (acceptSftp, rejectSftp) => {
      if (transferEof && (!transferShell || transfersOnShell >= 2)) return rejectSftp();
      if (!ownership && !clipboard && !delayedSftp && !transferEof && !splitMkdir && username !== 'tabtty-send-progress') {
        if (username !== 'tabtty-sftp') return rejectSftp();
      }
      const channel = acceptSftp();
      if (process.env.TABTTY_INTEROP_SFTP_FRAGMENTS && (username === 'tabtty-sftp' || ownership)) {
        const originalData = client._protocol.channelData;
        function fragmented(recipient, bytes) {
          if (recipient !== channel.outgoing.id || bytes.length <= 4)
            return originalData.call(this, recipient, bytes);
          originalData.call(this, recipient, bytes.subarray(0, 1));
          originalData.call(this, recipient, bytes.subarray(1, 3));
          originalData.call(this, recipient, bytes.subarray(3, 4));
          if (bytes.length > 6) {
            originalData.call(this, recipient, bytes.subarray(4, 6));
            return originalData.call(this, recipient, bytes.subarray(6));
          }
          return originalData.call(this, recipient, bytes.subarray(4));
        }
        client._protocol.channelData = fragmented;
        session.on('close', () => {
          if (client._protocol.channelData === fragmented) client._protocol.channelData = originalData;
        });
      }
      session.on('close', () => channel.destroy());
      const data = transferFollowups ? followupFiles : new Map();
      const fileTimes = transferFollowups ? followupTimes : new Map();
      // The high-offset fixture stores just the written tail, never the preceding gap.
      const tailPath = '/home/high-offset.bin';
      const tailStart = 2 ** 32 + 1;
      const heldReads = [];
      if (ownership) data.set('/home/held-reads', Buffer.from('01234567'));
      if (transferEof) {
        // Both SFTP channels must belong to this authenticated shell.
        if (++transfersOnShell === 1) data.set('/home/pending', Buffer.from('first'));
        else transferShell.once('data', bytes => {
          if (bytes.equals(Buffer.from('B'))) data.set('/home/reopened', Buffer.from('again'));
        });
      }
      const directories = transferFollowups ? followupDirectories : new Set(['/', '/home']);
      const directory = { mode: 0o40755, uid: 0, gid: 0, size: 0, atime: 1, mtime: 1 };
      const file = (size, path) => ({ ...directory, ...fileTimes.get(path), mode: 0o100644,
        size: path === tailPath && size ? tailStart + size : size });
      const withoutTime = ({ atime, mtime, ...attrs }) => attrs;
      const cases = new Map();
      let listedFolderReads = 0;
      let undoSharedReads = 0;
      let undoListingConflict = '';
      let historyTreeReads = 0;
      let conflictingHashOpens = 0;
      const lateCopyTimes = new Map();
      const stageReopens = new Map();
      const stageCloseErrors = new Set();
      const failedWriteReplacements = new Set();
      const cleanupStats = new Map();
      let specialCleanupChecks = 0;
      let unsafeTimeRequests = 0;
      let absentStage;
      let absentStageReported = false;
      let unownedStageRemovals = 0;
      let replacedStage;
      let replacedStageRemovals = 0;
      const moveTimePath = '/home/move-time.bin';
      let moveTimeRemovals = 0;
      const undoRacePath = '/home/undo-race/listed-only.bin';
      let undoRaceCloses;
      let undoRaceRemovals = 0;
      let denyUndoParent = false;
      let hideClipboardSize = false;
      const isSizeHidden = path => transferFollowups &&
        (path.startsWith('/home/size-hidden-destination/') || path.startsWith('/home/undo-shared/'));
      const oversizedSetter = () => ['setter-oversize', 'setter-oversize-without-hash'].includes(undoListingConflict);
      if (transferFollowups) {
        directories.add('/home/listed');
        directories.add('/home/listed-folder');
        directories.add('/home/listed-destination');
        directories.add('/home/size-hidden-destination');
        directories.add('/home/undo-shared');
        directories.add('/home/undo-conflict');
        directories.add('/home/undo-conflict/tree');
        directories.add('/home/undo-conflict/tree/nested');
        data.set('/home/undo-conflict/tree/file.bin', Buffer.alloc(60, 0x64));
        directories.add('/home/undo-race');
        directories.add('/home/late-metadata');
        for (const name of ['late-download-time.bin', 'late-remote-copy-time.bin', 'publish-time.bin', 'publish-remote-time.bin',
          'publish-refusal.bin', 'publish-close.bin', 'publish-mismatch.bin', 'publish-fstat.bin', 'replace-stage.bin',
          'publish-disappeared.bin', 'publish-oversize.bin', 'publish-oversize-without-hash.bin',
          'publish-setter-refusal.bin', 'publish-unverified-type.bin', 'publish-list-time-conflict.bin',
          'publish-list-time-unknown.bin', 'publish-no-initial-stage-time.bin', 'move-time.bin']) {
          const path = '/home/' + name;
          lateCopyTimes.set(path, { opens: 0, closes: 0, eof: false, afterClose: name.startsWith('publish-') });
          data.set(path, Buffer.alloc(60, 0x65));
        }
        data.set('/home/undo-conflict/a.bin', Buffer.alloc(100, 0x61));
        data.set('/home/undo-conflict/b.bin', Buffer.alloc(60, 0x62));
        data.set('/home/undo-conflict/c.bin', Buffer.alloc(60, 0x63));
        for (const name of ['complete', 'short', 'omitted-short', 'first-handle-short', 'changed-handle-short', 'late', 'late-short', 'unknown', 'extra', 'conflict', 'history-conflict', 'history-short-once']) {
          const path = '/home/' + name + '.bin';
          cases.set(path, { name, eof: false, eofCount: 0, stats: 0, opens: 0 });
          data.set(path, Buffer.alloc(name === 'extra' ? 101 : 100, 0x61));
        }
        for (const name of ['listed-complete', 'listed-short']) {
          const path = '/home/listed/' + name + '.bin';
          cases.set(path, { name, eof: false, eofCount: 0 });
          data.set(path, Buffer.alloc(100, 0x61));
        }
        const listedOnly = '/home/listed-folder/listed-only.bin';
        cases.set(listedOnly, { name: 'listed-only', eof: false, eofCount: 0 });
        data.set(listedOnly, Buffer.alloc(100, 0x61));
      }
      const pathAttrs = path => {
        const test = cases.get(path);
        const size = !test || test.name === 'conflict' || test.name === 'history-conflict' || test.name === 'history-short-once' ||
          test.eof && test.name.startsWith('late') ? data.get(path).length : undefined;
        return file(size, path);
      };
      const status = (id, code) => channel.status(id, code);
      channel.on('REALPATH', (id, path) => {
        if (username === 'tabtty-sftp' && path === '/fixture-request-id')
          return channel.name(id, [{ filename: '/' + id, attrs: directory }]);
        if (username === 'tabtty-sftp' && path === '/fixture-oversize-frame')
          return client._protocol.channelData(channel.outgoing.id, Buffer.from([0, 4, 0, 1]));
        const resolved = require('node:path').posix.resolve('/home', path);
        if (!directories.has(resolved)) return status(id, 2);
        channel.name(id, [{ filename: resolved, attrs: directory }]);
      });
      channel.on('LSTAT', (id, path) => {
        if (transferFollowups && path === '/fixture-unowned-stage-removals')
          return channel.attrs(id, file(unownedStageRemovals));
        if (transferFollowups && path === '/fixture-unsafe-time-requests')
          return channel.attrs(id, file(unsafeTimeRequests));
        if (transferFollowups && path === '/fixture-special-cleanup-checks')
          return channel.attrs(id, file(specialCleanupChecks));
        if (undoListingConflict === 'readback-close' && failedWriteReplacements.has(path) && data.has(path))
          return channel.attrs(id, file(data.get(path).length, path));
        if (undoListingConflict === 'last-removal-kind-omitted' && path === '/home/listed-destination/listed-only.bin' && data.has(path)) {
          const count = (cleanupStats.get(path) ?? 0) + 1;
          cleanupStats.set(path, count);
          return channel.attrs(id, count === 1 ? file(undefined, path) : { ...file(data.get(path).length, path), mode: undefined });
        }
        if (directories.has(path) && undoListingConflict === 'directory-mode-omitted' &&
            ['/home/late-metadata/empty-copy', '/home/late-metadata/empty-upload'].includes(path))
          return channel.attrs(id, { ...directory, mode: undefined });
        if (directories.has(path) && path === '/home/late-metadata/empty-delete' &&
            ['delete-before-rmdir-time', 'move-before-rmdir-time', 'undo-before-rmdir-time'].includes(undoListingConflict)) {
          const count = (cleanupStats.get(path) ?? 0) + 1;
          cleanupStats.set(path, count);
          const final = undoListingConflict === 'undo-before-rmdir-time' ? 10 : 5;
          return channel.attrs(id, { ...directory, mtime: count >= final ? 961 : directory.mtime });
        }
        if (path === '/home/late-metadata/link-delete' && undoListingConflict === 'link-before-remove-time' && data.has(path)) {
          const count = (cleanupStats.get(path) ?? 0) + 1;
          cleanupStats.set(path, count);
          if (count === 4) return channel.attrs(id, {});
          if (count >= 5) return channel.attrs(id, { mode: 0o120777 });
          return channel.attrs(id, { ...file(0, path), mode: 0o120777, mtime: 901 });
        }
        if (undoListingConflict === 'delete-before-remove-size' || undoListingConflict === 'delete-before-remove-time') {
          if (path === `/home/late-metadata/${undoListingConflict}.bin` && data.has(path)) {
            const count = (cleanupStats.get(path) ?? 0) + 1;
            cleanupStats.set(path, count);
            if (count >= 4 && undoListingConflict === 'delete-before-remove-size') data.set(path, Buffer.alloc(61, 0x7a));
            if (count >= 4 && undoListingConflict === 'delete-before-remove-time') fileTimes.set(path, { atime: 961, mtime: 961 });
            const attrs = file(data.get(path).length, path);
            if (count === 2 || count === 3) return channel.attrs(id, withoutTime({ ...attrs, size: undefined }));
            return channel.attrs(id, attrs);
          }
        }
        if (cleanupStats.has(path)) {
          const count = cleanupStats.get(path) + 1;
          cleanupStats.set(path, count);
          if (undoListingConflict === 'cleanup-last-size' && count === 2) data.set(path, Buffer.alloc(12, 0x7a));
          if (['cleanup-last-fifo', 'cleanup-last-socket'].includes(undoListingConflict)) {
            if (count === 3) specialCleanupChecks++;
            const mode = count < 3 ? undefined : undoListingConflict === 'cleanup-last-fifo' ? 0o010600 : 0o140600;
            return channel.attrs(id, { ...file(data.get(path).length, path), mode });
          }
        }
        const stage = path.startsWith('/home/late-metadata/.tabtty-');
        if (stage && data.has(path) && ['readback-fstat-failure', 'setter-time-list-conflict', 'setter-time-list-unknown',
          'setter-time-always-unknown'].includes(undoListingConflict))
          return channel.attrs(id, withoutTime(file(data.get(path).length, path)));
        if (data.has(path) && (stage && (['stage-mode-omitted', 'stage-mode-unverified'].includes(undoListingConflict) ||
            undoListingConflict === 'setter-mode-unverified' && stageReopens.has(path)) ||
            !stage && path.startsWith('/home/late-metadata/') && undoListingConflict === 'published-mode-omitted'))
          return channel.attrs(id, { ...file(data.get(path).length, path), mode: undefined });
        if (oversizedSetter() && path.startsWith('/home/late-metadata/.tabtty-') && data.has(path))
          return channel.attrs(id, file(undefined, path));
        if (undoListingConflict === 'setter-refusal' && path.startsWith('/home/late-metadata/.tabtty-') &&
            data.has(path) && !failedWriteReplacements.has(path))
          return channel.attrs(id, withoutTime(file(data.get(path).length, path)));
        if (path === absentStage && !absentStageReported) {
          absentStageReported = true;
          data.set(path, Buffer.alloc(60, 0x7a));
          return status(id, 2);
        }
        if (transferFollowups && path === '/fixture-replaced-stage-removals')
          return channel.attrs(id, file(replacedStageRemovals));
        if (['handle-time-mismatch', 'listed-time-mismatch', 'readback-close'].includes(undoListingConflict) &&
            path.startsWith('/home/late-metadata/') && data.has(path))
          return channel.attrs(id, withoutTime(file(data.get(path).length, path)));
        if (transferFollowups && path === '/fixture-arm-undo-race') {
          undoRaceCloses = 0;
          return channel.attrs(id, file(0));
        }
        if (transferFollowups && path === '/fixture-undo-race-removals')
          return channel.attrs(id, file(undoRaceRemovals));
        if (transferFollowups && path.startsWith('/home/undo-race/') && data.has(path)) {
          const attrs = file(undefined, path);
          if (path === undoRacePath && undoRaceCloses === 3) {
            undoRaceCloses = undefined;
            data.set(path, Buffer.alloc(100, 0x62));
            fileTimes.set(path, { atime: attrs.atime, mtime: attrs.mtime + 1 });
          }
          return channel.attrs(id, withoutTime(attrs));
        }
        if (transferFollowups && path === '/fixture-undo-shared-reads')
          return channel.attrs(id, file(undoSharedReads));
        if (transferFollowups && path === '/fixture-history-tree-reads')
          return channel.attrs(id, file(historyTreeReads));
        if (transferFollowups && path === '/fixture-move-time-removals')
          return channel.attrs(id, file(moveTimeRemovals));
        if (transferFollowups && path === '/fixture-conflicting-hash-opens')
          return channel.attrs(id, file(conflictingHashOpens));
        if (lateCopyTimes.has(path)) {
          const timing = lateCopyTimes.get(path);
          const attrs = file(data.get(path).length, path);
          if (path === moveTimePath) return channel.attrs(id, timing.closes < 2 ? attrs : withoutTime(attrs));
          return channel.attrs(id, timing.afterClose && timing.closes >= 2 ? attrs : withoutTime(attrs));
        }
        if (path === '/home/undo-conflict/tree/nested' && undoListingConflict.startsWith('nested-time'))
          return channel.attrs(id, withoutTime(directory));
        if (path === '/home/undo-conflict/tree' && undoListingConflict.startsWith('root-time'))
          return channel.attrs(id, withoutTime(directory));
        if (transferFollowups && path.startsWith('/fixture-undo-listing-')) {
          undoListingConflict = path.slice('/fixture-undo-listing-'.length);
          cleanupStats.delete('/home/late-metadata/empty-delete');
          if (undoListingConflict === 'link-before-remove-time')
            data.set('/home/late-metadata/link-delete', Buffer.alloc(0));
          return channel.attrs(id, file(0));
        }
        if (transferFollowups && path === '/home/undo-conflict/a.bin')
          return channel.attrs(id, file(undefined, path));
        if (transferFollowups && path === '/home/undo-conflict/b.bin' && undoListingConflict === 'omitted-stat')
          return channel.attrs(id, withoutTime(file(undefined, path)));
        if (path === '/home/undo-conflict/c.bin' && undoListingConflict.startsWith('handle-time'))
          return channel.attrs(id, withoutTime(file(60, path)));
        if (path === '/home/listed-folder/listed-only.bin' && undoListingConflict.startsWith('child-time'))
          return channel.attrs(id, withoutTime(file(undefined, path)));
        if (transferFollowups && path === '/fixture-history-short-opens')
          return channel.attrs(id, file(cases.get('/home/history-short-once.bin').opens));
        if (transferFollowups && path === '/fixture-hide-clipboard-size') {
          hideClipboardSize = true;
          return channel.attrs(id, file(0));
        }
        if (transferFollowups && path === '/fixture-deny-undo-parent') {
          denyUndoParent = true;
          return channel.attrs(id, file(0));
        }
        if (transferFollowups && path === '/fixture-change-undo-target') {
          const target = '/home/listed-destination/listed-only.bin';
          data.set(target, Buffer.alloc(80, 0x62));
          return channel.attrs(id, file(0));
        }
        if (transferFollowups && path === '/fixture-change-handle-size') {
          const source = '/home/changed-handle-short.bin';
          cases.get(source).name = 'changed-handle';
          data.set(source, Buffer.alloc(80, 0x62));
          return channel.attrs(id, file(0));
        }
        if (transferFollowups && path === '/fixture-listed-folder-reads')
          return channel.attrs(id, file(listedFolderReads));
        if (transferFollowups && path === '/fixture-delay-close') {
          reopenRequests = 0;
          const close = client._protocol.channelClose;
          client._protocol.channelClose = function (recipient) {
            if (recipient !== channel.outgoing.id) return close.call(this, recipient);
            client._protocol.channelClose = close;
            if (requestedCloseRelease) {
              close.call(this, recipient);
              const acknowledge = requestedCloseRelease;
              requestedCloseRelease = undefined;
              acknowledge();
            } else {
              heldTransferClose = () => close.call(this, recipient);
            }
          };
          return channel.attrs(id, file(0));
        }
        if (transferFollowups && path === '/fixture-complete-read-eofs')
          return channel.attrs(id, file(cases.get('/home/complete.bin').eofCount));
        if (transferFollowups && path === '/fixture-final-renames')
          return channel.attrs(id, file(finalRenameCalls));
        if (ownership && path === '/fixture-held-read-count')
          return channel.attrs(id, file(heldReads.length));
        if (clipboard && path === '/fixture-await-first-paste-unit') {
          const reply = () => channel.attrs(id, file(pasted.length));
          if (pasted.length >= 10) reply(); else pasteObserved = reply;
          clipboardTerminal.write('\r\n' + Array.from({ length: 80 }, (_, row) =>
            'clipboard-retained-' + row + '\r\n').join(''));
          return;
        }
        if (clipboard && path === '/fixture-paste-framing') {
          const expected = Buffer.from('\x1b[200~😀\x1b[201~');
          return channel.attrs(id, file(pasted.equals(expected) ? expected.length : 0));
        }
        if (directories.has(path)) channel.attrs(id, directory);
        else if (cases.get(path)?.name === 'omitted-short' && cases.get(path).stats++ === 0)
          channel.attrs(id, file(100, path));
        else if (data.has(path)) channel.attrs(id, isSizeHidden(path) || transferFollowups && path.startsWith('/home/listed-destination/')
          ? file(undefined, path) : pathAttrs(path));
        else status(id, 2);
      });
      channel.on('MKDIR', (id, path, attrs) => {
        if (splitMkdir) {
          ++splitMkdirCount;
          setTimeout(() => {
            const result = path === '/home/split' && splitMkdirCount === 1 ? 0 :
              path === '/home/deny!' && splitMkdirCount === 2 ? 3 :
              path === '/home/after' && splitMkdirCount === 3 ? 0 : 4;
            status(id, attrs.mode === 0o700 ? result : 4);
            ++splitMkdirReplies;
            if (path === '/home/after') transferShell.write(String(splitMkdirReplies));
            client._protocol.channelClose(channel.outgoing.id);
          }, 80);
          return;
        }
        if (attrs.mode !== 0o700) return status(id, 3);
        if (directories.has(path) || data.has(path)) return status(id, 4);
        directories.add(path);
        status(id, 0);
        if (ownership && path === '/home/fixture-input') ownedTerminal.write('marker\r\n\x1b[6n');
        if (ownership && path === '/home/fixture-release-reads')
          for (const complete of heldReads.splice(0).reverse()) complete();
        if (ownership && path === '/home/fixture-rekey')
          client.rekey(error => {
            if (error) return ownedTerminal.destroy(error);
            client._protocol.channelWindowAdjust(ownedTerminal.outgoing.id, 4096);
          });
      });
      channel.on('RMDIR', (id, path) => status(id, directories.delete(path) ? 0 : 2));
      const lists = new Map();
      let nextList = 0;
      channel.on('OPENDIR', (id, path) => {
        if (path === '/home/undo-conflict/tree' && undoListingConflict.startsWith('shared-folder-')) historyTreeReads++;
        if (transferFollowups && path === '/home/undo-shared') undoSharedReads++;
        if (denyUndoParent && path === '/home/size-hidden-destination') return status(id, 3);
        if (transferFollowups && path === '/home/listed') listedFolderReads++;
        if (failNextRemoteListing && path === '/home/lost-rename') {
          failNextRemoteListing = false;
          return status(id, 3);
        }
        if (!directories.has(path)) return status(id, 2);
        const handle = `dir:${++nextList}`;
        lists.set(handle, path);
        channel.handle(id, Buffer.from(handle));
      });
      channel.on('READDIR', (id, handle) => {
        const path = lists.get(handle.toString());
        if (!path) return status(id, 1);
        lists.delete(handle.toString());
        const parent = require('node:path').posix.dirname;
        const basename = require('node:path').posix.basename;
        channel.name(id, [{ filename: '.', attrs: directory }, ...Array.from(directories)
          .filter(name => name !== path && parent(name) === path &&
            !(name === '/home/undo-conflict/tree' && undoListingConflict === 'shared-folder-missing'))
          .map(name => ({ filename: basename(name), attrs:
            name === '/home/undo-conflict/tree' && undoListingConflict === 'shared-folder-link'
              ? { ...directory, mode: 0o120777 } :
            name === '/home/undo-conflict/tree' && ['shared-folder-mtime', 'root-time-changed'].includes(undoListingConflict)
              ? { ...directory, mtime: directory.mtime + 1 } :
            name === '/home/undo-conflict/tree/nested' && undoListingConflict === 'nested-time-changed'
              ? { ...directory, mtime: directory.mtime + 60 } : directory })),
          ...(path === '/home/undo-conflict' && undoListingConflict === 'redo-collision'
            ? [{ filename: 'b-copy.bin', attrs: file(60) }] : []),
          ...Array.from(data).filter(([name]) => parent(name) === path &&
            !(name === '/home/undo-conflict/b.bin' && undoListingConflict === 'missing')).map(([name]) => {
            let attrs = isSizeHidden(name) || hideClipboardSize && name === '/home/listed-folder/listed-only.bin'
              ? file(undefined, name) : cases.get(name)?.name.startsWith('listed-') ? file(100, name) : pathAttrs(name);
            if (name === '/home/undo-conflict/b.bin') {
              if (undoListingConflict === 'size') attrs = file(100, name);
              if (undoListingConflict === 'size-before-hash') attrs = file(61, name);
              if (undoListingConflict === 'link') attrs = { ...attrs, mode: 0o120777 };
              if (undoListingConflict === 'mtime') attrs = { ...attrs, mtime: attrs.mtime + 1 };
            }
            if (name === '/home/undo-conflict/c.bin' && undoListingConflict.startsWith('handle-time'))
              attrs = withoutTime(attrs);
            if (name === '/home/listed-folder/listed-only.bin' && undoListingConflict === 'child-time-changed')
              attrs = { ...attrs, mtime: attrs.mtime + 1 };
            if (name === '/home/listed-folder/listed-only.bin' && undoListingConflict === 'folder-link')
              attrs = { ...attrs, mode: 0o120777 };
            if (name === moveTimePath) {
              const closes = lateCopyTimes.get(name).closes;
              attrs = closes < 2 ? attrs : closes === 2 ? withoutTime(attrs) : { ...attrs, mtime: attrs.mtime + 1 };
            } else if (lateCopyTimes.has(name)) attrs = withoutTime(attrs);
            if (name.startsWith('/home/late-metadata/.tabtty-') && (undoListingConflict === 'stage-mode-unverified' ||
                undoListingConflict === 'setter-mode-unverified' && stageReopens.has(name))) attrs = { ...attrs, mode: undefined };
            if (name.startsWith('/home/late-metadata/.tabtty-') && undoListingConflict === 'setter-time-list-conflict')
              attrs = { ...attrs, mtime: 961 };
            if (name.startsWith('/home/late-metadata/.tabtty-') &&
                ['setter-time-list-unknown', 'setter-time-always-unknown'].includes(undoListingConflict))
              attrs = withoutTime(attrs);
            if (name === '/home/late-metadata/link-delete' && undoListingConflict === 'link-before-remove-time')
              attrs = { ...attrs, mode: 0o120777, mtime: 961 };
            if (name === '/home/listed-destination/listed-only.bin' && undoListingConflict === 'last-removal-kind-omitted')
              attrs = { ...attrs, mode: undefined };
            return { filename: basename(name), attrs };
          })]);
      });
      channel.on('OPEN', (id, path, flags, attrs) => {
        if (!(flags & 8) && path.startsWith('/home/late-metadata/.tabtty-') && undoListingConflict === 'hash-missing') {
          failedWriteReplacements.add(path);
          data.set(path, Buffer.alloc(17, 0x7a));
          return status(id, 2);
        }
        if (!(flags & 8) && path.startsWith('/home/late-metadata/.tabtty-') &&
            (oversizedSetter() || ['metadata-refused', 'metadata-fstat', 'readback-close', 'setter-refusal',
              'setter-mode-unverified', 'setter-time-list-conflict', 'setter-time-list-unknown', 'setter-time-always-unknown',
              'readback-fstat-failure'].includes(undoListingConflict))) {
          const count = (stageReopens.get(path) ?? 0) + 1;
          stageReopens.set(path, count);
          if (count > 1 && undoListingConflict === 'metadata-refused') return status(id, 3);
          if (count === 1 && undoListingConflict === 'setter-oversize-without-hash') return status(id, 3);
        }
        if (flags & 8) {
          if (!(flags & 32) || attrs.mode !== 0o600) return status(id, 3);
          if (transferFollowups && path.startsWith('/home/refuse-create/')) return status(id, 3);
          if (data.has(path)) return status(id, 4);
          data.set(path, Buffer.alloc(0));
          if (transferFollowups && path.startsWith('/home/lost-create/')) return channel.end();
        }
        if (!data.has(path)) return status(id, 2);
        if (path === '/home/undo-conflict/b.bin' && undoListingConflict === 'size-before-hash') conflictingHashOpens++;
        const lateCopy = lateCopyTimes.get(path);
        if (lateCopy) {
          lateCopy.opens++;
          lateCopy.eof = false;
        }
        if (cases.has(path)) {
          const test = cases.get(path);
          test.eof = false;
          test.opens = (test.opens ?? 0) + 1;
        }
        channel.handle(id, Buffer.from(path));
      });
      channel.on('WRITE', (id, handle, offset, chunk) => {
        const path = handle.toString();
        if (undoListingConflict === 'write-replaced' && path.startsWith('/home/late-metadata/.tabtty-')) {
          failedWriteReplacements.add(path);
          data.set(path, Buffer.alloc(67, 0x7a));
          return status(id, 3);
        }
        if (undoListingConflict === 'write-shrunk' && path.startsWith('/home/late-metadata/.tabtty-') && offset > 0) {
          failedWriteReplacements.add(path);
          data.set(path, Buffer.alloc(0));
          return status(id, 3);
        }
        if (['cleanup-last-size', 'cleanup-last-fifo', 'cleanup-last-socket'].includes(undoListingConflict) &&
            path.startsWith('/home/late-metadata/.tabtty-')) {
          failedWriteReplacements.add(path);
          cleanupStats.set(path, 0);
          if (undoListingConflict !== 'cleanup-last-size') data.set(path, Buffer.from(chunk));
          return status(id, 3);
        }
        if (transferFollowups && path.startsWith('/home/lost-cleanup/')) return status(id, 3);
        if (path === tailPath) offset -= tailStart;
        if (offset !== data.get(path).length) return status(id, 4);
        data.set(path, Buffer.concat([data.get(path), chunk]));
        status(id, 0);
      });
      channel.on('READ', (id, handle, offset, count) => {
        if (undoListingConflict === 'hash-read-missing' && handle.toString().startsWith('/home/late-metadata/.tabtty-'))
          return status(id, 2);
        const content = data.get(handle.toString());
        if (!content) return status(id, 2);
        if (handle.toString() === tailPath) {
          if (offset < tailStart) return status(id, 4);
          offset -= tailStart;
          if (offset === 0 && content.length && count) {
            // Keep ssh2's response framing and split only the SSH DATA delivery.
            // Three bytes at 800 ms intervals outlast a two-second inactivity limit.
            const tail = content.subarray(0, count);
            const protocol = client._protocol;
            const original = protocol.channelData;
            protocol.channelData = (recipient, frame) => {
              const send = bytes => original.call(protocol, recipient, bytes);
              if (recipient !== channel.outgoing.id) return send(frame);
              let position = frame.length - tail.length;
              send(frame.subarray(0, position));
              const timer = setInterval(() => {
                if (channel.outgoing.state !== 'open') return clearInterval(timer);
                send(frame.subarray(position, position + 1));
                if (++position === frame.length) clearInterval(timer);
              }, 800);
            };
            try { return channel.data(id, tail); }
            finally { protocol.channelData = original; }
          }
        }
        const test = cases.get(handle.toString());
        if (test) {
          const short = test.name.endsWith('short') || test.name === 'history-short-once' && test.opens === 1;
          if (offset === 0) return channel.data(id, content.subarray(0, 60));
          if (offset === 60 && !short) return channel.data(id, content.subarray(60));
          if (offset !== (short ? 60 : content.length)) return status(id, 4);
          test.eof = true;
          test.eofCount++;
          return status(id, 1);
        }
        if (offset >= content.length) {
          const lateCopy = lateCopyTimes.get(handle.toString());
          if (lateCopy) lateCopy.eof = true;
          return status(id, 1);
        }
        if (ownership && handle.toString() === '/home/held-reads') {
          heldReads.push(() => channel.data(id, content.subarray(offset, offset + count)));
          return;
        }
        if (transferEof && handle.toString() === '/home/pending') {
          transferShell.once('data', bytes => {
            if (!bytes.equals(Buffer.from('A'))) return status(id, 4);
            channel.data(id, content.subarray(offset, offset + count));
          });
          transferShell.write('read pending');
          transferShell.eof();
          return;
        }
        channel.data(id, content.subarray(offset, offset + count));
      });
      channel.on('CLOSE', (id, handle) => {
        const stagePath = handle.toString();
        if (!replacedStage && undoListingConflict === 'staged-replaced' &&
            stagePath.startsWith('/home/late-metadata/.tabtty-') && data.get(stagePath)?.length === 60) {
          replacedStage = stagePath;
          data.set(replacedStage, Buffer.alloc(67, 0x7a));
        }
        if (undoRaceCloses !== undefined && handle.toString() === undoRacePath) undoRaceCloses++;
        const lateCopy = lateCopyTimes.get(handle.toString());
        if (lateCopy) lateCopy.closes++;
        if (stageCloseErrors.delete(handle.toString())) return status(id, 4);
        if (undoListingConflict === 'readback-close' && stageReopens.get(stagePath) === 2) {
          const previous = fileTimes.get(stagePath);
          fileTimes.set(stagePath, { ...previous, mtime: previous.mtime + 60 });
          failedWriteReplacements.add(stagePath);
          return status(id, 3);
        }
        status(id, 0);
      });
      channel.on('FSTAT', (id, handle) => {
        const path = handle.toString();
        if (undoListingConflict === 'hash-fstat-missing' && path.startsWith('/home/late-metadata/.tabtty-'))
          return status(id, 2);
        if (oversizedSetter() && stageReopens.get(path) > 1) {
          failedWriteReplacements.add(path);
          data.set(path, Buffer.alloc(67, 0x7a));
          return channel.attrs(id, file(67, path));
        }
        if (undoListingConflict === 'metadata-fstat' && stageReopens.get(path) > 1) return status(id, 3);
        if (undoListingConflict === 'readback-fstat-failure' && stageReopens.get(path) > 1) return status(id, 4);
        const content = data.get(path);
        if (content && stageReopens.has(path) && undoListingConflict === 'readback-fstat-failure')
          return channel.attrs(id, withoutTime(file(content.length, path)));
        if (content && stageReopens.has(path) && undoListingConflict === 'setter-time-always-unknown')
          return channel.attrs(id, withoutTime(file(content.length, path)));
        if (content && stageReopens.has(path) && ['setter-time-list-conflict', 'setter-time-list-unknown'].includes(undoListingConflict)) {
          const attrs = file(content.length, path);
          return channel.attrs(id, stageReopens.get(path) === 1 ? { ...attrs, mtime: 900 } : withoutTime(attrs));
        }
        if (content && undoListingConflict === 'setter-refusal' && stageReopens.has(path)) {
          const attrs = file(content.length, path);
          return channel.attrs(id, stageReopens.get(path) === 1 ? withoutTime(attrs) : { ...attrs, mtime: 900 });
        }
        if (content && undoListingConflict === 'readback-close' && stageReopens.get(path) === 2)
          return channel.attrs(id, file(content.length, path));
        if (content && ['listed-time-mismatch', 'readback-close'].includes(undoListingConflict) &&
            path.startsWith('/home/late-metadata/')) return channel.attrs(id, withoutTime(file(content.length, path)));
        const lateCopy = lateCopyTimes.get(path);
        if (lateCopy) {
          const attrs = file(content.length, path);
          if (undoListingConflict === 'late-download-time-changed' && path === '/home/late-download-time.bin')
            return channel.attrs(id, { ...attrs, mtime: attrs.mtime + 1 });
          return channel.attrs(id, !lateCopy.afterClose && lateCopy.opens === 2 && lateCopy.eof ? attrs : withoutTime(attrs));
        }
        if (content && path === '/home/undo-conflict/c.bin' && undoListingConflict === 'handle-time-changed') {
          const attrs = file(content.length, path);
          return channel.attrs(id, { ...attrs, mtime: attrs.mtime + 1 });
        }
        if (content && path === '/home/listed-folder/listed-only.bin' && undoListingConflict.startsWith('child-time'))
          return channel.attrs(id, withoutTime(file(undefined, path)));
        if (content && transferFollowups && path.startsWith('/home/undo-race/'))
          return channel.attrs(id, withoutTime(file(undefined, path)));
        if (content && (isSizeHidden(path) || transferFollowups && path.startsWith('/home/listed-destination/')))
          return channel.attrs(id, file(undefined, path));
        const test = cases.get(path);
        if (test?.name === 'history-conflict')
          return channel.attrs(id, file(test.stats++ === 0 ? 101 : 100, path));
        if (test?.name.startsWith('changed-handle'))
          return channel.attrs(id, file(content.length, path));
        if (test?.name === 'first-handle-short')
          return channel.attrs(id, file(test.stats++ === 0 ? 100 : undefined, path));
        if (test) return channel.attrs(id, file(
          test.name.startsWith('late') || test.name.startsWith('listed-') || test.name === 'unknown' || test.name === 'omitted-short'
            ? undefined : test.name === 'conflict' ? 101 : 100, path));
        if (content) channel.attrs(id, file(content.length, path));
        else status(id, 2);
      });
      channel.on('FSETSTAT', (id, handle, attrs) => {
        const path = handle.toString();
        if (!data.has(path)) return status(id, 2);
        const lateMetadata = path.startsWith('/home/late-metadata/.tabtty-');
        if (lateMetadata && (oversizedSetter() || ['setter-mode-unverified', 'setter-time-list-conflict', 'setter-time-list-unknown',
          'setter-time-always-unknown'].includes(undoListingConflict)))
          unsafeTimeRequests++;
        if (lateMetadata && undoListingConflict === 'setter-refusal') return status(id, 3);
        if (lateMetadata && undoListingConflict === 'metadata-close') stageCloseErrors.add(path);
        fileTimes.set(path, { atime: attrs.atime,
          mtime: lateMetadata && ['metadata-mismatch', 'handle-time-mismatch', 'listed-time-mismatch'].includes(undoListingConflict)
            ? attrs.mtime + 60 : attrs.mtime });
        if (lateMetadata && undoListingConflict === 'stage-disappeared') absentStage = path;
        status(id, 0);
      });
      channel.on('RENAME', (id, from, to) => {
        const loseReply = transferFollowups && to.startsWith('/home/lost-rename/');
        if (loseReply) finalRenameCalls++;
        if (!data.has(from) || data.has(to)) return status(id, 4);
        if (undoListingConflict === 'setter-refusal' && from.startsWith('/home/late-metadata/.tabtty-')) {
          failedWriteReplacements.add(from);
          data.set(from, Buffer.alloc(data.get(from).length, 0x7a));
          fileTimes.set(from, { atime: 961, mtime: 961 });
          return status(id, 3);
        }
        data.set(to, data.get(from));
        data.delete(from);
        if (fileTimes.has(from)) {
          fileTimes.set(to, fileTimes.get(from));
          fileTimes.delete(from);
        }
        if (loseReply) {
          failNextRemoteListing = true;
          return channel.end();
        }
        status(id, 0);
      });
      channel.on('REMOVE', (id, path) => {
        if (failedWriteReplacements.has(path) || path === absentStage) unownedStageRemovals++;
        if (path === replacedStage) replacedStageRemovals++;
        if (path === moveTimePath) moveTimeRemovals++;
        if (transferFollowups && path === undoRacePath) undoRaceRemovals++;
        if (transferFollowups && path.startsWith('/home/lost-cleanup/')) return channel.end();
        fileTimes.delete(path);
        status(id, data.delete(path) ? 0 : 2);
      });
    });
    const testStartup = process.env.TABTTY_INTEROP_EARLY_DATA && username === 'tabtty-interop';
    let latestEofGrid = false;
    session.on('pty', (acceptPty, rejectPty, size) => {
      if (testStartup && (size.cols !== 120 || size.rows !== 40))
        throw Error('Expected the actual 120x40 viewport at PTY startup.');
      if (username === 'tabtty-rekey-close')
        return rotateHost(() => setTimeout(() => client._protocol.channelClose(session._chanInfo.outgoing.id), 200));
      if (username === 'tabtty-rekey-pty') return rotateHost(() => acceptPty());
      acceptPty();
    });
    session.on('window-change', (accept, reject, size) => {
      if (username === 'tabtty-eof') latestEofGrid = size.cols === 132 && size.rows === 50;
      if (accept) accept();
    });
    session.on('shell', (acceptShell, rejectShell) => {
      if (transferEof) {
        if (transferShell) return rejectShell();
        transferShell = acceptShell();
        return;
      }
      if (username === 'tabtty-early-eof') {
        const id = session._chanInfo.outgoing.id;
        client._protocol.channelData(id, Buffer.from('early '));
        client._protocol.channelExtData(id, Buffer.from('stderr\xe3', 'latin1'), 1);
        client._protocol.channelEOF(id);
        const channel = acceptShell();
        let input = '';
        channel.on('data', bytes => {
          input += bytes.toString();
          if (input === 'reverse') channel.exit(7);
        });
        return;
      }
      if (username === 'tabtty-startup-timeout') {
        client._protocol.channelData(session._chanInfo.outgoing.id, Buffer.from('SAFE\x1b[6n'));
        acceptShell().on('error', () => {});
        return;
      }
      if (username === 'tabtty-startup-credit') {
        const id = session._chanInfo.outgoing.id;
        const protocol = client._protocol;
        protocol.channelData(id, Buffer.from('\x1b[6n'));
        const stream = acceptShell();
        const adjust = protocol._handlers.CHANNEL_WINDOW_ADJUST;
        protocol._handlers.CHANNEL_WINDOW_ADJUST = (p, recipient, amount) => {
          adjust(p, recipient, amount);
          protocol.channelWindowAdjust(id, 4096);
        };
        let input = '';
        stream.on('data', bytes => {
          input += bytes.toString('ascii');
          if (input === '\x1b[1;1RK') stream.write('ordered');
        });
        for (let i = 0; i < 16; i++) protocol.channelData(id, Buffer.alloc(32768));
        return;
      }
      if (username === 'tabtty-startup-limit') {
        const text = 'SAFE\r\n'.padEnd(1024, ' ') + '\x1b[5n'.repeat(129);
        client._protocol.channelData(session._chanInfo.outgoing.id, Buffer.from(text));
        return rejectShell();
      }
      if (username === 'tabtty-startup-drain') {
        acceptShell().on('error', () => {});
        client._protocol.channelData(session._chanInfo.outgoing.id, Buffer.from('AFTER'));
        return rotateHost(() => {});
      }
      if (username === 'tabtty-rekey-shell') return rotateHost(() => acceptShell());
      if (username === 'tabtty-rekey-pty') return acceptShell();
      if (username === 'tabtty-shell-refused' || username === 'tabtty-shell-cancelled') {
        const recipient = session._chanInfo.outgoing.id;
        client._protocol.channelData(recipient, Buffer.from('early data '));
        client._protocol.channelExtData(recipient, Buffer.from('early stderr'), 1);
        if (username === 'tabtty-shell-refused') rejectShell();
        // The cancelled case leaves the request outstanding until connection close.
        return;
      }
      const start = () => {
        const channel = acceptShell();
        if (username === 'tabtty-rekey-auth' || username === 'tabtty-rekey-service') return;
        if (username === 'tabtty-rekey-history') {
          setTimeout(() => rotateHost(() => {
            channel.write('trusted');
            setTimeout(() => rotateHost(() => channel.write('withheld')), 180);
          }), 100);
          return;
        }
        if (username === 'tabtty-rekey-disconnect') {
          setTimeout(() => rotateHost(() => {
            // Fill the trust hold queue exactly. DISCONNECT still belongs to
            // the transport and must cancel the decision at this boundary.
            for (let i = 0; i < 128; i++) channel.write('a');
            setTimeout(() => client.end(), 250);
          }), 150);
          return;
        }
        if (username === 'tabtty-status' || username === 'tabtty-signal') {
          channel.once('data', () => {
            if (username === 'tabtty-status') channel.exit(37);
            else channel.exit('TERM', false, 'Peer diagnostic');
            channel.end('after notification');
          });
          return;
        }
        if (username === 'tabtty-stderr-burst') {
          channel.once('data', request => {
            if (request.toString() !== 'burst') return channel.close();
            for (let index = 0; index < 1536; index++) {
              if (index === 768) channel.exit(7);
              if (index % 2 === 0) channel.write('A');
              else channel.stderr.write('B');
            }
            channel.write('\r\nburst finished');
            channel.once('data', reverse => {
              if (reverse.toString() === 'reverse') channel.write('\r\nreverse confirmed');
              channel.end();
            });
          });
          return;
        }
        if (delayedSftp) {
          delayedTerminal = channel;
          channel.on('data', bytes => {
            switch (bytes.toString()) {
              case 'release open':
                openLate();
                break;
              case 'release close':
                closeLate();
                break;
              case 'probe':
                channel.write('terminal alive\n');
                break;
            }
          });
          return;
        }
        if (macroWindow) {
          let observed = '';
          channel.on('data', bytes => {
            observed += bytes.toString('hex');
            if (observed === 'e697') setTimeout(() => {
              if (!channel.destroyed) client._protocol.channelWindowAdjust(channel.outgoing.id, 16);
            }, username === 'tabtty-macro-fast' ? 50 : 1550);
            if (observed === 'e697a50d58') channel.close();
          });
          return;
        }
        if (username === 'tabtty-key-timeout') {
          channel.once('data', bytes => channel.write(bytes.toString('hex') + '\n'));
          return;
        }
        if (tinyWindow) {
          let observed = '';
          channel.on('data', bytes => {
            observed += bytes.toString('ascii');
            if (observed === 'AB') {
              rotateHost(() => client._protocol.channelWindowAdjust(channel.outgoing.id, 2));
            } else {
              channel.write(observed, () => channel.close());
            }
          });
          return;
        }
        if (splitMkdir) {
          transferShell = channel;
          channel.on('data', () => channel.write(splitMkdirCount === splitMkdirReplies ? String(splitMkdirCount) : '!'));
          return;
        }
        if (username === 'tabtty-send-progress') {
          channel.on('data', bytes => channel.write(bytes));
          return;
        }
        if (pasteProgress) {
          channel.resume();
          return;
        }
        if (clipboard) {
          clipboardTerminal = channel;
          channel.on('data', data => {
            if (pasted.length < 64) pasted = Buffer.concat([pasted, data]);
            if (pasteObserved && pasted.length >= 10) {
              const notify = pasteObserved;
              pasteObserved = undefined;
              notify();
            }
          });
          channel.write('\x1b[?2004hclipboard fixture ready');
          return;
        }
        if (username === 'tabtty-mouse-eof') {
          let reports = '';
          channel.on('data', bytes => {
            reports += bytes.toString();
            if (reports === '\x1b[<0;2;2M') channel.eof();
            if (reports === '\x1b[<0;2;2M\x1b[<0;2;2mK') channel.close();
          });
          channel.write('\x1b[?1000h\x1b[?1006hready');
          return;
        }
        if (username === 'tabtty-eof') {
          let input = '';
          channel.on('data', bytes => {
            input += bytes.toString();
            if (input === 'reverse input' && latestEofGrid) channel.close();
          });
          channel.write(Buffer.from([0x74, 0x61, 0x69, 0x6c, 0xe3]));
          channel.eof();
          return;
        }
        if (ownership) {
          ownedTerminal = channel;
          let input = '';
          channel.on('data', bytes => {
            input += bytes.toString();
            const expected = 'manual\x1b[2;1R';
            if (!expected.startsWith(input)) return channel.destroy(new Error('Unexpected committed terminal bytes.'));
            if (input === expected) channel.write('confirmed');
          });
          return;
        }
        if (username.startsWith('tabtty-sftp')) {
          channel.on('data', data => {
            const probe = /^(release-close|count-opens) ([0-9]+)$/.exec(data.toString());
            if (transferFollowups && probe) {
              const report = () => channel.write(`\r\nopens-${probe[2]}: ${reopenRequests}\r\n`);
              if (probe[1] === 'release-close') {
                if (!heldTransferClose) {
                  requestedCloseRelease = report;
                  return;
                }
                heldTransferClose();
                heldTransferClose = undefined;
              }
              report();
              return;
            }
            channel.write(data);
            client.rekey(error => { if (error) channel.destroy(error); });
          });
          return;
        }
        channel.once('data', data => {
          const expected = process.env.TABTTY_INTEROP_POST_CONNECTION ? 'go\r' : 'go';
          if (data.toString() !== expected) throw Error('Unexpected terminal input.');
          channel.write(Buffer.from([0x82, 0xa0]));
          client.rekey(error => {
            if (error) throw error;
            channel.stderr.write(Buffer.from('!'));
            channel.end();
            channel.close();
          });
        });
      };
      if (testStartup) {
        client._protocol.channelData(session._chanInfo.outgoing.id, Buffer.from('early '));
        setTimeout(start, 2500);
      } else start();
    });
  }));
}
const rotationFile = process.env.TABTTY_INTEROP_ROTATION_FILE;
const banner = rotationFile ? 'TabTty integration peer banner' : undefined;
const server = new Server({ hostKeys: [key], algorithms, banner }, serve);
server.on('error', error => { console.error(error); process.exitCode = 1; });
let listener = server;
if (rotationFile) {
  const rotated = new Server({ hostKeys: [{ key: ephemeralHostKey() }], algorithms, banner }, serve);
  listener = require('node:net').createServer(socket => {
    (fs.existsSync(rotationFile) ? rotated : server).injectSocket(socket);
  });
}
listener.listen(0, '127.0.0.1', () => fs.writeFileSync(process.argv[2], String(listener.address().port)));
