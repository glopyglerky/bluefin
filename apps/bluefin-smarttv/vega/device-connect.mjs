// SPDX-License-Identifier: GPL-3.0-only
// Vega presents the native owner's public snapshot. Identity, persistence and
// every claim transition stay on the Rust side of the device boundary.
import UTF8Encoder from './utf8.cjs';
export const codeWindows = [
  {seconds: 900, label: '15 minutes'},
  {seconds: 1800, label: '30 minutes'},
  {seconds: 3600, label: '1 hour'},
  {seconds: 7200, label: '2 hours'},
];
export const maxDeviceCode = 2048;
export const maxAudioCode = 8192;
export const maxBlobCode = 8192;
export const maxImportBytes = 32768;
const maxCommandBytes = 65536;
const encoder = new UTF8Encoder();

/**
 * @typedef {{running: boolean, starting: boolean, paused: boolean, receiving: boolean,
 * received_bytes: number, error: string,
 * status: {peers: {route: {peer: {endpoint_id: number[]}}, phase: string, last_error: string | null}[],
 * owned_blobs: number, owned_bytes: number, cache_blobs: number, cache_reserved_bytes: number,
 * max_blob_bytes: number} | null,
 * groups: {topic: string, code: string, label: string, peers: string[]}[],
 * imports: {hash: string, label: string, bytes: number}[],
 * shares: {grant: string, code: string, label: string, peer: string, bytes: number, expires_ms: number}[],
 * received: {hash: string, sender: string, data: string, bytes: number} | null,
 * max_import_bytes: number, refresh_required: boolean, events: unknown[]}} MeshSnapshot
 */

/** @returns {MeshSnapshot} */
function emptyProtocols() {
  return {running: false, starting: false, paused: false, receiving: false, received_bytes: 0,
    error: '', status: null, groups: [], imports: [], shares: [], received: null,
    max_import_bytes: maxImportBytes, refresh_required: false, events: []};
}

const fingerprint = /^[a-f0-9]{64}$/;
const finiteCount = value => Number.isSafeInteger(value) && value >= 0;
const shortText = (value, bytes = 160) => typeof value === 'string' && encoder.encode(value).length <= bytes;
const bytes32 = value => Array.isArray(value) && value.length === 32
  && value.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255);

export function validProtocols(value) {
  if (!value || ['running', 'starting', 'paused', 'receiving', 'refresh_required']
    .some(key => typeof value[key] !== 'boolean') || !finiteCount(value.received_bytes)
    || !shortText(value.error, 4096) || value.max_import_bytes !== maxImportBytes
    || !Array.isArray(value.events) || value.events.length > 16) return false;
  if (!Array.isArray(value.groups) || value.groups.length > 32 || value.groups.some(group =>
    !fingerprint.test(group.topic) || group.code !== 'BFG1-' + group.topic || !shortText(group.label)
    || !Array.isArray(group.peers) || group.peers.length > 64 || group.peers.some(peer => !fingerprint.test(peer)))) return false;
  if (!Array.isArray(value.imports) || value.imports.length > 128 || value.imports.some(item =>
    !fingerprint.test(item.hash) || !shortText(item.label) || !finiteCount(item.bytes) || item.bytes > maxImportBytes)) return false;
  if (!Array.isArray(value.shares) || value.shares.length > 1024 || value.shares.some(share =>
    !fingerprint.test(share.grant) || !fingerprint.test(share.peer) || !shortText(share.label)
    || !shortText(share.code, maxBlobCode) || !share.code.startsWith('BFB1-')
    || !finiteCount(share.bytes) || share.bytes > 4 * 1024 * 1024 || !finiteCount(share.expires_ms))) return false;
  const status = value.status;
  if (status && (!Array.isArray(status.peers) || status.peers.length > 64
    || status.peers.some(peer => !bytes32(peer?.route?.peer?.endpoint_id)
      || !['idle', 'connecting', 'connected', 'retrying'].includes(peer.phase)
      || (peer.last_error != null && !shortText(peer.last_error, 4096)))
    || !['owned_blobs', 'owned_bytes', 'cache_blobs', 'cache_reserved_bytes', 'max_blob_bytes'].every(key => finiteCount(status[key]))
    || status.max_blob_bytes > 4 * 1024 * 1024)) return false;
  const received = value.received;
  return !received || (fingerprint.test(received.hash) && fingerprint.test(received.sender)
    && finiteCount(received.bytes) && received.bytes <= 4 * 1024 * 1024
    && typeof received.data === 'string' && received.data.length === Math.ceil(received.bytes / 3) * 4
    && /^[A-Za-z0-9+/]*={0,2}$/.test(received.data));
}

