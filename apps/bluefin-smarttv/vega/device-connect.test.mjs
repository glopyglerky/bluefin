// SPDX-License-Identifier: GPL-3.0-only
import assert from 'node:assert/strict';
import test from 'node:test';
import {createDeviceLinks, encodeTextImport, maxImportBytes} from './device-connect.mjs';

const code = 'DEVICE-LINK-CODE';
const invitation = {code, expires: 5000, appearance: 'dark', png: 'QUJDRA=='};
const ready = {peers: [], ready: true, busy: false, issuer: false, claim: null, invitation: null, message: ''};

function fixture(responses = {}) {
  const history = [];
  const links = createDeviceLinks({async invoke(action, text) {
    history.push([action, text]);
    const response = responses[action] ? await responses[action](text) : ready;
    return JSON.stringify({ok: true, value: response});
  }});
  return {links, history};
}

test('the surface sends only native actions, theme, a device code or a public peer fingerprint', async () => {
  const {links, history} = fixture();
  await links.activate('light');
  await links.issue();
  await links.refresh();
  await links.cancel();
  await links.receive('  ' + code + ' ');
  await links.resume();
  await links.discardExpired();
  await links.forget('02'.repeat(32));
  await links.deactivate();
  assert.deepEqual(history, [
    ['open', 'light'], ['issue', ''], ['snapshot', ''], ['retire', ''], ['claim', code],
    ['resume', ''], ['clearExpired', ''], ['forget', '02'.repeat(32)], ['close', ''],
  ]);
});

test('the chosen invitation lifetime reaches the existing native issuer', async () => {
  const {links, history} = fixture();
  await links.activate('dark');
  await links.issue(7200);
  assert.equal(await links.issue(86400), false);
  assert.deepEqual(history, [['open', 'dark'], ['issue', '7200']]);
});

test('native snapshot, including waiting for receipt, controls the QR and linked device list', async () => {
  const peer = '02'.repeat(32);
  const {links} = fixture({
    issue: () => ({...ready, issuer: true, busy: true, invitation}),
    snapshot: () => ({...ready, issuer: true, peers: [peer], message: 'Waiting for receipt'}),
    retire: () => ({...ready, peers: [peer]}),
  });
  await links.activate('dark');
  await links.issue();
  assert.equal(links.snapshot().invitation.code, code);
  await links.refresh();
  assert.equal(links.snapshot().invitation, null);
  assert.deepEqual(links.snapshot().peers, [peer]);
  assert.equal(links.snapshot().issuer, true);
  await links.cancel();
  assert.equal(links.snapshot().issuer, false);
});

test('changing themes requests presentation from the same owner without issuing any second code', async () => {
  const {links, history} = fixture({open: theme => ({...ready, invitation: {...invitation, appearance: theme}})});
  await links.activate('dark');
  await links.activate('light');
  assert.equal(links.snapshot().invitation.appearance, 'light');
  assert.deepEqual(history, [['open', 'dark'], ['open', 'light']]);
});

test('acknowledgement phase and native errors survive snapshot projection', async () => {
  const claim = {phase: 'acknowledge', expires: 5000};
  const {links} = fixture({claim: () => ({...ready, claim, message: 'Resume the saved request'})});
  await links.activate('dark');
  await links.receive(code);
  assert.deepEqual(links.snapshot().claim, claim);
  assert.equal(links.snapshot().message, 'Resume the saved request');
});

test('leaving Connect suppresses a late QR and sends native shutdown before reentering', async () => {
  let resolved;
  const issued = new Promise(done => { resolved = done; });
  const {links, history} = fixture({issue: () => issued});
  const published = [];
  const unsubscribe = links.subscribe(value => { if (value.invitation) published.push(value.invitation); });
  await links.activate('dark');
  const inFlight = links.issue();
  const closing = links.deactivate();
  const reopened = links.activate('light');
  resolved({...ready, invitation});
  await Promise.all([inFlight, closing, reopened]);
  assert.deepEqual(published, []);
  assert.deepEqual(history, [['open', 'dark'], ['issue', ''], ['close', ''], ['open', 'light']]);
  unsubscribe();
});

test('a failed close blocks the successor until native accepts a retry', async () => {
  let canClose = false;
  const {links, history} = fixture({close: () => {
    if (!canClose) throw Error('native bridge disconnected');
    return ready;
  }});
  await links.activate('dark');
  await links.deactivate();
  await links.activate('light');
  assert.equal(links.snapshot().ready, false);
  assert.match(links.snapshot().message, /Could not close/);
  assert.deepEqual(history, [['open', 'dark'], ['close', ''], ['close', '']]);
  canClose = true;
  await links.activate('light');
  assert.equal(links.snapshot().ready, true);
  assert.deepEqual(history.slice(-2), [['close', ''], ['open', 'light']]);
});

test('native unavailability never reports an active local identity', async () => {
  const {links} = fixture({open: () => { throw Error('Vega private application storage is unavailable.'); }});
  await links.activate('dark');
  assert.equal(links.snapshot().ready, false);
  assert.equal(links.snapshot().invitation, null);
  assert.match(links.snapshot().message, /private application storage/);
});

test('peer music uses native offer, playback and retirement operations', async () => {
  const id = 'aa'.repeat(32), peer = '02'.repeat(32);
  const output = {id, title: 'Shared WAV', url: 'http://127.0.0.1:48620/' + id + '/song.wav'};
  const {links, history} = fixture({
    previewAudio: () => ({...ready, receivedAudio: {title: output.title}}),
    playAudio: () => ({...ready, audioOutput: output}),
  });
  await links.activate('dark');
  await links.previewAudio(' BFM1-TEST ');
  assert.equal(links.snapshot().receivedAudio.title, output.title);
  await links.playAudio();
  assert.equal(links.snapshot().audioOutput.url, output.url);
  await links.stopAudio();
  await links.shareAudio(peer, ' bluefin-import-test.wav ');
  await links.revokeAudio('bb'.repeat(16));
  assert.deepEqual(history.slice(1), [
    ['previewAudio', 'BFM1-TEST'], ['playAudio', ''], ['stopAudio', ''],
    ['shareAudio', peer + ':bluefin-import-test.wav'], ['revokeAudio', 'bb'.repeat(16)],
  ]);
});

