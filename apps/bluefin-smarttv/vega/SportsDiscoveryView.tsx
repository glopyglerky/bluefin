import React, {useEffect, useRef, useState} from 'react';
import {
  AccessibilityInfo, Animated, AppState, Pressable, ScrollView,
  Text, TextInput, View,
} from 'react-native';
import discovery from './sports-discovery-ui.cjs';

type Palette = {background:string; panel:string; hover:string; text:string; muted:string; accent:string; line:string};
type Props = {
  client: any;
  palette: Palette;
  backAction: React.RefObject<(() => boolean) | null>;
  onOpenSource: (url:string, current:()=>boolean)=>Promise<void>;
  onConnectedSports?: ()=>Promise<void>;
};
type SummaryTab = 'Field' | 'Details' | 'Coverage';

const compact = (...values: unknown[]) => values.filter(value => value != null && value !== '').join(' · ');
const period = (value?: number | null) => value == null ? null : 'Period ' + value;
const available = (value?: string | null) => value ?? 'Not reported';
const timeLabel = (value:string) => new Date(value).toLocaleString();

function FootballField({yards, firstDown, reduceMotion, palette}:{
  yards:number; firstDown?:number; reduceMotion:boolean; palette:Palette;
}) {
  const position = useRef(new Animated.Value(100 - yards)).current;
  useEffect(() => {
    if (reduceMotion) {position.setValue(100 - yards); return;}
    const motion = Animated.timing(position, {toValue:100 - yards, duration:280, useNativeDriver:false});
    motion.start();
    return () => motion.stop();
  }, [position, yards, reduceMotion]);
  const left = position.interpolate({inputRange:[0, 100], outputRange:['0%', '100%']});
  const accessibilityLabel = compact(yards + ' yards to the end zone',
    firstDown == null ? null : 'First down marker is ' + firstDown + ' yards from the end zone');
  return <View accessible accessibilityLabel={accessibilityLabel} style={{marginVertical:12, paddingHorizontal:10}}>
    <View style={{height:32, borderWidth:2, borderColor:palette.line, flexDirection:'row'}}>
      {Array.from({length:10}, (_, index) => <View key={index}
        style={{flex:1, borderRightWidth:index < 9 ? 1 : 0, borderColor:palette.line}} />)}
      {firstDown != null && <View style={{position:'absolute', left:`${100 - firstDown}%`,
        width:3, height:28, backgroundColor:palette.text}} />}
      <Animated.View style={{position:'absolute', left, top:5, width:18, height:16,
        borderWidth:2, borderColor:palette.text, borderRadius:10, backgroundColor:palette.accent,
        transform:[{translateX:-9}]}} />
    </View>
    <Text style={{color:palette.muted, fontSize:18}}>{accessibilityLabel}</Text>
  </View>;
}

