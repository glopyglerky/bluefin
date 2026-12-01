// SPDX-License-Identifier: GPL-3.0-only
import assert from 'node:assert/strict';
import test from 'node:test';
import {createDeviceLinks} from './device-connect.mjs';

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