test('a shared audio result cannot send the native player to a remote host', async () => {
  const {links} = fixture({
    playAudio: () => ({...ready, audioOutput: {id: 'aa'.repeat(32), title: 'Shared WAV', url: 'https://external.example/song.wav'}}),
  });
  await links.activate('light');
  assert.equal(await links.playAudio(), false);
  assert.equal(links.snapshot().audioOutput, undefined);
  assert.match(links.snapshot().message, /invalid/);
});

test('app root owns the installation while Connect presentation opens and hides independently', async () => {
  const {links, history} = fixture();
  await links.start('dark');
  await links.activate('dark');
  await links.hide();
  await links.refresh();
  await links.activate('light');
  assert.equal(history.some(([operation]) => operation === 'close'), false);
  await links.deactivate();
  assert.deepEqual(history, [['start', 'dark'], ['open', 'dark'], ['hide', ''], ['snapshot', ''], ['open', 'light'], ['close', '']]);
});

test('hiding suppresses a late QR without shutting down the native mesh owner', async () => {
  let resolve;
  const pending = new Promise(done => { resolve = done; });
  const {links, history} = fixture({issue: () => pending});
  const seen = [];
  links.subscribe(value => { if (value.invitation) seen.push(value.invitation); });
  await links.start('dark');
  await links.activate('dark');
  const request = links.issue();
  const hiding = links.hide();
  resolve({...ready, invitation});
  await Promise.all([request, hiding]);
  assert.deepEqual(seen, []);
  assert.equal(history.at(-1)[0], 'hide');
  assert.equal(history.some(([operation]) => operation === 'close'), false);
});

test('all mesh commands use the common strict action contract without account decoration', async () => {
  const {links, history} = fixture();
  await links.activate('dark');
  const peer = '02'.repeat(32), topic = '03'.repeat(32), hash = '04'.repeat(32);
  const commands = [
    {action: 'refresh'}, {action: 'networkChanged'}, {action: 'pause'}, {action: 'resume'},
    {action: 'groupCreate', label: 'Family', peers: [peer]},
    {action: 'groupJoin', label: 'Family', code: 'BFG1-' + topic, peers: [peer]},
    {action: 'groupLeave', topic}, {action: 'notify', topic, change: 'catalog'},
    {action: 'share', hash, peer}, {action: 'receive', code: 'BFB1-TEST'},
    {action: 'revoke', grant: hash}, {action: 'cancelReceive'}, {action: 'clearReceived'},
  ];
  for (const command of commands) await links.protocols(command);
  assert.deepEqual(history.slice(1).map(([operation, payload]) => [operation, JSON.parse(payload)]),
    commands.map(command => ['protocols', command]));
  const length = history.length;
  for (const decoration of ['session', 'deviceSeed', 'relayAllowlist', 'accessToken', 'clientPlatform', 'path']) {
    assert.equal(await links.protocols({action: 'refresh', [decoration]: 'untrusted'}), false);
  }
  assert.equal(await links.protocols({action: 'meshIdentityCreate'}), false);
  assert.equal(history.length, length);
});

test('UTF-8 text imports use padded base64 and enforce bytes before native admission', async () => {
  for (const text of ['a', 'ab', 'abc', 'hello 🌊', 'a'.repeat(maxImportBytes), '\ud800']) {
    assert.equal(encodeTextImport(text), Buffer.from(text, 'utf8').toString('base64'));
  }
  assert.throws(() => encodeTextImport(''));
  assert.throws(() => encodeTextImport('a'.repeat(maxImportBytes + 1)));
  assert.throws(() => encodeTextImport('🌊'.repeat(maxImportBytes / 4 + 1)));
  const {links, history} = fixture();
  await links.activate('dark');
  await links.importText(' Notice ', 'hello 🌊');
  assert.deepEqual(JSON.parse(history.at(-1)[1]), {action: 'import', label: 'Notice', data: Buffer.from('hello 🌊').toString('base64')});
  await links.importFile(' Photo ', ' bluefin-import-image.bin ');
  assert.deepEqual(history.at(-1), ['importBlob', '{"label":"Photo","filename":"bluefin-import-image.bin"}']);
  await links.saveBlob('05'.repeat(32));
  assert.deepEqual(history.at(-1), ['saveBlob', '05'.repeat(32)]);
});

test('mesh operations wait for status polling and keep their own command', async () => {
  let release;
  const pending = new Promise(done => { release = done; });
  const {links, history} = fixture({snapshot: () => pending});
  await links.activate('light');
  const poll = links.refresh();
  const revoke = links.protocols({action: 'revoke', grant: '06'.repeat(32)});
  release(ready);
  await Promise.all([poll, revoke]);
  assert.deepEqual(history.slice(-2), [['snapshot', ''], ['protocols', JSON.stringify({action: 'revoke', grant: '06'.repeat(32)})]]);
});

test('a malformed native mesh snapshot is rejected instead of becoming active UI state', async () => {
  const {links} = fixture({snapshot: () => ({...ready, protocols: {running: true, received: {data: 'remote data'}}})});
  await links.activate('dark');
  assert.equal(await links.refresh(), false);
  assert.equal(links.snapshot().protocols.running, false);
  assert.match(links.snapshot().message, /mesh status is invalid/);
});