const commandFields = {
  refresh: [], networkChanged: [], pause: [], resume: [],
  groupCreate: ['label', 'peers'], groupJoin: ['label', 'code', 'peers'], groupLeave: ['topic'],
  notify: ['topic', 'change'], import: ['label', 'data'], share: ['hash', 'peer'],
  receive: ['code'], revoke: ['grant'], clearReceived: [], cancelReceive: [],
};

/** UTF-8 is explicit because some Vega Hermes runtimes omit TextEncoder/btoa. */
export function encodeTextImport(text) {
  const bytes = encoder.encode(String(text));
  if (!bytes.length || bytes.length > maxImportBytes) throw Error('Enter text from 1 to 32,768 UTF-8 bytes.');
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  let result = '';
  for (let index = 0; index < bytes.length; index += 3) {
    const a = bytes[index], b = bytes[index + 1], c = bytes[index + 2];
    result += alphabet[a >> 2] + alphabet[((a & 3) << 4) | ((b ?? 0) >> 4)]
      + (b === undefined ? '=' : alphabet[((b & 15) << 2) | ((c ?? 0) >> 6)])
      + (c === undefined ? '=' : alphabet[c & 63]);
  }
  return result;
}

/**
 * @typedef {{peers: string[], busy: boolean, ready: boolean, issuer: boolean,
 * claim: {phase: string, expires: number} | null,
 * invitation: {code: string, expires: number, png: string, appearance: string} | null,
 * receivedAudio?: {title: string} | null,
 * sharedAudio?: {id: string, title: string, code: string, expires: number, recipient: string}[],
 * audioOutput?: {id: string, title: string, url: string} | null,
 * protocols: MeshSnapshot,
 * savedBlob?: {hash: string, filename: string} | null,
 * message: string}} ConnectSnapshot
 */

/** @returns {ConnectSnapshot} */
function empty() {
  return {peers: [], busy: false, ready: false, issuer: false, claim: null, invitation: null,
    sharedAudio: [], protocols: emptyProtocols(), message: ''};
}

