'use strict';

const assert = require('node:assert/strict');
const test = require('node:test');
const F = require('../../bluefin-universal/tests/helpers/sports-discovery-fixtures.cjs');
const Vega = require('./sports-discovery-ui.cjs');
const UTF8Encoder = require('./utf8.cjs');

const sportRow = id => ({id:'espn:' + id, providerId:'espn', sport:id, name:id,
  sourceUrl:'https://sports.core.api.espn.com/v2/sports/' + id, dataAuthorization:'operatorEvidenceRequired'});
const setup = read => Vega.createNavigation({read, current:() => true, changed:() => {}});

test('pages use exact continuations, keep the visible page on failure, and recover old focus', async () => {
  const seen = [];
  let fail = true;
  const route = setup(async input => {
    const start = input.cursor ? Number(input.cursor.slice(1)) : 0;
    seen.push(start);
    if (fail && start === 20) throw Error('Provider busy');
    if (input.sport) return F.directory(input, []);
    return F.directory(input, F.sports(start), 120, start + 20 < 120 ? 'p' + (start + 20) : null, 1 + start / 20);
  });
  await route.start();
  const first = route.screen;
  await route.page(20);
  assert.equal(first.shown, 0);
  assert.equal(first.start, 20);
  assert.equal(first.window.errors.get(20), 'Provider busy');
  fail = false;
  await route.retry();
  assert.deepEqual(seen, [0,20,20]);
  assert.equal(first.shown, 20);
  for (let start = 40; start <= 100; start += 20) await route.page(start);
  assert.equal(first.window.pages.size, 4);
  assert.equal(first.window.at(0), undefined);
  first.focus = 'row-espn:sport-102';
  first.scrollY = 931;
  await route.open(first.window.at(102));
  assert.deepEqual([...first.window.pages.keys()], [100]);
  assert.equal(route.canGoBack, true);
  assert.equal(route.back(), true);
  await first.window.requestPage(100);
  assert.equal(first.window.at(102).id, 'espn:sport-102');
  assert.equal(first.focus, 'row-espn:sport-102');
  assert.equal(first.scrollY, 931);
  assert.equal(first.shown, 100);
  route.stop();
});

test('directory to date to tournament retains exact contestant identities beyond page one', async () => {
  const competitionId = 'espn:golf:pga', selectionCalls = [];
  const event = F.event('invitational-1', 'tournament', {sourceUrl:null, contestCount:2, participantCount:40});
  const golfers = start => Array.from({length:20}, (_, n) => F.person('golfer-' + (start + n)));
  const contest = F.game('round-1','leaderboard',golfers(0),{participantCount:40});
  const route = setup(async input => {
    selectionCalls.push(input);
    if (input.operation === 'publicSportsDirectory') {
      return input.sport ? F.directory(input, [F.competition(competitionId)]) : F.directory(input, [sportRow('golf')]);
    }
    if (input.operation === 'publicSportsCompetition') return {...F.base(input), events:[event], total:1, nextCursor:null};
    if (input.operation === 'publicSportsEventContests') {
      return {...F.base(input), event, coverage:F.coverage(input,event), contests:[
        {...contest, participants:contest.participants.slice(0,2)},
        {...contest, id:'round-2', participants:contest.participants.slice(0,2)},
      ], total:2, nextCursor:null};
    }
    return {...F.contestPage(input,{...contest, participants:golfers(input.cursor ? 20 : 0)},event),
      nextCursor:input.cursor ? null : 'field-page-two'};
  });
  await route.start();
  for (let steps = 0; steps < 2; steps++) await route.open(route.screen.window.at(0));
  await route.date(F.DATE);
  await route.open(route.screen.window.at(0));
  await route.open(route.screen.window.at(0));
  await route.page(20);
  assert.equal(route.screen.window.at(39).id, 'golfer-39');
  assert.equal(route.screen.window.at(39).order, undefined);
  assert.deepEqual(selectionCalls.filter(request => request.operation === 'publicSportsContest'), [
    {operation:'publicSportsContest',competitionId,date:F.DATE,eventId:'invitational-1',contestId:'round-1'},
    {operation:'publicSportsContest',competitionId,date:F.DATE,eventId:'invitational-1',contestId:'round-1',cursor:'field-page-two'},
  ]);
  route.stop();
});

test('backgrounding aborts the owned request and a late response cannot update a reactivated view', async () => {
  const seen = [];
  const route = setup((input, signal) => new Promise(resolve => seen.push({input, signal, resolve})));
  const pending = route.start();
  await Promise.resolve();
  route.pause();
  assert.equal(seen[0].signal.aborted, true);
  const resumed = route.resume();
  await Promise.resolve();
  seen[0].resolve(F.directory(seen[0].input, [sportRow('old')]));
  await pending;
  assert.equal(route.screen.window.at(0), undefined);
  seen[1].resolve(F.directory(seen[1].input, [sportRow('current')]));
  await resumed;
  assert.equal(route.screen.window.at(0).id, 'espn:current');
  route.stop();
});