export function SportsDiscoveryView({client, palette, backAction, onOpenSource, onConnectedSports}:Props) {
  const [, render] = useState(0);
  const [tab, setTab] = useState<SummaryTab>('Field');
  const [problem, setProblem] = useState('');
  const [dateDraft, setDateDraft] = useState('');
  const [chosen, setChosen] = useState<any>(null);
  const chosenRow = useRef<{screen:any; visit:number; page:number; key:string; offset:number} | null>(null);
  const [returnToRow, restoreRow] = useState<typeof chosenRow.current>(null);
  const [detailStart, setDetailStart] = useState(0);
  const [driveId, setDriveId] = useState<string | null>(null);
  const [scoringOnly, setScoringOnly] = useState(false);
  const [reduceMotion, setReduceMotion] = useState(true);
  const [focused, setFocused] = useState('');
  const active = useRef(false);
  const view = useRef<ScrollView>(null);
  const controls = useRef(new Map<string, View>());
  const restoredPage = useRef<string | null>(null);
  const nav = useRef<ReturnType<typeof discovery.createNavigation> | null>(null);
  useEffect(() => {
    let mounted = true;
    active.current = AppState.currentState === 'active';
    const navigation = discovery.createNavigation({
      read:(request:any, signal:AbortSignal) => client.sportDiscovery(request, signal),
      current:() => mounted && active.current && AppState.currentState === 'active',
      changed:() => render(value => value + 1),
    });
    nav.current = navigation;
    if (active.current) void navigation.start();
    const appState = AppState.addEventListener('change', state => {
      active.current = state === 'active';
      if (active.current) {
        if (navigation.screen) void navigation.resume();
        else void navigation.start();
      } else navigation.pause();
    });
    const back = () => {
      if (chosenRow.current) {
        closeParticipant();
        return true;
      }
      return navigation.canGoBack && navigation.back();
    };
    backAction.current = back;
    const unsub = client.subscribe(() => {if (mounted) render(value => value + 1);});
    const motion = AccessibilityInfo.addEventListener('reduceMotionChanged', setReduceMotion);
    void AccessibilityInfo.isReduceMotionEnabled().then(value => {
      if (mounted) setReduceMotion(value);
    }).catch(() => {});
    return () => {
      mounted = false; active.current = false;
      if (backAction.current === back) backAction.current = null;
      navigation.stop(); appState.remove(); motion.remove(); unsub();
    };
  }, [client, backAction]);

  const screen = nav.current?.screen;
  const window = screen?.window;
  const input = window?.request;
  const visit = screen?.visit;
  const following = screen?.followingDate;
  const follows = following ? client.followingTargets() : [];
  const lastFollowingPage = Math.max(0, Math.floor((follows.length - 1) / discovery.model.PAGE) * discovery.model.PAGE);
  const shown = following ? Math.min(screen.shown, lastFollowingPage) : screen?.shown ?? 0;
  const focusPage = `${screen?.id}/${visit}/${shown}`;
  const contest = window?.latest?.contest;
  useEffect(() => {
    setDateDraft(input?.date ?? '');
    chosenRow.current = null;
    setChosen(null);
    restoreRow(null);
    setTab('Field');
    setDetailStart(0);
    setDriveId(null);
    setScoringOnly(false);
    setProblem('');
    restoredPage.current = null;
  }, [screen?.id, screen?.visit]);

  useEffect(() => {
    if (!screen || !window || !input?.date) return;
    const timer = setInterval(() => {
      if (nav.current?.screen === screen && discovery.shouldPoll(window)) void nav.current?.refresh();
    }, 30_000);
    return () => clearInterval(timer);
  }, [screen?.id, screen?.visit]);

  useEffect(() => {
    if (contest?.status.state === 'in' && contest.detailCapabilities.summary && !window?.detail) {
      void nav.current?.detail();
    }
  }, [screen?.id, contest?.status.state, contest?.detailCapabilities.summary]);

  const rows = window?.pages.get(shown) ?? [];
  const followedRows = follows.slice(shown, shown + discovery.model.PAGE);
  const firstRow = following ? followedRows[0] && 'followed-' + discovery.model.followKey(followedRows[0])
    : rows.find((row:any) => row.kind !== 'unsupported')?.id;
  const rowKey = following ? firstRow : firstRow && 'row-' + firstRow;
  useEffect(() => {
    if (!screen) return;
    const lostRow = screen.focus.startsWith('row-') && !controls.current.has(screen.focus);
    if (restoredPage.current === focusPage && !returnToRow && !lostRow) return;
    if (window && !window.known && screen.focus.startsWith('row-')) return;
    const saved = returnToRow && returnToRow.screen === screen && returnToRow.visit === visit && returnToRow.page === shown
      ? returnToRow : null;
    const offset = saved?.offset ?? screen.scrollY;
    const frame = requestAnimationFrame(() => {
      if (nav.current?.screen !== screen || screen.visit !== visit) return;
      const target = controls.current.get(saved?.key ?? screen.focus)
        ?? (rowKey ? controls.current.get(rowKey) : undefined) ?? controls.current.get('navigation');
      restoredPage.current = focusPage;
      view.current?.scrollTo({y:offset, animated:false});
      target?.focus();
      if (returnToRow) restoreRow(null);
    });
    return () => cancelAnimationFrame(frame);
  }, [focusPage, returnToRow, window?.revision, rowKey]);

  useEffect(() => {
    if (!chosen || tab !== 'Field') return;
    const frame = requestAnimationFrame(() => controls.current.get('follow-' + chosen.id)?.focus());
    return () => cancelAnimationFrame(frame);
  }, [chosen, tab]);

  if (!screen) {
    return <Text accessibilityLiveRegion="polite" style={{color:palette.text, fontSize:22}}>Loading sports directory…</Text>;
  }

  const currentScreen = () => nav.current?.current === true && nav.current.screen === screen;
  const action = async (work:()=>unknown) => {
    setProblem('');
    try {await work();}
    catch (error) {
      if (currentScreen() && (error as Error)?.name !== 'AbortError') {
        setProblem(error instanceof Error ? error.message : 'The Sports action could not complete.');
      }
    }
  };
  const takeAction = (work:()=>unknown) => () => {void action(work);};
  const pending = !!window?.pending.size || !!window?.refreshing;
  const failure = window?.errors.get(screen.start);
  const pages = window ? discovery.neighbouringPages(window, shown) : {previous:undefined, next:undefined};
  const entrants = input?.operation === 'publicSportsContest';
  const competitionId = input?.competitionId;
  const header = window?.latest?.contest?.name ?? window?.latest?.event?.name ?? window?.latest?.competition?.name ?? screen.title;
  const report = window ? discovery.liveReport(window) : null;
  const summary = window?.detail?.contest;
  const currentPlay = report?.latestPlay;
  const language = (value:any) => compact(value.reportedCountry, value.market, value.language);
  const name = (id:string) => (window?.latest?.contest?.participants ?? []).find((row:any) => row.id === id)?.name;
  const currentPhase = contest?.status.state;
  const canDetail = contest?.detailCapabilities.summary === true;
  const selected = chosen && rows.find((row:any) => row.id === chosen.id && row.kind === chosen.kind);

  function button(key:string, label:string, onPress:()=>void, options:{disabled?:boolean; checked?:boolean; onFocus?:()=>void} = {}) {
    const isFocused = focused === key;
    return <Pressable key={key} ref={value => {if (value) controls.current.set(key, value); else controls.current.delete(key);}}
      accessible={!options.disabled} focusable={!options.disabled} accessibilityRole={options.checked === undefined ? 'button' : 'checkbox'}
      accessibilityState={{disabled:options.disabled, checked:options.checked}} disabled={options.disabled}
      hasTVPreferredFocus={key === 'navigation' && !screen.focus && !rows.length && !followedRows.length}
      onFocus={() => {screen.focus = key; setFocused(key); options.onFocus?.();}}
      onBlur={() => setFocused(value => value === key ? '' : value)}
      onPress={onPress} style={{paddingHorizontal:16, paddingVertical:12, margin:5, minHeight:48,
        borderWidth:isFocused ? 3 : 2, borderRadius:10, borderColor:isFocused ? palette.accent : palette.line,
        backgroundColor:isFocused || options.checked ? palette.accent : palette.panel}}>
      <Text style={{fontSize:20, color:isFocused || options.checked ? '#061727' : palette.text}}>{label}</Text>
    </Pressable>;
  }

  function dateStep(delta:number) {
    const value = new Date(input.date + 'T12:00:00Z');
    value.setUTCDate(value.getUTCDate() + delta);
    return nav.current?.date(discovery.model.day(value.toISOString().slice(0, 10)));
  }

  function choose(row:any) {
    if (entrants) {
      chosenRow.current = {screen, visit:screen.visit, page:shown, key:'row-' + row.id, offset:screen.scrollY};
      setChosen(row);
      view.current?.scrollTo({y:0, animated:false});
    } else return nav.current?.open(row);
  }

  function closeParticipant() {
    const saved = chosenRow.current;
    chosenRow.current = null;
    setChosen(null);
    restoreRow(saved);
  }

  function movePage(start:number) {
    if (chosenRow.current) closeParticipant();
    return nav.current?.page(start);
  }

  function follow(entrant:any, key:string) {
    const target = discovery.followTarget(competitionId, entrant);
    const followed = client.followsTarget(target);
    return button(key, (followed ? 'Unfollow ' : 'Follow ') + entrant.name,
      takeAction(() => {if (currentScreen()) return client.followTarget(target);}), {checked:followed});
  }

  function scoreSegments(values:any[], path:string) {
    return values.map((segment, index) => {
      const key = path + '-' + index;
      return <View key={key} style={{paddingLeft:path ? 12 : 0}}>
        <Text style={{color:palette.text, fontSize:19}}>{compact(segment.label ?? period(segment.period),
          segment.value, segment.tiebreak == null ? null : 'Tiebreak ' + segment.tiebreak,
          segment.winner === true ? 'Won' : null)}</Text>
        {segment.children?.length ? scoreSegments(segment.children, key) : null}
      </View>;
    });
  }

  function participantDetails(row:any) {
    return <View style={{borderWidth:1, borderColor:palette.line, borderRadius:12, padding:15, marginVertical:12}}>
      <Text accessibilityRole="header" style={{color:palette.text, fontSize:25}}>{row.name}</Text>
      {row.score != null && <Text style={{color:palette.text, fontSize:22}}>Score {row.score}</Text>}
      {row.winner === true && <Text style={{color:palette.text, fontSize:20}}>Winner</Text>}
      {follow(row, 'follow-' + row.id)}
      {row.metrics.map((metric:any) => <Text key={metric.name} style={{color:palette.text, fontSize:19}}>
        {metric.label} {metric.value}
      </Text>)}
      {row.segments?.length ? scoreSegments(row.segments, '') : null}
      {row.members.map((member:any, index:number) => <View key={member.id ?? index} style={{paddingVertical:4}}>
        <Text style={{color:palette.muted, fontSize:19}}>{member.name}</Text>
        {member.id ? follow({...member, kind:'athlete'}, 'member-' + member.id + '-' + index) : null}
      </View>)}
      {button('close-entrant', 'Close participant details', closeParticipant)}
    </View>;
  }

  function coverage() {
    const value = window.latest?.coverage;
    const source = discovery.openEventLink(window);
    const open = (offer?:any) => takeAction(() => {
      const exact = discovery.openEventLink(window, offer);
      if (!exact) throw Error('This event listing changed.');
      const own = client.revision;
      return onOpenSource(exact, () => currentScreen() && client.revision === own
        && discovery.openEventLink(window, offer) === exact);
    });
    return <View style={{marginVertical:12}}>
      <Text accessibilityRole="header" style={{color:palette.text, fontSize:25}}>Where to watch and listen</Text>
      {onConnectedSports && button('connected-coverage', 'Check your connected Sports guide', takeAction(onConnectedSports))}
      {!value?.offers?.length && <Text style={{color:palette.muted, fontSize:19}}>No broadcaster listings were reported for this event.</Text>}
      {value?.offers?.length > 0 && <Text style={{color:palette.muted, fontSize:19}}>
        Broadcaster listings from ESPN. Region, subscription access and playable streams are unverified.
      </Text>}
      {value?.offers?.map((offer:any) => <View key={offer.id} style={{marginVertical:6}}>
        <Text style={{color:palette.text, fontSize:21}}>{compact(offer.broadcaster, offer.medium)}</Text>
        {!!language(offer) && <Text style={{color:palette.muted, fontSize:17}}>Reported market {language(offer)}</Text>}
        {button('offer-' + offer.id, 'Open listing for ' + offer.broadcaster, open(offer))}
      </View>)}
      {source && button('event-source', 'Open ESPN event page', open())}
    </View>;
  }

  function liveField() {
    if (!report) return null;
    const bases = report.baseball;
    const baseNames = [['onFirst','First'], ['onSecond','Second'], ['onThird','Third']];
    const counts = [['balls','Balls'], ['strikes','Strikes'], ['outs','Outs']];
    return <View style={{marginVertical:12}}>
      {report.possessionId && name(report.possessionId) && <Text style={{color:palette.text, fontSize:21}}>
        Possession · {name(report.possessionId)}
      </Text>}
      {!!report.down && <Text style={{color:palette.text, fontSize:21}}>{report.down}</Text>}
      {report.yards != null && discovery.model.competitionKey(competitionId).sport === 'football'
        && report.possessionId && name(report.possessionId) && <FootballField yards={report.yards}
          firstDown={report.firstDown} reduceMotion={reduceMotion} palette={palette} />}
      {bases && <Text style={{color:palette.muted, fontSize:19}}>{compact(...counts.filter(([field]) => bases[field] != null)
        .map(([field, title]) => title + ' ' + bases[field]))}</Text>}
      {bases && baseNames.some(([field]) => bases[field] != null) && <View style={{flexDirection:'row'}}>
        {baseNames.map(([field, title]) => bases[field] == null ? null : <Text key={field}
          style={{color:bases[field] ? '#061727' : palette.text, padding:8, margin:5, borderWidth:1, borderColor:palette.line,
            backgroundColor:bases[field] ? palette.accent : palette.panel}}>
          {title} base · {bases[field] ? 'Occupied' : 'Empty'}
        </Text>)}
      </View>}
      {currentPlay && <Text style={{color:palette.text, fontSize:20}}>Latest play · {currentPlay.text}</Text>}
    </View>;
  }

  function detail() {
    const later = window.detailStale || window.stale || window.detailError
      || summary?.status.state !== currentPhase;
    const drive = summary?.drives.find((value:any) => value.id === driveId);
    const plays = (summary?.plays ?? []).filter((play:any) => (!scoringOnly || play.scoring === true)
      && (!drive || drive.playIds.includes(play.id))).slice().reverse();
    return <View style={{marginVertical:12}}>
      {summary && later && <Text style={{color:palette.muted, fontSize:19}}>Showing an earlier ESPN summary.</Text>}
      {!!window.detailError && <Text accessibilityLiveRegion="polite" style={{color:palette.text, fontSize:19}}>{window.detailError}</Text>}
      {window.detailLoading && <Text accessibilityLiveRegion="polite" style={{color:palette.muted}}>Refreshing summary…</Text>}
      {button('details-retry', window.detailError ? 'Retry summary' : 'Refresh summary',
        takeAction(() => nav.current?.detail()), {disabled:window.detailLoading})}
      {summary && <>
        <Text accessibilityRole="header" style={{color:palette.text, fontSize:25}}>Statistics</Text>
        {summary.stats.map((stat:any) => <Text style={{color:palette.text, fontSize:19}} key={stat.name}>
          {compact(stat.label, summary.participants[0]?.name + ' ' + available(stat.home),
            summary.participants[1]?.name + ' ' + available(stat.away))}
        </Text>)}
        {!summary.stats.length && <Text style={{color:palette.muted, fontSize:19}}>Statistics have not been reported.</Text>}
        <Text accessibilityRole="header" style={{color:palette.text, fontSize:25, marginTop:14}}>Play by play</Text>
        {button('scoring-filter', 'Scoring plays', () => {setScoringOnly(!scoringOnly); setDetailStart(0);}, {checked:scoringOnly})}
        {!!summary.drives.length && <ScrollView horizontal>
          {button('all-drives', 'All drives', () => {setDriveId(null); setDetailStart(0);}, {checked:!drive})}
          {summary.drives.map((value:any, index:number) => button('drive-' + value.id,
            compact('Drive ' + (index + 1), value.result, value.scoring === true ? 'Scoring drive' : null),
            () => {setDriveId(value.id); setDetailStart(0);}, {checked:value.id === drive?.id}))}
        </ScrollView>}
        {!!drive?.description && <Text style={{color:palette.text, fontSize:19}}>{drive.description}</Text>}
        {plays.slice(detailStart, detailStart + 20).map((play:any) => <View key={play.id} style={{marginVertical:7}}>
          <Text style={{color:palette.text, fontSize:20}}>{play.text}</Text>
          <Text style={{color:palette.muted, fontSize:17}}>{compact(period(play.period), play.clock,
            play.teamId ? name(play.teamId) : null, play.scoring ? 'Scoring play' : null)}</Text>
          {(play.homeScore != null || play.awayScore != null) &&
            <Text style={{color:palette.muted, fontSize:17}}>{compact(
              summary.participants[0]?.name + ' ' + available(play.homeScore),
              summary.participants[1]?.name + ' ' + available(play.awayScore)
            )}</Text>}
        </View>)}
        {!plays.length && <Text style={{color:palette.muted, fontSize:19}}>
          {summary.plays.length ? 'No reported plays match this selection.' : 'Play by play has not been reported.'}
        </Text>}
        {detailStart > 0 && button('earlier-play-page', 'Previous plays', () => setDetailStart(Math.max(0, detailStart - 20)))}
        {detailStart + 20 < plays.length && button('more-plays', 'More plays', () => setDetailStart(detailStart + 20))}
      </>}
    </View>;
  }

  const trackedScroll = {
    scrollEventThrottle:16,
    onScroll:(event:any) => {
      if (nav.current?.screen === screen && screen.visit === visit && restoredPage.current === focusPage) {
        screen.scrollY = Math.max(0, event.nativeEvent.contentOffset.y);
      }
    },
  };

  function followingPage(start:number) {
    screen.shown = start;
    screen.scrollY = 0;
    screen.focus = '';
    render(value => value + 1);
  }

  if (following) return <ScrollView ref={view} key={focusPage} {...trackedScroll}>
    <Text accessibilityRole="header" style={{color:palette.text, fontSize:32, marginBottom:8}}>Following</Text>
    {button('navigation', 'Back', () => {nav.current?.back();})}
    <Text style={{color:palette.muted, fontSize:19}}>Browse followed competitions for {following}.</Text>
    {!!problem && <Text accessibilityLiveRegion="polite" style={{color:palette.text, fontSize:20}}>{problem}</Text>}
    {!follows.length && <Text style={{color:palette.muted, fontSize:20}}>Follow a team, athlete, or roster to find it here.</Text>}
    {followedRows.map((target:any) => {
      const key = discovery.model.followKey(target);
      const label = nav.current?.participantName(target)
        ?? compact({team:'Team', athlete:'Athlete', roster:'Roster'}[target.participantKind as 'team' | 'athlete' | 'roster'], target.participantId);
      return <View key={key} style={{marginVertical:8, padding:8, borderWidth:1, borderColor:palette.line, borderRadius:10}}>
        <Text style={{color:palette.text, fontSize:23}}>{label}</Text>
        <Text style={{color:palette.muted, fontSize:18}}>{target.competitionId}</Text>
        <View style={{flexDirection:'row', flexWrap:'wrap'}}>
          {button('followed-' + key, 'Open competition for ' + label, takeAction(() => nav.current?.openFollow(target)))}
          {button('unfollow-' + key, 'Unfollow ' + label, takeAction(async () => {
            await client.followTarget(target, false);
            if (!currentScreen()) return;
            const remaining = client.followingTargets();
            const next = remaining[Math.min(shown, Math.max(0, remaining.length - 1))];
            screen.shown = Math.min(shown, Math.max(0, Math.floor((remaining.length - 1) / discovery.model.PAGE) * discovery.model.PAGE));
            screen.focus = next ? 'followed-' + discovery.model.followKey(next) : 'navigation';
            if (screen.shown !== shown) screen.scrollY = 0;
            restoredPage.current = null;
            render(value => value + 1);
          }))}
        </View>
      </View>;
    })}
    <View style={{flexDirection:'row', flexWrap:'wrap'}}>
      {shown > 0 && button('previous-page', 'Previous follows', () => followingPage(shown - discovery.model.PAGE))}
      {shown < lastFollowingPage && button('next-page', 'Next follows', () => followingPage(shown + discovery.model.PAGE))}
    </View>
  </ScrollView>;

  if (!window || !input) return null;

  return <ScrollView ref={view} key={screen.id + '/' + screen.visit} keyboardShouldPersistTaps="handled" {...trackedScroll}>
    <Text accessibilityRole="header" style={{color:palette.text, fontSize:32, marginBottom:8}}>{header}</Text>
    <View style={{flexDirection:'row', flexWrap:'wrap'}}>
      {button('navigation', nav.current?.canGoBack ? 'Back' : 'Refresh sports', takeAction(() =>
        nav.current?.canGoBack ? nav.current.back() : nav.current?.refresh({reset:true})), {disabled:!nav.current?.canGoBack && (pending || window.refreshPending)})}
      {nav.current?.canGoBack && button('refresh-sports', 'Refresh ' + (entrants ? 'contest' : 'list'),
        takeAction(() => nav.current?.refresh({reset:true})), {disabled:pending || window.detailLoading || window.refreshPending})}
      {nav.current?.canOpenFollowing && button('following', 'Following', takeAction(() => nav.current?.following()))}
    </View>
    {input.operation === 'publicSportsCompetition' && <View>
      <Text style={{color:palette.muted, fontSize:19}}>Events for {input.date}</Text>
      <View style={{flexDirection:'row', flexWrap:'wrap'}}>
        {button('day-before', 'Previous day', takeAction(() => dateStep(-1)))}
        {button('current-day', 'Today', takeAction(() => nav.current?.date(new Date().toISOString().slice(0, 10))))}
        {button('day-after', 'Next day', takeAction(() => dateStep(1)))}
        <TextInput accessibilityLabel="Sports date (year-month-day)" value={dateDraft} onChangeText={setDateDraft}
          autoCapitalize="none" maxLength={10} selectionColor={palette.accent} style={{color:palette.text, borderWidth:2,
            borderColor:palette.line, alignSelf:'center', minWidth:140, padding:8, fontSize:20}}
          onSubmitEditing={takeAction(() => nav.current?.date(discovery.model.day(dateDraft)))} />
        {button('use-date', 'Go to date', takeAction(() => nav.current?.date(discovery.model.day(dateDraft))))}
      </View>
    </View>}
    {!!problem && <Text accessibilityLiveRegion="polite" style={{color:palette.text, fontSize:20}}>{problem}</Text>}
    {window.refreshPending && <View>
      <Text accessibilityLiveRegion="polite" style={{color:palette.muted, fontSize:19}}>
        {window.refreshing ? 'Refreshing sports…' : window.refreshError || 'Refresh has more results to check.'}
      </Text>
      {!window.refreshing && button('retry-refresh', window.refreshError ? 'Retry refresh' : 'Continue refresh', takeAction(() => nav.current?.retry()))}
    </View>}
    {!!failure && !window.refreshPending && <View>
      <Text accessibilityLiveRegion="polite" style={{color:palette.text, fontSize:20}}>
        {screen.start === 0 ? failure : 'Could not load entries starting at ' + (screen.start + 1) + '. ' + failure}
      </Text>
      {button('retry-page', 'Retry this page', takeAction(() => nav.current?.retry()), {disabled:pending || window.refreshPending})}
    </View>}
    {window.latest && <Text style={{color:palette.muted, fontSize:17}}>
      ESPN · {window.stale ? 'Last available update ' : 'Updated '}{timeLabel(window.latest.fetchedAt)}
    </Text>}
    {window.latest?.availability === 'unsupported' && <Text style={{color:palette.muted, fontSize:19}}>
      ESPN returned an event format Bluefin cannot display here.
    </Text>}
    {window.latest?.availability === 'partial' && <Text style={{color:palette.muted, fontSize:19}}>
      Some provider records could not be displayed.
    </Text>}
    {window.known && !window.total && !failure && window.latest?.availability !== 'unsupported' &&
      <Text style={{color:palette.muted, fontSize:19}}>{input.operation === 'publicSportsEventContests'
        ? 'No contests have been reported for this event.' : 'No results were reported for this selection.'}</Text>}
    {window.latest?.event?.date && !contest && <Text style={{color:palette.muted, fontSize:19}}>
      {timeLabel(window.latest.event.date)}
    </Text>}
    {contest && <>
      <Text style={{color:palette.text, fontSize:23}}>{discovery.model.statusText(contest.status)}</Text>
      <Text style={{color:palette.muted, fontSize:19}}>{compact(contest.grouping?.name, contest.round)}</Text>
      <View style={{flexDirection:'row', flexWrap:'wrap'}}>
        {button('tab-field', 'Participants', () => setTab('Field'), {checked:tab === 'Field'})}
        {canDetail && button('tab-detail', 'Statistics and plays', takeAction(() => {
          setTab('Details');
          if (!summary || window.detailStale) return nav.current?.detail();
        }), {checked:tab === 'Details'})}
        {button('tab-coverage', 'Coverage', () => setTab('Coverage'), {checked:tab === 'Coverage'})}
      </View>
    </>}
    {tab === 'Coverage' ? coverage() : tab === 'Details' && contest ? detail() : <>
      {contest && liveField()}
      {selected && participantDetails(selected)}
      {window.known && rows.length > 0 && <Text style={{color:palette.muted, fontSize:18}}>
        Entries {screen.shown + 1}–{screen.shown + rows.length} of {window.count()}
      </Text>}
      {rows.map((row:any, index:number) => {
        const title = entrants ? row.name : window.name(row);
        const unavailable = row.kind === 'unsupported';
        const metrics = entrants ? row.metrics.slice(0, 2).map((metric:any) => compact(metric.label, metric.value)) : [];
        const label = compact(title ?? 'Contest', entrants ? row.score : row.status ? discovery.model.statusText(row.status) : null,
          ...metrics, window.nameStatus(row) === 'providerKey' ? 'Provider key' : null, unavailable ? 'Unsupported format' : null);
        return <View key={row.id}>
          {button('row-' + row.id, label, takeAction(() => choose(row)), {disabled:unavailable,
            onFocus:index >= rows.length - 3 ? () => {void nav.current?.prefetch();} : undefined})}
        </View>;
      })}
      {pending && <Text accessibilityLiveRegion="polite" style={{color:palette.muted, fontSize:18}}>Loading sports entries…</Text>}
      <View style={{flexDirection:'row', flexWrap:'wrap'}}>
        {pages.previous !== undefined && button('previous-page', 'Previous page', takeAction(() => movePage(pages.previous)), {disabled:pending || window.refreshPending})}
        {pages.next !== undefined && button('next-page', 'Next page', takeAction(() => movePage(pages.next)), {disabled:pending || window.refreshPending})}
      </View>
      {!contest && input.operation === 'publicSportsEventContests' && window.latest?.event && coverage()}
    </>}
  </ScrollView>;
}
