'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');

const swift = fs.readFileSync(path.resolve(__dirname,
  '../../bluefin-apple/Sources/YouTubeVideo.swift'), 'utf8');
const start = swift.indexOf('let player,ready=false,retired=false;');
assert.notEqual(start, -1, 'The installed Apple player script must be present.');
const end = swift.indexOf('</script>', start);
assert.ok(end > start);
const template = swift.slice(start, end);
const interpolation = '\\' + '(admittedIDs)';
assert.equal(template.split(interpolation).length, 2,
  'Use the production admitted-video interpolation exactly once.');
const admitted = ['aqz-KE-bpKQ', 'YE7VzlLtp-4'];
const source = template.replace(interpolation, admitted.map(value => JSON.stringify(value)).join(','));
assert.ok(!source.includes('\\' + '('), 'No Swift interpolation may remain in the executable script.');

function player(initial = 'https://www.youtube.com/watch?v=' + admitted[0], options = {}) {
  let current = initial;
  let callbacks;
  let timer;
  const reports = [];
  const calls = { stop: 0, destroy: 0, pause: 0, clear: 0, constructed: 0 };
  const target = {
    getVideoUrl() {
      if (current instanceof Error) throw current;
      return current;
    },
    stopVideo() { calls.stop++; if (options.stopThrows) throw new Error('stop failed'); },
    destroy() { calls.destroy++; if (options.destroyThrows) throw new Error('destroy failed'); },
    pauseVideo() { calls.pause++; },
  };
  const window = { webkit: { messageHandlers: {
    bluefinYouTube: { postMessage(message) { reports.push({ kind: message.kind, code: message.code }); } },
  } } };
  const YT = { Player: function (_id, configuration) {
    calls.constructed++;
    callbacks = configuration.events;
    return target;
  } };
  vm.runInNewContext(source, {
    window, URL, YT,
    setTimeout(callback, delay) { assert.equal(delay, 15000); timer = callback; return 1; },
    clearTimeout(value) { assert.equal(value, 1); calls.clear++; },
  }, { filename: 'YouTubeVideo.swift embedded official-player script', timeout: 1000 });
  window.onYouTubeIframeAPIReady();
  return {
    calls, reports, window, set(value) { current = value; },
    ready() { callbacks.onReady({ target }); },
    state(data) { callbacks.onStateChange({ target, data }); },
    error(code) { callbacks.onError({ target, data: code }); },
    deadline() { timer(); },
  };
}

function retired(actual) {
  assert.equal(actual.calls.stop, 1);
  assert.equal(actual.calls.destroy, 1);
  assert.equal(actual.reports.filter(value => value.kind === 'selectionChanged').length, 1);
  const before = JSON.stringify(actual.reports);
  actual.state(1);
  actual.ready();
  actual.error(100);
  actual.deadline();
  actual.window.bluefinDispose();
  actual.window.onYouTubeIframeAPIReady();
  assert.equal(actual.calls.stop, 1, 'Late callbacks must not repeat retirement.');
  assert.equal(actual.calls.destroy, 1);
  assert.equal(actual.calls.constructed, 1);
  assert.equal(JSON.stringify(actual.reports), before);
}

test('Apple official player keeps only checked video and playlist identities playable', () => {
  const actual = player();
  actual.ready();
  for (const id of admitted) {
    for (const url of [
      'https://www.youtube.com/watch?v=' + id,
      'https://youtube.com/watch?v=' + id,
      'https://m.youtube.com/watch?v=' + id,
      'https://youtu.be/' + id,
      'https://www.youtube.com/embed/' + id,
      'https://www.youtube.com/shorts/' + id,
      'https://www.youtube.com/live/' + id,
      'https://www.youtube-nocookie.com/embed/' + id,
    ]) {
      actual.set(url);
      for (const state of [-1, 0, 1, 2, 3, 5]) actual.state(state);
    }
  }
  assert.equal(actual.calls.stop, 0);
  assert.equal(actual.calls.destroy, 0);
  assert.deepEqual(actual.reports, [{ kind: 'ready', code: 0 }]);
});

test('Apple official player retires a different provider selection in every state', () => {
  for (const event of ['ready', -1, 0, 1, 2, 3, 5]) {
    const actual = player('https://www.youtube.com/watch?v=M7lc1UVf-VE');
    if (event === 'ready') actual.ready();
    else actual.state(event);
    retired(actual);
  }
});

test('Apple official player fails closed when a playing identity is unknown or malformed', () => {
  for (const value of [
    null, undefined, '', new Error('provider identity unavailable'), 'not a URL',
    'http://www.youtube.com/watch?v=' + admitted[0],
    'https://example.org/watch?v=' + admitted[0],
    'https://www.youtube.com.evil.example/watch?v=' + admitted[0],
    'https://user@www.youtube.com/watch?v=' + admitted[0],
    'https://www.youtube.com:444/watch?v=' + admitted[0],
    'https://www.youtube.com/watch?v=' + admitted[0] + '&v=' + admitted[0],
    'https://www.youtube.com/watch?v=short',
    'https://www.youtube.com/embed/' + admitted[0] + '/extra',
    'https://www.youtube.com/playlist?list=PLfixture',
    'x'.repeat(2049),
  ]) {
    const actual = player();
    actual.set(value);
    actual.state(1);
    retired(actual);
  }
});

test('Apple official player tolerates unavailable identity before actual playback', () => {
  const actual = player(null);
  actual.ready();
  for (const state of [-1, 0, 2, 3, 5]) actual.state(state);
  assert.equal(actual.calls.stop, 0);
  assert.equal(actual.calls.destroy, 0);
  actual.set('https://www.youtube.com/watch?v=' + admitted[1]);
  actual.state(1);
  assert.equal(actual.calls.stop, 0);
  assert.deepEqual(actual.reports, [{ kind: 'ready', code: 0 }]);
  actual.set(null);
  actual.state(1);
  retired(actual);
});

test('Apple official player destroys an unverified playing selection even if stopping throws', () => {
  const actual = player(null, { stopThrows: true });
  actual.state(1);
  retired(actual);
});

test('Apple official player retires once even if provider destruction throws', () => {
  const actual = player(null, { destroyThrows: true });
  actual.state(1);
  retired(actual);
});

test('Apple official player explicit disposal cannot recreate or report a retired selection', () => {
  const actual = player();
  actual.ready();
  actual.window.bluefinPause();
  assert.equal(actual.calls.pause, 1);
  actual.window.bluefinDispose();
  const before = JSON.stringify(actual.reports);
  actual.set(null);
  actual.state(1);
  actual.ready();
  actual.error(153);
  actual.deadline();
  actual.window.onYouTubeIframeAPIReady();
  assert.equal(actual.calls.stop, 1);
  assert.equal(actual.calls.destroy, 1);
  assert.equal(actual.calls.constructed, 1);
  assert.equal(JSON.stringify(actual.reports), before);
});