test('older detail remains available on summary failure while live state follows the current phase', () => {
  const input = F.selection;
  const summary = F.summary(input);
  summary.contest.football = {possessionTeamId:'1', yardsToEndzone:56, downAndDistance:'2nd & 4',
    firstDown:{yardsToGain:4,yardsToEndzone:52}};
  const base = F.contestPage(input);
  base.contest.state = {possessionParticipantId:'1', yardsToEndzone:56};
  const window = {latest:base, detail:summary, stale:false, detailStale:false, detailError:''};
  assert.equal(Vega.liveReport(window).firstDown, 52);
  window.detailError = 'Summary unavailable';
  assert.equal(Vega.liveReport(window).firstDown, undefined);
  assert.equal(window.detail.contest.plays[0].id, '9001');
  base.contest.status.state = 'post';
  assert.equal(Vega.liveReport(window), null);
});

test('coverage opens only the exact selected event and exact retained source-only listing', () => {
  const input = F.selection;
  const value = F.contestPage(input);
  const offer = {id:'offer-1', broadcaster:'Local radio', medium:'radio', sourceUrl:value.event.sourceUrl, playback:'sourceOnly'};
  value.coverage.offers = [offer];
  const window = {request:input, latest:value};
  assert.equal(Vega.openEventLink(window, offer), value.event.sourceUrl);
  assert.equal(Vega.openEventLink(window, {...offer, medium:'television'}), null);
  assert.equal(Vega.openEventLink(window, {...offer, sourceUrl:'https://www.espn.com/nfl/game/_/gameId/402'}), null);
  assert.equal(Vega.openEventLink({...window, request:{...input,eventId:'402'}}, offer), null);
});

test('UTF-8 fallback measures accented, supplementary and malformed input like the native encoder', () => {
  const expected = new TextEncoder();
  const actual = new UTF8Encoder();
  const text = 'é 東京 🏁 \ud800';
  assert.deepEqual(actual.encode(text), expected.encode(text));
  const left = new Uint8Array(8), right = new Uint8Array(8);
  assert.deepEqual(actual.encodeInto(text,left), expected.encodeInto(text,right));
  assert.deepEqual(left,right);
});


test('explicit refresh recovers changed leaderboard order while background refresh preserves the visible selection', async () => {
  const competitionId = 'espn:golf:pga';
  const event = F.event('event-1', 'tournament', {sourceUrl:null, contestCount:1});
  const participants = [F.person('golfer-1'), F.person('golfer-2')];
  let reordered = false;
  const route = setup(async input => {
    if (input.operation === 'publicSportsDirectory') {
      return F.directory(input, input.sport ? [F.competition(competitionId)] : [sportRow('golf')]);
    }
    if (input.operation === 'publicSportsCompetition') {
      return {...F.base(input), events:[event], total:1, nextCursor:null};
    }
    const contest = F.game('round-1', 'leaderboard', reordered ? [...participants].reverse() : participants);
    if (input.operation === 'publicSportsEventContests') {
      return {...F.base(input), event, coverage:F.coverage(input,event), contests:[contest], total:1, nextCursor:null};
    }
    return F.contestPage(input, contest, event);
  });
  await route.start();
  for (let step = 0; step < 4; step++) await route.open(route.screen.window.at(0));
  const selected = route.screen;
  reordered = true;
  await route.refresh();
  assert.strictEqual(route.screen, selected);
  assert.equal(route.screen.window.at(0).id, 'golfer-1');
  assert.match(route.screen.window.errors.get(0), /results changed/);
  await route.refresh({reset:true});
  assert.strictEqual(route.screen, selected);
  assert.deepEqual(route.screen.window.request, selected.window.request);
  assert.equal(route.screen.window.at(0).id, 'golfer-2');
  assert.equal(route.screen.window.errors.size, 0);
  assert.equal(route.canGoBack, true);
  route.stop();
});

