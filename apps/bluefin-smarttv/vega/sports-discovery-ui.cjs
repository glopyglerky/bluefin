// Vega navigation and focus state around the common Sports discovery model.
'use strict';
if (typeof globalThis.TextEncoder !== 'function') globalThis.TextEncoder = require('./utf8.cjs');
const model = require('../../bluefin-universal/sports-discovery.js');

const root = {operation: 'publicSportsDirectory'};
function followTarget(competitionId, entrant) {
  return model.followTarget({competitionId, participantKind: entrant?.kind, participantId: entrant?.id});
}

function legacyTarget(league, id) {
  const target = typeof id === 'string' && model.legacyFollowTarget('espn:' + league + ':' + id);
  if (!target) throw Error('Choose an exact team to follow.');
  return target;
}

function followPreferences(prefs) {
  if (!Array.isArray(prefs.following) || prefs.following.length > 256 || !Array.isArray(prefs.followingTargets)) {
    throw Error('Invalid Sports follows.');
  }
  const teams = prefs.following.map(value => {
    const parts = typeof value === 'string' ? value.split(':') : [];
    if (parts.length !== 4 || parts[0] !== 'espn' || parts[2] !== 'team') throw Error('Invalid Sports follow.');
    return model.legacyFollowKey(legacyTarget(parts[1], parts[3]));
  });
  const shared = {teams: [...new Set(teams)], followTargets: model.validateFollowTargets(prefs.followingTargets)};
  if (model.followedTargets(shared).length > 256) throw Error('Choose at most 256 followed participants.');
  return shared;
}

function followedTargets(prefs) {
  return model.followedTargets(followPreferences(prefs));
}

function follows(prefs, target) {
  return model.followed(followPreferences(prefs), target);
}

function toggleFollow(prefs, target, enabled) {
  const shared = followPreferences(prefs);
  const selected = enabled ?? !model.followed(shared, target);
  const next = model.editFollow(shared, target, selected);
  prefs.following = next.teams.map(key => {
    const [provider, league, id] = key.split(':');
    return [provider, league, 'team', id].join(':');
  });
  prefs.followingTargets = next.followTargets;
}

function shouldPoll(window, today = new Date().toISOString().slice(0, 10)) {
  const selected = window?.request;
  const latest = window?.latest;
  return !!selected?.date && (selected.date === today
    || latest?.event?.status?.state === 'in' || latest?.contest?.status?.state === 'in'
    || latest?.events?.some(event => event.status.state === 'in') === true);
}

function neighbouringPages(window, start) {
  const starts = [...window.starts.keys()].sort((left, right) => left - right);
  const index = starts.indexOf(start);
  const next = starts[index + 1];
  return {
    previous: index > 0 ? starts[index - 1] : undefined,
    next: next !== undefined && (!window.known || next < window.total) ? next : undefined,
  };
}

function currentSummary(window) {
  const contest = window.latest?.contest;
  const detail = window.detail?.contest;
  if (!contest || !detail || window.stale || window.detailStale || window.detailError
      || contest.status.state !== detail.status.state) return null;
  return detail;
}

// Retained summaries remain visible while loading, but they cannot drive fresh
// field animations or current possession once the base changes or a read fails.
function liveReport(window) {
  const contest = window.latest?.contest;
  if (!contest || contest.status.state !== 'in' || window.stale) return null;
  const detail = currentSummary(window);
  const state = contest.state;
  const report = detail?.reportedState;
  const football = detail?.football;
  return {
    possessionId: report?.possessionTeamId ?? state.possessionParticipantId,
    down: football?.downAndDistance ?? state.downAndDistance,
    yards: football?.yardsToEndzone ?? state.yardsToEndzone,
    firstDown: football?.firstDown?.yardsToEndzone,
    baseball: report?.baseball ?? state,
    latestPlay: detail?.latestPlay,
  };
}

function openEventLink(window, offer) {
  const input = window.request;
  const envelope = window.latest;
  if (!envelope?.event || !input.eventId || input.eventId !== envelope.event.id) return null;
  const link = model.eventLink(envelope.event.sourceUrl, input.competitionId, input.eventId);
  if (!link || !offer) return link;
  return envelope.coverage?.offers.some(row => row.id === offer.id
    && row.broadcaster === offer.broadcaster && row.medium === offer.medium
    && row.playback === 'sourceOnly' && row.sourceUrl === link && row.sourceUrl === offer.sourceUrl) ? link : null;
}

