// SPDX-License-Identifier: GPL-3.0-only
// Vega presents the native owner's public snapshot. Identity, persistence and
// every claim transition stay on the Rust side of the device boundary.
export const maxDeviceCode = 2048;
export const maxAudioCode = 8192;

/**
 * @typedef {{peers: string[], busy: boolean, ready: boolean, issuer: boolean,
 * claim: {phase: string, expires: number} | null,
 * invitation: {code: string, expires: number, png: string, appearance: string} | null,
 * receivedAudio?: {title: string} | null,
 * sharedAudio?: {id: string, title: string, code: string, expires: number} | null,
 * audioOutput?: {id: string, title: string, url: string} | null,
 * message: string}} ConnectSnapshot
 */

/** @returns {ConnectSnapshot} */
function empty() {
  return {peers: [], busy: false, ready: false, issuer: false, claim: null, invitation: null, message: ''};
}

/** @param {{invoke: (operation: string, payload: string) => Promise<string>}} port */
export function createDeviceLinks(port) {
  const listeners = new Set();
  let active = false, task, closing;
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
        if (active && owner === generation && operation !== 'close') publish(response.value);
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
      closing = Promise.resolve(task).then(() => run('close')).then(accepted => {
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
  return {
    /** @param {(value: ConnectSnapshot) => void} listener */
    subscribe(listener) { listeners.add(listener); listener(view); return () => { listeners.delete(listener); }; },
    snapshot: () => view,
    async activate(theme) {
      active = true;
      const owner = ++generation;
      await closing;
      if (needsClose && !await closePrevious()) {
        if (active && owner === generation) publish({...empty(), message: 'Could not close the previous device link. Retry Connect.'});
        return;
      }
      await task;
      if (active && owner === generation) await run('open', theme === 'light' ? 'light' : 'dark');
    },
    deactivate() {
      if (!active) return closing;
      active = false;
      ++generation;
      publish(empty());
      needsClose = true;
      return closePrevious();
    },
    issue: () => request('issue'),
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
  };
}