test('refresh retains accepted rows across five empty continuations, a failure, and an aborted retry', async () => {
  const seen = [];
  let stage = 'initial', inFlight;
  const route = setup(async (input, signal) => {
    if (stage === 'initial') return F.directory(input, [sportRow('original')]);
    const at = input.cursor ? Number(input.cursor.slice(1)) : 0;
    seen.push(at);
    if (at < 5) return F.directory(input, [], 1, 'r' + (at + 1), at + 1);
    if (stage === 'failure') throw Error('Provider busy');
    if (stage === 'pending') return new Promise(resolve => {inFlight = {input, resolve, signal};});
    return F.directory(input, [sportRow('replacement')], 1, null, at + 1);
  });
  await route.start();
  const screen = route.screen;
  screen.focus = 'row-espn:original';
  screen.scrollY = 940;
  const accepted = screen.window.pages;
  stage = 'sparse';
  await route.refresh({reset:true});
  assert.strictEqual(screen.window.pages, accepted);
  assert.equal(screen.window.refreshPending, true);
  assert.deepEqual(seen, [0,1,2,3,4]);
  stage = 'failure';
  await route.retry();
  assert.equal(screen.window.refreshError, 'Provider busy');
  assert.strictEqual(screen.window.pages, accepted);
  assert.equal(screen.scrollY, 940);
  stage = 'pending';
  const pending = route.retry();
  await Promise.resolve();
  route.pause();
  assert.equal(inFlight.signal.aborted, true);
  inFlight.resolve(F.directory(inFlight.input, [sportRow('late')], 1, null, 6));
  await pending;
  assert.strictEqual(screen.window.pages, accepted);
  stage = 'ready';
  await route.resume();
  assert.deepEqual(seen, [0,1,2,3,4,5,5,5]);
  assert.equal(screen.window.refreshPending, false);
  assert.equal(screen.window.at(0).id, 'espn:replacement');
  route.stop();
});

test('foreground reloads accepted competition lists including terminal empty schedules', async () => {
  const competitionId = 'espn:golf:pga';
  let events = [], reads = 0;
  const route = setup(async input => {
    if (input.operation === 'publicSportsDirectory') {
      return F.directory(input, input.sport ? [F.competition(competitionId)] : [sportRow('golf')]);
    }
    reads++;
    return {...F.base(input), events, total:events.length, nextCursor:null};
  });
  await route.start();
  await route.open(route.screen.window.at(0));
  await route.open(route.screen.window.at(0));
  await route.date(F.DATE);
  const screen = route.screen;
  assert.equal(screen.window.known, true);
  assert.equal(Vega.shouldPoll(screen.window, F.DATE), true);
  assert.equal(Vega.shouldPoll(screen.window, '2026-12-01'), false);
  const before = reads;
  route.pause();
  events = [F.event('golf-event', 'tournament', {sourceUrl:null})];
  await route.resume();
  assert.strictEqual(route.screen, screen);
  assert.equal(reads, before + 1);
  assert.equal(screen.window.at(0).id, 'golf-event');
  assert.equal(Vega.shouldPoll(screen.window, '2026-12-01'), true);
  assert.equal(Vega.shouldPoll({request:{operation:'publicSportsDirectory'}}, F.DATE), false);
  route.stop();
});

test('Following uses the selected date and exact competition, keeps verified names, and restores Back context', async () => {
  const competitionId = 'espn:golf:pga';
  const event = F.event('golf-event', 'tournament', {sourceUrl:null});
  const roster = F.person('roster-2', 'roster', {members:[{id:'golfer-3',name:'Verified golfer'},{id:null,name:'Unnamed identity'}]});
  const contest = F.game('round-2', 'leaderboard', [roster]);
  const seen = [];
  const route = setup(async input => {
    seen.push(input);
    if (input.operation === 'publicSportsDirectory') {
      return F.directory(input, input.sport ? [F.competition(competitionId)] : [sportRow('golf')]);
    }
    if (input.operation === 'publicSportsCompetition') return {...F.base(input), events:[event], total:1, nextCursor:null};
    if (input.operation === 'publicSportsEventContests') return {...F.base(input), event,
      coverage:F.coverage(input,event), contests:[contest], total:1, nextCursor:null};
    return F.contestPage(input, contest, event);
  });
  await route.start();
  for (let step = 0; step < 4; step++) await route.open(route.screen.window.at(0));
  const original = route.screen;
  original.focus = 'row-roster-2';
  original.scrollY = 723;
  const target = Vega.followTarget(competitionId, {kind:'athlete',id:'golfer-3'});
  assert.equal(route.participantName(target), 'Verified golfer');
  await route.following('2026-12-31');
  const manager = route.screen;
  assert.equal(manager.followingDate, original.window.request.date);
  assert.equal(route.canOpenFollowing, false);
  manager.focus = 'followed-' + Vega.model.followKey(target);
  manager.scrollY = 535;
  await route.openFollow(target);
  assert.deepEqual(seen.at(-1), {operation:'publicSportsCompetition',competitionId,date:manager.followingDate});
  assert.equal(route.canOpenFollowing, false);
  assert.equal(route.back(), true);
  assert.strictEqual(route.screen, manager);
  assert.equal(route.screen.scrollY, 535);
  assert.equal(route.screen.focus, 'followed-' + Vega.model.followKey(target));
  assert.equal(route.back(), true);
  assert.strictEqual(route.screen, original);
  assert.equal(route.screen.scrollY, 723);
  assert.equal(route.screen.focus, 'row-roster-2');
  route.stop();
});