/** @param {{invoke: (operation: string, payload: string) => Promise<string>}} port */
export function createDeviceLinks(port) {
  const listeners = new Set();
  let active = false, task, closing, hiding;
  let needsClose = false;
  let generation = 0;
  let view = empty();

  /** @param {ConnectSnapshot} next */
  function publish(next) {
    view = next;
    for (const listener of listeners) listener(view);
  }

  function run(operation, text = '') {
    if (task) return task;
    const owner = generation;
    task = (async () => {
      try {
        const response = JSON.parse(await port.invoke(operation, text));
        if (response?.ok !== true || !response.value || typeof response.value.ready !== 'boolean') {
          throw Error(typeof response?.error === 'string' ? response.error : 'Standalone Connect could not finish.');
        }
        const output = response.value.audioOutput;
        if (output && (typeof output.id !== 'string' || !/^[a-f0-9]{64}$/.test(output.id)
            || typeof output.title !== 'string'
            || typeof output.url !== 'string'
            || !new RegExp('^http://127[.]0[.]0[.]1:[1-9][0-9]{0,4}/' + output.id + '/song[.][a-z0-9]{2,4}$').test(output.url))) {
          throw Error('The native shared audio route is invalid.');
        }
        const protocols = response.value.protocols ?? emptyProtocols();
        if (!validProtocols(protocols)) throw Error('The native mesh status is invalid.');
        if (active && owner === generation && operation !== 'close') publish({...response.value, protocols});
        return true;
      } catch (error) {
        const message = error instanceof Error && !(error instanceof SyntaxError)
          ? error.message : 'Standalone Connect could not finish.';
        if (active && owner === generation && operation !== 'close') {
          publish({...view, invitation: operation === 'retire' ? null : view.invitation, message});
        }
        return false;
      }
    })().finally(() => { task = undefined; });
    return task;
  }

  function closePrevious() {
    if (!closing) {
      closing = Promise.all([task, hiding]).then(() => run('close')).then(accepted => {
        needsClose = !accepted;
        return accepted;
      }).finally(() => { closing = undefined; });
    }
    return closing;
  }

  const request = (operation, text = '') => active && !closing && !needsClose ? run(operation, text) : undefined;
  async function audio(operation, text = '') {
    const owner = generation;
    await task;
    if (owner === generation) return request(operation, text);
  }
  async function activate(operation, theme) {
    active = true;
    const owner = ++generation;
    await closing;
    await hiding;
    if (needsClose && !await closePrevious()) {
      if (active && owner === generation) publish({...empty(), message: 'Could not close the previous device link. Retry Connect.'});
      return;
    }
    await task;
    if (active && owner === generation) await run(operation, theme === 'light' ? 'light' : 'dark');
  }
  function invalid(message) {
    if (active) publish({...view, message});
    return Promise.resolve(false);
  }
  function protocols(command) {
    if (!command || typeof command !== 'object' || Array.isArray(command)) return invalid('Invalid mesh operation.');
    const fields = commandFields[command.action];
    if (!fields || Object.keys(command).some(key => key !== 'action' && !fields.includes(key))) {
      return invalid('Invalid mesh operation.');
    }
    let text;
    try { text = JSON.stringify(command); } catch { return invalid('Invalid mesh operation.'); }
    if (encoder.encode(text).length > maxCommandBytes) return invalid('The mesh operation exceeds the input limit.');
    return audio('protocols', text);
  }
  return {
    /** @param {(value: ConnectSnapshot) => void} listener */
    subscribe(listener) { listeners.add(listener); listener(view); return () => { listeners.delete(listener); }; },
    snapshot: () => view,
    // App root owns start/stop; presentation owns open/hide. Hiding Connect
    // leaves the protected native owner and approved protocol listeners alive.
    start: theme => activate('start', theme),
    activate: theme => activate('open', theme),
    hide() {
      if (!active) return hiding;
      const owner = ++generation;
      publish(empty());
      hiding = Promise.resolve(task).then(() => {
        if (active && owner === generation) return run('hide');
      }).finally(() => { hiding = undefined; });
      return hiding;
    },
    deactivate() {
      if (!active) return closing;
      active = false;
      ++generation;
      publish(empty());
      needsClose = true;
      return closePrevious();
    },
    issue: (seconds) => {
      if (seconds === undefined) return request('issue');
      return codeWindows.some(window => window.seconds === seconds)
        ? request('issue', String(seconds))
        : invalid('Choose a supported connection code duration.');
    },
    cancel: () => request('retire'),
    refresh: () => request('snapshot'),
    receive: code => request('claim', code.trim()),
    resume: () => request('resume'),
    discardExpired: () => request('clearExpired'),
    forget: id => request('forget', id),
    previewAudio: code => audio('previewAudio', code.trim()),
    playAudio: () => audio('playAudio'),
    stopAudio: () => audio('stopAudio'),
    shareAudio: (peer, filename) => audio('shareAudio', peer + ':' + filename.trim()),
    revokeAudio: id => audio('revokeAudio', id),
    protocols,
    importText(label, text) {
      try { return protocols({action: 'import', label: label.trim(), data: encodeTextImport(text)}); }
      catch (error) { return invalid(error instanceof Error ? error.message : 'Invalid text import.'); }
    },
    importFile: (label, filename) => audio('importBlob', JSON.stringify({label: label.trim(), filename: filename.trim()})),
    saveBlob: hash => fingerprint.test(hash) ? audio('saveBlob', hash) : invalid('Choose a verified received blob.'),
  };
}