function createNavigation({read, current, changed}) {
  let active, ordinal = 0, closed = false, suspended = false;
  const backstack = [];
  const names = new Map();
  const notify = () => { if (!closed && current()) changed(); };
  const owns = screen => !!screen && !closed && current() && !suspended && active === screen;

  function remember(input, contest) {
    if (!contest) return;
    function add(kind, id, name) {
      if (!id || !name) return;
      const key = model.followKey(followTarget(input.competitionId, {kind, id}));
      names.delete(key);
      names.set(key, name);
      if (names.size > 256) names.delete(names.keys().next().value);
    }
    for (const entrant of contest.participants) {
      add(entrant.kind, entrant.id, entrant.name);
      for (const member of entrant.members ?? []) add('athlete', member.id, member.name);
    }
  }

  function make(input, title) {
    const screen = {id: ++ordinal, visit: 0, start: 0, shown: 0, focus: '', scrollY: 0, title, window: null};
    if (!input) return screen;
    let pages, contest;
    screen.window = model.create(input, {read, current: () => owns(screen), changed: window => {
      if (pages !== window.pages) {
        if (pages) screen.start = window.pages.has(screen.shown) ? screen.shown : 0;
        pages = window.pages;
      }
      if ((window.pages.has(screen.start) || window.known && !window.total && !window.refreshPending)
          && screen.shown !== screen.start) {
        screen.shown = screen.start;
        screen.focus = '';
        screen.scrollY = 0;
      }
      if (contest !== window.latest?.contest) {
        contest = window.latest?.contest;
        remember(input, contest);
      }
      notify();
    }});
    return screen;
  }

  function load(screen, start, retry = false) {
    if (!owns(screen) || !screen.window) return;
    const window = screen.window;
    if (!window.starts.has(start) || window.pending.size || window.refreshPending) return;
    screen.start = start;
    if (window.pages.has(start)) {
      if (screen.shown !== start) {
        screen.shown = start;
        screen.focus = '';
        screen.scrollY = 0;
      }
      window.ensure(start, start + window.counts.get(start));
    }
    if (!retry && (window.errors.has(start) || window.pages.has(start) || window.known && !window.total)) {
      notify();
      return;
    }
    window.desired = [start, start + model.PAGE];
    return window.requestPage(start).then(() => {
      if (owns(screen) && screen.start === start && window.pages.has(start)) {
        window.ensure(start, start + window.counts.get(start));
      }
    });
  }

  function activate(screen) {
    active = screen;
    screen.visit++;
    screen.window?.resume();
    notify();
    return load(screen, screen.start);
  }

  function descend(screen) {
    if (active.window) {
      active.window.pause();
      for (const start of active.window.pages.keys()) {
        if (start !== active.shown) active.window.pages.delete(start);
      }
    }
    backstack.push(active);
    return activate(screen);
  }

  function open(row) {
    if (!owns(active) || !active.window?.pages.get(active.shown)?.includes(row)) return;
    const input = model.selection(active.window.request, row);
    if (!input) return;
    return descend(make(input, row.name ? active.window.name(row) : 'Contest'));
  }

  function canOpenFollowing() {
    return owns(active) && !active.followingDate && !backstack.some(screen => screen.followingDate);
  }

  function following(today = new Date().toISOString().slice(0, 10)) {
    if (!canOpenFollowing()) return;
    const screen = make(null, 'Following');
    screen.followingDate = model.day(active.window.request.date ?? today);
    return descend(screen);
  }

  function openFollow(value) {
    if (!owns(active) || !active.followingDate) return;
    const target = model.followTarget(value);
    const input = model.request({operation: 'publicSportsCompetition', competitionId: target.competitionId,
      date: active.followingDate});
    return descend(make(input, target.competitionId));
  }

  function back() {
    if (closed || !backstack.length) return false;
    active.window?.stop();
    activate(backstack.pop());
    return true;
  }

  function date(value) {
    if (!owns(active) || active.window?.request.operation !== 'publicSportsCompetition') return;
    const input = model.request({...active.window.request, date: value});
    if (input.date === active.window.request.date) return;
    const screen = make(input, active.title);
    active.window.stop();
    return activate(screen);
  }

  function page(start) {
    if (Number.isInteger(start)) return load(active, start);
  }

  function retry() {
    return active?.window?.refreshPending ? refresh({continuation: true}) : load(active, active?.start, true);
  }

  function prefetch() {
    const screen = active;
    if (!owns(screen) || screen.shown !== screen.start || !screen.window?.pages.has(screen.start)) return;
    const window = screen.window;
    const {next} = neighbouringPages(window, screen.start);
    if (next !== undefined && !window.pending.size && !window.errors.has(next) && !window.pages.has(next)) {
      return window.requestPage(next);
    }
  }

  async function refresh({reset = false, continuation = false} = {}) {
    const screen = active;
    const window = screen?.window;
    if (!owns(screen) || !window || window.refreshing || window.pending.size) return;
    if (window.refreshPending && !continuation) return;
    const visible = screen.shown;
    const list = window.request.operation !== 'publicSportsContest';
    if (continuation) await window.retryRefresh();
    else if (reset || window.known && (!window.total || list && visible === 0 && screen.start === visible)) {
      await window.refresh();
    } else if (window.pages.has(visible)) await window.requestPage(visible);
    else return load(screen, screen.start);
    if (!owns(screen) || window.refreshPending || window.errors.has(screen.shown)) return;
    if (window.pages.has(screen.shown)) window.ensure(screen.shown, screen.shown + model.PAGE);
    if (!list) await window.loadDetail();
  }

  return {
    start: () => { if (!active && !closed) return activate(make(root, 'All sports')); },
    get screen() { return active; },
    get canGoBack() { return backstack.length > 0; },
    get current() { return owns(active); },
    get canOpenFollowing() { return canOpenFollowing(); },
    open, back, date, page, retry, prefetch, refresh, following, openFollow,
    participantName: target => names.get(model.followKey(target)),
    detail: () => active?.window?.loadDetail(),
    pause() {
      suspended = true;
      active?.window?.pause();
    },
    resume() {
      if (closed) return;
      suspended = false;
      active?.window?.resume();
      return refresh({continuation: !!active?.window?.refreshPending});
    },
    stop() {
      closed = true;
      active?.window?.stop();
      for (const screen of backstack) screen.window?.stop();
      backstack.length = 0;
      names.clear();
    },
  };
}

module.exports = {model, followTarget, legacyTarget, followedTargets, follows, toggleFollow,
  neighbouringPages, currentSummary, liveReport, openEventLink, shouldPoll, createNavigation};
