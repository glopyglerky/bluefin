import React, {useEffect, useRef, useState} from 'react';
import {AppState, BackHandler, FlatList, Pressable, Image, Linking, ScrollView, Text, TextInput, useColorScheme, useWindowDimensions, View} from 'react-native';
import {VideoPlayer, KeplerVideoSurfaceView} from '@amazon-devices/react-native-w3cmedia';
import {useComponentInstance, AsyncStorage} from '@amazon-devices/react-native-kepler';
import {Session, categories, searchScopes, searchLanes, mergeSearchPage} from './session.mjs';
import {createAdaptive as hlsPlayer, createPublicAdaptive, createPublicLibraryAdaptive} from './HlsPlayer';
import publicChannels from './public-live.json';
import {publicResource} from './media-policy.mjs';
import {createPublicClient, publicMediaPlan, handoffAfterRetirement} from './public-client.mjs';
import {PublicCatalogView} from './PublicCatalogView';
import {PublicLiveDirectoryView} from './PublicLiveDirectoryView';
import {DeviceConnectView, connectMark} from './DeviceConnectView';
import {deviceLinks} from './DeviceConnectOwner';
import {account} from './AccountOwner';
import {AccountArtwork} from './AccountArtwork';
import {ConnectedLibraryDeviceView} from './ConnectedLibraryDeviceView';
import directory from './live-directory.cjs';
import reviewedCatalog from './reviewed-catalog.json';
import publicService from './public-service.json';

// Application lifecycle interface around upstream Apache-2.0 hls.js.
export interface AdaptivePlayer {
  load(url: string): Promise<void>;
  destroy(): Promise<void>;
}
type Props = {deviceId: string};
type Item = {Id: string; Name: string; Type: string; ChannelId?:string; RunTimeTicks?:number; UserData?:{PlaybackPositionTicks?:number}; ImageTags?:Record<string,string>; BackdropImageTags?:string[]; IsFolder?: boolean; Overview?: string; MediaStreams?: {Type:string;Index:number;DisplayTitle?:string}[]};
type Filters = {scope:string;studioID?:string;tag?:string;collectionID?:string;after?:string};
type SearchPage = {lane:string;items:Item[];next:number;total:number};
async function bounded<T>(operation: Promise<T>): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try { return await Promise.race([operation,new Promise<never>((_,reject) => {timer = setTimeout(() => reject(Error('Native player timeout.')),15000);})]); }
  finally { if (timer) clearTimeout(timer); }
}

const moonlitLight = {background:'#CCD0D3',panel:'#CCD0D3',hover:'#8289A5',text:'#061727',muted:'#061727',accent:'#8289A5',line:'#061727'};
const moonlitDark = {background:'#061727',panel:'#061727',hover:'#8289A5',text:'#CCD0D3',muted:'#CCD0D3',accent:'#8289A5',line:'#CCD0D3'};

export function App({deviceId}: Props) {
  const appearance = useColorScheme() === 'light' ? 'light' : 'dark';
  const palette = appearance === 'light' ? moonlitLight : moonlitDark;
  const component = useComponentInstance();
  const dimensions=useWindowDimensions(),television=dimensions.width>dimensions.height;
  const session = useRef<Session | null>(null), video = useRef<VideoPlayer | null>(null);
  const adaptive = useRef<AdaptivePlayer | null>(null), epoch = useRef(0), busy = useRef(false);
  const active = useRef(AppState.currentState === 'active');
  const accountLifecycle=useRef(0),accountSuspension=useRef<Promise<unknown>|null>(null);
  const [base,setBase] = useState(''), [username,setUsername] = useState(''), [password,setPassword] = useState('');
  const [signed,setSigned] = useState(false), [items,setItems] = useState<Item[]>([]), [term,setTerm] = useState('');
  const [status,setStatus] = useState(''), [playing,setPlaying] = useState(false);
  const [deviceConnect, setDeviceConnect] = useState(false);
  const peerOutput = useRef('');
  const peerInitialization = useRef<Promise<unknown> | undefined>(undefined);
  const peerRetirement = useRef<Promise<void> | undefined>(undefined);
  const deviceConnectOpen = useRef(false);
  const connectAppearance = useRef(appearance); connectAppearance.current = appearance;
  const [connected,setConnected] = useState<any>(null);
  const [mode,setMode] = useState('');
  const [request,setRequest] = useState<any>(null);
  const [focused,setFocused] = useState(''), [selected,setSelected] = useState<Item | null>(null);
  const [queue,setQueue] = useState<Item[]>([]), [guide,setGuide] = useState<string[]>([]);
  const [category,setCategory]=useState('Home'),[utility,setUtility]=useState<string|null>(null);
  const [shelves,setShelves]=useState<{title:string;items:Item[]}[]>([]),[featured,setFeatured]=useState<Item|null>(null);
  const [publicSection, setPublicSection] = useState('Home');
  const [sports,setSports]=useState<any[]>([]),[filters,setFilters]=useState<Filters>({scope:'all'});
  const [pages,setPages]=useState<SearchPage[]>([]),[facets,setFacets]=useState<any>(null),[filterPanel,setFilterPanel]=useState<string|null>(null);
  const [categoryPage,setCategoryPage]=useState<{type:string;next:number;total:number;parent?:string}|null>(null);
  const browseEpoch=useRef(0),browseController=useRef<AbortController|null>(null);
  const searchRequest=useRef<{term:string;filters:Filters}|null>(null);
  const queueRevision = useRef<number | null>(null);
  const selection = useRef<Item | null>(null); selection.current = selected;
  const accountScreen = useRef({mode, request, connected, signed});
  accountScreen.current = {mode, request, connected, signed};
  const running = useRef(false), publicOutput = useRef(false), retirementFailed=useRef(false);
  const publicKind=useRef<'live'|'library'|null>(null),publicQueue=useRef<any>(null),publicClient=useRef<any>(null),publicDirectory=useRef<any>(null);
  const [publicNow,setPublicNow]=useState<any>(null),[guestConnect,setGuestConnect]=useState(false),[playerExpanded,setPlayerExpanded]=useState(true);
  const [clock,setClock]=useState({position:0,duration:0}),[queuePanel,setQueuePanel]=useState(false);
  if(!publicClient.current)publicClient.current=createPublicClient({seed:reviewedCatalog,configuration:publicService,storage:AsyncStorage,
    context:()=>session.current,freeTVEnabled:()=>publicEnabled.current,changed:()=>{const current=publicQueue.current,live=publicDirectory.current;if(current&&(!publicClient.current.visible(current.items[current.index])||current.parent&&!publicClient.current.visible(current.parent))||live&&(!publicClient.current.directoryAvailable()||live.country!==publicClient.current.preferences().directoryCountry))void stop();}});
  useEffect(()=>{void publicClient.current.init();return()=>publicClient.current.cancel();},[]);
  const [freeTVEnabled,setFreeTVEnabled]=useState(false),[publicPrefsReady,setPublicPrefsReady]=useState(false);
  const publicEnabled=useRef(false);
  useEffect(()=>{
    let disposed=false;
    const loaded=(enabled:boolean)=>{if(!disposed){publicEnabled.current=enabled;setFreeTVEnabled(enabled);setPublicPrefsReady(true);}};
    void AsyncStorage.getItem("bluefin.public-media.freeTV.enabled").then(value=>loaded(value!=="false")).catch(()=>loaded(true));
    return ()=>{disposed=true;};
  },[]);
  async function stop() {
    const peer = peerOutput.current;
    const initialization = peerInitialization.current;
    peerInitialization.current = undefined;
    ++epoch.current; peerOutput.current = ''; running.current = false; publicOutput.current = false;publicKind.current=null;publicQueue.current=null;publicDirectory.current=null;setPublicNow(null);setQueuePanel(false);
    const s = session.current, p = video.current; video.current = null;
    const a = adaptive.current; adaptive.current = null;
    // Start capability revocation before potentially slow native destruction.
    const release = s?.stop();
    setPlaying(false);
    const retirement = Promise.allSettled([release,(async () => {
      if (peer) await initialization?.catch(() => {});
      try { p?.pause(); await bounded(Promise.resolve(a?.destroy())); }
      finally { await bounded(Promise.resolve(p?.deinitialize())); }
    })()]).then(retired => {
      if (retired.some(result => result.status === 'rejected')) {
        retirementFailed.current = true;
        setStatus('The previous player could not finish stopping. Reopen Bluefin before starting another stream.');
      }
    });
    if (peer) peerRetirement.current = retirement;
    await retirement;
    await peerRetirement.current;
  }
  function run(action: () => Promise<unknown>) {
    if (busy.current) return;
    busy.current = true;
    action().catch(async () => { await stop(); setStatus('This action could not complete. Check sign-in or the negotiated media format.'); }).finally(() => { busy.current = false; });
  }
  function browseRequest() {
    browseController.current?.abort();const controller=new AbortController();browseController.current=controller;
    const serial=++browseEpoch.current,client=session.current!;
    return {client,signal:controller.signal,current:()=>serial===browseEpoch.current&&session.current===client&&active.current&&!controller.signal.aborted};
  }
  function browseAction(action:()=>Promise<unknown>) {
    void action().catch((error:unknown)=>{if(active.current)setStatus(error instanceof Error?error.message:'This library request could not complete.');});
  }
  async function chooseCategory(next:string) {
    const request=browseRequest();setCategory(next);setUtility(null);setSelected(null);setItems([]);setPages([]);
    setShelves([]);setFeatured(null);setSports([]);setGuide([]);setCategoryPage(null);setFilterPanel(null);setStatus('Loading…');
    if(next==='Home'){
      const result=await request.client.home(request.signal);if(!request.current())return;
      setShelves(result.shelves);setFeatured(result.featured);setStatus(result.partial?'Some Home sections could not refresh.':'');
    }else if(next==='Sports'){
      const result=await request.client.sports(request.signal);if(!request.current())return;setSports(result.games);setItems(result.items);setStatus('');
    }else if(next==='Live TV'){
      const result=await request.client.guide(request.signal);if(!request.current())return;setItems(result.Items||[]);setStatus('Guide information from your server. Live playback uses the server’s existing admission rules.');
    }else{
      const type=next==='Movies'?'Movie':next==='TV Shows'?'Series':'Audio,MusicAlbum,MusicArtist,Playlist';
      const result=await request.client.library(type,'',0,request.signal);if(!request.current())return;
      const values:Item[]=result.Items||[];setItems(values);setCategoryPage({type,next:values.length,total:Number(result.TotalRecordCount)||values.length});setStatus('');
    }
  }
  async function moreCategory() {
    if(!categoryPage)return;const page=categoryPage,request=browseRequest();
    const result=page.parent?await request.client.children(page.parent,request.signal,page.type,page.next):await request.client.library(page.type,'',page.next,request.signal);if(!request.current())return;
    const found:Item[]=result.Items||[];setItems(previous=>mergeSearchPage({items:previous,next:page.next},result).items);
    const next=page.next+found.length;setCategoryPage({...page,next,total:found.length?Number(result.TotalRecordCount)||next:next});
  }
  async function openItem(item:Item) {
    const request=browseRequest();let key=item.Id;
    if(['Program','LiveTvProgram'].includes(item.Type)){if(!item.ChannelId)throw Error('This programme has no available channel.');key=item.ChannelId;}
    const detail=await request.client.item(key.replace(/-/g,''),request.signal);if(request.current())setSelected(detail);
  }
  async function openCollections(){
    const request=browseRequest();setUtility('collections');setSelected(null);setFilterPanel(null);setCategoryPage(null);setItems([]);setStatus('Loading collections…');
    const result=await request.client.collections(request.signal);if(request.current()){setItems(result.Items||[]);setStatus('');}
  }
  async function openSearch(){
    setFilterPanel(null);await runSearch({scope:'all'});
  }
  async function runSearch(nextFilters:Filters=filters) {
    const request=browseRequest(),query=term.trim();const selected={...nextFilters,after:new Date().toISOString()};
    searchRequest.current={term:query,filters:selected};setFilters(selected);setUtility('search');setSelected(null);setPages([]);setItems([]);setStatus('Searching…');
    if(!query&&selected.scope==='all'&&!selected.studioID&&!selected.tag&&!selected.collectionID){setStatus('Search your movies, shows, music, channels, and programmes.');return;}
    const lanes=searchLanes(selected),results=await Promise.allSettled(lanes.map((lane:string)=>request.client.search(query,selected,0,lane,request.signal)));
    if(!request.current())return;
    const next:SearchPage[]=[];results.forEach((result,index)=>{if(result.status==='fulfilled'){next.push(mergeSearchPage({lane:lanes[index],items:[],next:0},result.value));}});
    setPages(next);setStatus(results.some(result=>result.status==='rejected')?'Some search sources could not refresh.':'');
  }
  async function moreSearch(page:SearchPage){
    const query=searchRequest.current;if(!query)return;const request=browseRequest();
    const result=await request.client.search(query.term,query.filters,page.next,page.lane,request.signal);if(!request.current())return;
    setPages(previous=>previous.map(value=>value===page?mergeSearchPage(page,result):value));
  }
  async function openFilter(key:string){
    setFilterPanel(key);if(facets)return;const client=session.current!,result=await client.searchFacets();
    if(client===session.current&&active.current)setFacets(result);
  }
  function accountClient() {
    if(!session.current)session.current=new Session(account);
    return session.current;
  }
  async function applyAccount(result:any,client:Session) {
    if(session.current!==client)return;
    if(!active.current){await client.suspend();return;}
    if(result?.kind==='connected'&&account.session?.handle!==result.handle)return;
    setConnected(result);setStatus('');
    if(result?.kind==='connected')await accountReady(client);
    else {setSigned(false);if(result?.kind==='pairing')setStatus(result.awaitingDeviceApproval?'Approve this TV in a connected Bluefin app, then check again.':'The exact connection request is saved. Resume to finish.');}
  }
  async function connectServer() {
    const generation=accountLifecycle.current;
    publicClient.current.cancel();await stop();
    if(!active.current||generation!==accountLifecycle.current)return;
    const client=accountClient(),code=base.trim();setBase('');
    await applyAccount(await client.connect(code),client);
  }
  async function accountReady(client: Session) {
    const owner=account.session;
    if(!owner||session.current!==client)return;
    publicClient.current.cancel();if(publicOutput.current)await stop();
    if(account.session!==owner||session.current!==client)return;
    if(!active.current){await client.suspend();return;}
    setRequest(null);setSigned(true);setGuestConnect(false);setFacets(null);await chooseCategory('Home');
    if(account.session===owner&&active.current&&!client.playbackAvailable)setStatus(client.playbackUnavailableReason);
  }
  async function resumeAccount() {
    const generation=accountLifecycle.current;
    await accountSuspension.current;
    if(!active.current||generation!==accountLifecycle.current)return;
    const client=accountClient();await applyAccount(await client.resume(),client);
  }
  function suspendAccount() {
    ++accountLifecycle.current;
    accountSuspension.current=session.current?.suspend()||account.suspend();
    return accountSuspension.current;
  }
  async function beginDevice() {
    const client=accountClient();const value=await client.requestAccess();
    if(!active.current){await client.suspend();return;}
    setRequest(value);setMode('approval');setStatus('Scan with a signed-in Bluefin app and approve this TV.');
  }
  async function finishDevice() {
    const client=accountClient(),value=await client.approvalStatus();
    if(!active.current)return;
    setRequest(value);
    if(value.enrollmentReady)await applyAccount(await client.resume(),client);
    else setStatus('Approval has not arrived yet. Finish it in the other Bluefin app.');
  }
  async function cancelAccount() {
    ++accountLifecycle.current;
    const client=accountClient();await client.discard();setRequest(null);setConnected(null);setMode('');setStatus('');
  }
  async function play(item: Item, startTicks = 0, tracks: {audio?:number;subtitle?:number} = {}) {
    await stop();
    if(retirementFailed.current)throw Error('The previous player could not finish stopping. Reopen Bluefin.');
    if (!active.current) return;
    const kind = item.Type === 'Audio' ? 'audio' : 'video';
    const own = epoch.current, p = new VideoPlayer(); video.current = p;
    p.addEventListener('error', () => { if (video.current === p) { void stop(); setStatus('Native player rejected this negotiated stream.'); } });
    p.addEventListener('ended', () => { if (video.current === p) void stop(); });
    try {
      await bounded(p.initialize());
      await bounded(p.setMediaControlFocus(component));
      if (own !== epoch.current) { await p.deinitialize(); return; }
      const url = await session.current!.acquire(item.Id.replace(/-/g,''),kind,startTicks,tracks);
      if (own !== epoch.current || !active.current) { await session.current!.stop(); return; }
      setPlaying(true);setPlayerExpanded(true); running.current = true;
      if (kind === 'audio') { p.src = url; await bounded(p.play()); }
      else { const a = hlsPlayer(p,() => {void stop();setStatus('HLS playback failed.');}); adaptive.current = a; await bounded(a.load(url)); await bounded(p.play()); }
      if (own !== epoch.current) return;
      setStatus(item.Name);
    } catch (e) { await stop(); throw e; }
  }
  async function playPublic(id:string) {
    const channel=publicChannels.find(value=>value.id===id);
    if(!channel||!publicEnabled.current)throw Error('This free channel is unavailable.');
    const url=publicResource(channel.streamUrl,channel.streamUrl), account=session.current;
    const stopping=stop(),own=epoch.current;await stopping;
    if(retirementFailed.current)throw Error('The previous player could not finish stopping. Reopen Bluefin.');
    if(own!==epoch.current||!active.current||account!==session.current||!publicEnabled.current)return;
    const p=new VideoPlayer();video.current=p;publicOutput.current=true;publicKind.current='live';
    const current=()=>own===epoch.current&&video.current===p&&active.current&&account===session.current&&publicEnabled.current;
    const fault=()=>{if(video.current===p){void stop();setStatus('The broadcaster stream could not play. Try again later.');}};
    p.addEventListener('error',fault);p.addEventListener('ended',()=>{if(video.current===p)void stop();});
    try {
      await bounded(p.initialize());if(!current())return;
      await bounded(p.setMediaControlFocus(component));if(!current())return;
      const a=createPublicAdaptive(p,fault);adaptive.current=a;
      setPlaying(true);setPlayerExpanded(true);running.current=true;
      await bounded(a.load(url));if(!current())return;
      await bounded(p.play());if(!current())return;
      setStatus(channel.name+' · '+channel.credit);
    } catch(error) {if(video.current===p)await stop();throw error;}
    finally {if(!current()){if(video.current===p)await stop();else await bounded(p.deinitialize()).catch(()=>{});}}
  }
  async function playDirectory(id:string){
    const client=publicClient.current,account=session.current,country=client.preferences().directoryCountry;
    if(!publicEnabled.current||!client.directoryAvailable())throw Error('The public channel directory is off.');
    const stopping=stop(),own=epoch.current;await stopping;
    if(retirementFailed.current)throw Error('The previous player could not finish stopping. Reopen Bluefin.');
    const current=()=>own===epoch.current&&account===session.current&&active.current&&client.directoryAvailable()&&country===client.preferences().directoryCountry;
    if(!current())return;
    const channel=await client.directoryPlan(id);if(!current())return;
    const plan=publicMediaPlan(directory.plan(channel)),p=new VideoPlayer();video.current=p;publicOutput.current=true;publicKind.current='live';publicDirectory.current={id,country};
    const owns=()=>current()&&video.current===p;
    const fault=()=>{if(video.current===p){void stop();setStatus('This broadcaster stream could not play. Try another channel or retry later.');}};
    p.addEventListener('error',fault);p.addEventListener('ended',()=>{if(owns())void stop();});
    try{
      await bounded(p.initialize());if(!owns())return;
      await bounded(p.setMediaControlFocus(component));if(!owns())return;
      const adaptivePlayer=createPublicLibraryAdaptive(p,fault,owns);adaptive.current=adaptivePlayer;
      setPlaying(true);setPlayerExpanded(true);running.current=true;
      await bounded(adaptivePlayer.load(plan.url));if(!owns())return;
      await bounded(p.play());if(!owns())return;
      setStatus(channel.name+' · '+channel.credit);
    }catch(error){if(video.current===p)await stop();throw error;}
    finally{if(!owns()){if(video.current===p)await stop();else await bounded(p.deinitialize()).catch(()=>{});}}
  }
  async function playPublicLibrary(item:any,items:any[]=[item],parent:any|null=null,index=items.findIndex(value=>value.id===item.id&&value.sourceId===item.sourceId)) {
    const client=publicClient.current,account=session.current,revision=client.revision;
    if(!client.visible(item)||parent&&!client.visible(parent)||items.length>512||index<0)throw Error('This public selection is unavailable.');
    const stopping=stop(),own=epoch.current;await stopping;
    if(retirementFailed.current)throw Error('The previous player could not finish stopping. Reopen Bluefin.');
    if(own!==epoch.current||account!==session.current)return;
    const selected={items:items.slice(),index,parent},current=()=>own===epoch.current&&active.current&&account===session.current&&revision===client.revision&&client.visible(item)&&(!parent||client.visible(parent));
    const plan=await client.plan(item,'play');if(!current())return;
    const mediaPlan=publicMediaPlan(plan),p=new VideoPlayer();video.current=p;publicOutput.current=true;publicKind.current='library';publicQueue.current=selected;
    let admitted=false;
    const owns=()=>video.current===p&&(admitted?own===epoch.current&&active.current&&account===session.current&&client.visible(item)&&(!parent||client.visible(parent)):current());
    const fault=()=>{if(video.current===p){void stop();setStatus('This public title could not play. Open its original publisher or choose another title.');}};
    p.addEventListener('error',fault);
    p.addEventListener('ended',()=>{
      if(!owns())return;
      const next=selected.index+1;
      if(next<selected.items.length)void playPublicLibrary(selected.items[next],selected.items,selected.parent,next).catch(error=>{void stop();setStatus(error.message);});
      else void stop();
    });
    try {
      await bounded(p.initialize());if(!owns())return;
      await bounded(p.setMediaControlFocus(component));if(!owns())return;
      admitted=true;setPublicNow({item,index,total:items.length,parent,items:selected.items});setPlaying(true);setPlayerExpanded(true);running.current=true;
      if(mediaPlan.kind==='hls'){const a=createPublicLibraryAdaptive(p,fault,owns);adaptive.current=a;await bounded(a.load(mediaPlan.url));if(!owns())return;}
      else p.src=mediaPlan.url;
      await bounded(p.play());if(!owns())return;
      setStatus(item.title+' · '+item.creator);
    }catch(error){if(video.current===p)await stop();throw error;}
    finally{if(!owns()){if(video.current===p)await stop();else await bounded(p.deinitialize()).catch(()=>{});}}
  }
  async function publicStep(delta:number){
    const current=publicQueue.current;if(!current)return;
    let index=current.index+delta;
    while(index>=0&&index<current.items.length&&!publicClient.current.visible(current.items[index]))index+=delta;
    if(index>=0&&index<current.items.length)await playPublicLibrary(current.items[index],current.items,current.parent,index);
  }
  async function openPublicYouTube(url:string,selectionCurrent:()=>boolean){
    const account=session.current;
    await handoffAfterRetirement({url,stop,epoch:()=>epoch.current,
      current:()=>session.current===account&&active.current&&selectionCurrent(),
      retirementFailed:()=>retirementFailed.current,open:(value:string)=>Linking.openURL(value)});
  }
  async function playPeerAudio(output: {id: string; url: string; title: string}, onEnded: () => void) {
    const stopping = stop();
    const own = epoch.current;
    peerOutput.current = output.id;
    try {
      await stopping;
      if (retirementFailed.current) throw Error('The previous player could not finish stopping.');
      if (own !== epoch.current || !active.current || !deviceConnectOpen.current) return;
      const player = new VideoPlayer();
      video.current = player;
      publicOutput.current = true;
      const finished = () => {
        if (video.current === player) { void stop(); onEnded(); }
      };
      player.addEventListener('ended', finished);
      player.addEventListener('error', () => {
        if (video.current === player) setStatus('The TV could not play this shared audio.');
        finished();
      });
      const initializing = bounded(player.initialize());
      peerInitialization.current = initializing;
      await initializing;
      if (own !== epoch.current) return;
      await bounded(player.setMediaControlFocus(component));
      if (own !== epoch.current) return;
      player.src = output.url;
      await bounded(player.play());
      if (own === epoch.current) setStatus(output.title);
    } catch (error) {
      if (peerOutput.current === output.id) await stop();
      throw error;
    }
  }
  function stopPeerAudio(id: string) {
    if (peerOutput.current === id) void stop();
  }
  async function setPeerPaused(id: string, paused: boolean) {
    const player = video.current;
    if (peerOutput.current !== id || !player) return;
    if (paused) player.pause();
    else await bounded(player.play());
  }
  function showDeviceConnect() {
    deviceConnectOpen.current = true;
    setPlayerExpanded(false);
    setDeviceConnect(true);
  }
  function closeDeviceConnect() {
    deviceConnectOpen.current = false;
    if (peerOutput.current) stopPeerAudio(peerOutput.current);
    setDeviceConnect(false);
  }
  function publicView(){
    return <PublicCatalogView client={publicClient.current} palette={palette} onPlay={playPublicLibrary} onYouTubeOpen={openPublicYouTube}
      onConnect={showDeviceConnect} freeTV={freeTV} playing={playing} initialSection={publicSection}
      onConnectedSports={signed ? () => chooseCategory('Sports') : undefined}/>;
  }
  function freeTV() {
    return <View style={{marginVertical:18}}>
      <Text style={{color:palette.text,fontSize:28}}>Free TV</Text>
      <Text style={{color:palette.muted,fontSize:20}}>Public channels play directly from the broadcaster. Programmes and audio languages follow its schedule.</Text>
      {!publicPrefsReady?<Text style={{color:palette.muted}}>Loading this device’s source settings…</Text>:control(freeTVEnabled?'Hide free channels':'Show free channels',async()=>{
        publicEnabled.current=!publicEnabled.current;setFreeTVEnabled(publicEnabled.current);
        if(!publicEnabled.current){publicClient.current.cancel();if(publicKind.current==='live')await stop();}
        await AsyncStorage.setItem("bluefin.public-media.freeTV.enabled",String(publicEnabled.current)).catch(()=>setStatus("This source setting could not be saved. It applies for this session."));
      },false,true)}
      {freeTVEnabled&&publicChannels.map(channel=><View key={channel.id} style={{marginVertical:12,padding:18,backgroundColor:palette.panel,borderRadius:14}}>
        <Text style={{color:palette.text,fontSize:26}}>{channel.name}</Text>
        <Text style={{color:palette.text,fontSize:20}}>{channel.description}</Text>
        {control('Watch '+channel.name,()=>playPublic(channel.id))}
        <Text style={{color:palette.muted,fontSize:18}}>{channel.credit}</Text>
        <Text selectable style={{color:palette.muted,fontSize:16}}>{channel.sourceUrl}</Text>
        <Text selectable style={{color:palette.muted,fontSize:16}}>{channel.licenseUrl}</Text>
      </View>)}
      {publicPrefsReady&&<PublicLiveDirectoryView client={publicClient.current} enabled={freeTVEnabled} palette={palette} onPlay={playDirectory}/>}
    </View>;
  }
  useEffect(() => {
    const resumeMesh = () => deviceConnectOpen.current
      ? deviceLinks.activate(connectAppearance.current) : deviceLinks.start(connectAppearance.current);
    if (AppState.currentState === 'active') {void resumeMesh();void resumeAccount().catch(error=>setStatus(String(error.message||error)));}
    const lifecycle = AppState.addEventListener('change', state => {
      active.current = state === 'active';
      if (active.current) {void resumeMesh();void resumeAccount().catch(error=>setStatus(String(error.message||error)));}
      else { setSigned(false);void deviceLinks.deactivate(); publicClient.current.cancel();browseController.current?.abort();++browseEpoch.current;void suspendAccount().catch(error=>setStatus(String(error.message||error))); void stop(); setPassword(''); }
    });
    const back = BackHandler.addEventListener('hardwareBackPress', () => {
      if (deviceConnectOpen.current) { closeDeviceConnect(); return true; }
      if (running.current) { void stop(); return true; }
      if (selection.current) { ++epoch.current; setSelected(null); return true; }
      const account = accountScreen.current;
      if (!account.signed && account.mode) {
        if (account.request) void cancelAccount().catch(() => {
          setStatus('Could not cancel sign-in. Try again when connected.');
        });
        setRequest(null); setPassword(''); setMode('');
        return true;
      }
      if (!account.signed && account.connected) {
        session.current = null; setConnected(null);
        return true;
      }
      return false;
    });
    const progress = setInterval(() => { const p = video.current; if (p && running.current && !publicOutput.current) void session.current?.report(p.currentTime,p.paused); },10000);
    const playbackClock=setInterval(()=>{const p=video.current;if(p&&running.current)setClock({position:Number.isFinite(p.currentTime)?p.currentTime:0,duration:Number.isFinite(p.duration)?p.duration:0});},500);
    const meshClock = setInterval(() => { if (active.current) void deviceLinks.refresh(); }, 1200);
    return () => { active.current=false;void deviceLinks.deactivate(); clearInterval(meshClock); browseController.current?.abort();++browseEpoch.current;lifecycle.remove(); back.remove(); clearInterval(progress);clearInterval(playbackClock);publicClient.current.cancel(); void suspendAccount().catch(()=>{}); void stop(); };
  },[]);
  function control(label: string, action: () => Promise<unknown>, first = false, catalogue=false) {
    return <Pressable key={label} accessible accessibilityRole="button" accessibilityLabel={label} hasTVPreferredFocus={first}
      onFocus={() => setFocused(label)} onPress={() => catalogue?browseAction(action):run(action)}
      style={{padding:16,margin:6,borderWidth:3,borderColor:focused === label ? palette.accent : palette.line,backgroundColor:focused === label ? palette.hover : palette.panel}}>
      <Text style={{color:palette.text,fontSize:22}}>{label}</Text></Pressable>;
  }
  function card(item:Item) {
    const progress=item.RunTimeTicks?Math.min(1,(item.UserData?.PlaybackPositionTicks||0)/item.RunTimeTicks):0;
    return <Pressable key={item.Id} accessible accessibilityRole="button" accessibilityLabel={item.Name}
      onFocus={()=>setFocused(item.Id)} onPress={()=>browseAction(()=>openItem(item))}
      style={{width:190,height:item.Type==='MusicAlbum'?190:285,margin:10,backgroundColor:palette.panel,borderRadius:14,overflow:'hidden',
       borderWidth:3,borderColor:focused===item.Id?palette.accent:palette.line}}>
      <AccountArtwork client={session.current} item={item}/>
      <View style={{position:'absolute',bottom:0,left:0,right:0,padding:12,backgroundColor:'#061727dd'}}>
        <Text numberOfLines={3} style={{color:'#CCD0D3',fontSize:20,fontWeight:'600'}}>{item.Name}</Text>
        {progress>0&&<View style={{height:4,backgroundColor:'#CCD0D3',marginTop:8}}><View style={{height:4,width:(progress*100+'%') as any,backgroundColor:'#8289A5'}}/></View>}
      </View>
    </Pressable>;
  }
  function cards(values:Item[]){return <View style={{flexDirection:'row',flexWrap:'wrap'}}>{values.map(card)}</View>;}
  function filterChoices(){
    if(!filterPanel)return null;const key=filterPanel;
    const values:{id:string;name:string}[]=key==='tag'?(facets?.tags||[]).map((tag:string)=>({id:tag,name:tag})):(key==='studioID'?facets?.studios:facets?.collections)||[];
    const title=key==='tag'?'Tag':key==='studioID'?'Studio':'Collection';
    return <View><Text style={{color:palette.text,fontSize:28}}>{title}</Text>
      {control('All '+title.toLowerCase()+'s',async()=>{setFilterPanel(null);await runSearch({...filters,[key]:''});},true,true)}
      {values.map(value=>control(value.name,async()=>{setFilterPanel(null);await runSearch({...filters,[key]:value.id});},false,true))}
      {!facets&&<Text style={{color:palette.muted}}>Loading your server’s refinements…</Text>}
      {facets?.partial&&<Text style={{color:palette.muted}}>Some refinements could not refresh.</Text>}
      {control('Back to search',async()=>{setFilterPanel(null);},false,true)}
    </View>;
  }
  function seek(delta: number) { if(publicKind.current==='live')return Promise.resolve();const p = video.current; if (p && Number.isFinite(p.duration)) p.currentTime = Math.max(0,Math.min(p.duration,p.currentTime+delta)); return Promise.resolve(); }
  const renderedPlayer = video.current;
  return <View style={{flex:1,backgroundColor:palette.background,padding:television?30:16}}>
    {!deviceConnect && <View style={{flexDirection:'row',justifyContent:'space-between',alignItems:'center'}}>
      <Pressable accessibilityRole="button" accessibilityLabel="Bluefin Connect" focusable
        onFocus={() => setFocused('Bluefin Connect')} onPress={showDeviceConnect}
        style={{flexDirection:'row',alignItems:'center',borderWidth:3,borderRadius:12,padding:6,
          borderColor:focused==='Bluefin Connect'?palette.accent:palette.background}}>
        <Image source={connectMark[appearance]} style={{width:60,height:60}} resizeMode="contain" />
        <Text style={{color:palette.text,fontSize:36,marginLeft:12}}>Bluefin</Text>
      </Pressable>
    </View>}
    <Text accessibilityLiveRegion="polite" style={{color:palette.text,fontSize:22}}>{status}</Text>
    {deviceConnect ? <DeviceConnectView palette={palette} appearance={appearance} connected={signed}
      onPlayAudio={playPeerAudio} onStopAudio={stopPeerAudio} onPauseAudio={setPeerPaused}
      onBack={closeDeviceConnect} onAccount={() => {
        closeDeviceConnect();
        if (!signed) setGuestConnect(true);
        setUtility('account');
      }}/> : !signed&&!guestConnect ? publicView() : !signed ? <ScrollView>
      {control('Browse Bluefin',async()=>{setGuestConnect(false);setMode('');setPassword('');},false,true)}
      <Text style={{color:palette.text,fontSize:28}}>Connect your library</Text>
      <Text style={{color:palette.muted,fontSize:20}}>Use a device connection code from a signed-in Bluefin app, or ask that app to approve this TV.</Text>
      <TextInput accessibilityLabel="Bluefin library connection code" value={base} onChangeText={setBase} autoCapitalize="none" autoCorrect={false}
        maxLength={3072} placeholder="MC1-…" selectionColor={palette.accent} placeholderTextColor={palette.muted}
        style={{color:palette.text,backgroundColor:palette.panel,padding:16,borderWidth:1,borderColor:palette.line}}/>
      {control('Connect with code',connectServer,true)}
      {control('Ask another Bluefin app to approve',beginDevice)}
      {control('Resume saved connection',resumeAccount)}
      {!!request && <>
        <Text selectable style={{color:palette.text,fontSize:20}}>{request.code}</Text>
        {!!request.image&&<Image source={{uri:request.image}} resizeMode="contain" style={{width:320,height:320}} accessibilityLabel="Approve this TV in Bluefin"/>}
        {control('Check approval',finishDevice)}
      </>}
      {!!connected&&connected.kind==='pairing'&&control('Continue saved connection',async()=>{const client=accountClient();await applyAccount(await client.proceed(),client);})}
      {control('Cancel saved connection',cancelAccount,false,true)}
    </ScrollView> : utility==='connectedDevice'?<ConnectedLibraryDeviceView palette={palette} onBack={()=>setUtility('account')}/>:utility==='public'?<View style={{flex:1}}>{control('Back to your connected library',async()=>{setUtility(null);},false,true)}{publicView()}</View>:<ScrollView>
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>
        {categories.map((name:string)=>control(name,()=>chooseCategory(name),name===category,true))}
      </View>
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>
        {control('Search',openSearch,false,true)}{control('Collections',openCollections,false,true)}
        {control('Free libraries & public Sports',async()=>{setPublicSection('Home');setUtility('public');},false,true)}
        {control('Account',async()=>{browseController.current?.abort();++browseEpoch.current;setUtility('account');setSelected(null);setFilterPanel(null);},false,true)}
      </View>
      {selected ? <View><Text style={{color:palette.text,fontSize:28}}>{selected.Name}</Text><Text style={{color:palette.text,fontSize:22}}>{selected.Overview}</Text>
        {['TvChannel','LiveTvChannel','Program','LiveTvProgram'].includes(selected.Type)?
          <Text style={{color:palette.muted}}>Live guide information. Use the server’s admitted live playback client to watch this channel.</Text>:
          control(selected.IsFolder||['Series','Season','MusicAlbum','MusicArtist','Playlist','BoxSet','CollectionFolder'].includes(selected.Type)?'Browse':'Play',async()=>{
           if(selected.IsFolder||['Series','Season','MusicAlbum','MusicArtist','Playlist','BoxSet','CollectionFolder'].includes(selected.Type)){
            const parent=selected.Id.replace(/-/g,''),kind=selected.Type,request=browseRequest(),result=await request.client.children(parent,request.signal,kind);
            if(request.current()){const values:Item[]=result.Items||[];setItems(values);setCategoryPage({type:kind,parent,next:values.length,total:Number(result.TotalRecordCount)||values.length});setSelected(null);setUtility('collections');}
           }else await play(selected);
          })}
        {(selected.MediaStreams||[]).filter(track=>track.Type==='Audio'||track.Type==='Subtitle').slice(0,32).map(track=>control('Source '+track.Type+': '+(track.DisplayTitle||track.Index),()=>play(selected,Math.round((video.current?.currentTime||0)*10000000),track.Type==='Audio'?{audio:track.Index}:{subtitle:track.Index})))}
        {selected.Type==='Audio'&&control('Add to TV queue',async()=>{setQueue(previous=>previous.length<200?[...previous,selected]:previous);})}
        {control('Back',async()=>{setSelected(null);},false,true)}
      </View>:utility==='account'?<View>
        <Text style={{color:palette.text,fontSize:28}}>Library account</Text>
        <Text style={{color:palette.muted}}>Signing out closes library access. Direct device links and their sharing permissions are managed separately in Connect.</Text>
        {control('Connected library device',async()=>setUtility('connectedDevice'))}
        {control('Load account queue',async()=>{const request=browseRequest(),result=await request.client.loadQueue();const songs:Item[]=[];
          for(const key of result.queue.itemIds){if(!request.current())return;songs.push(await request.client.item(key.replace(/-/g,''),request.signal));}
          if(request.current()){queueRevision.current=result.revision;setQueue(songs);}})}
        {control('Save account queue',async()=>{if(queueRevision.current===null)throw Error('Load queue first');const result=await session.current!.saveQueue(queue.map(item=>item.Id.replace(/-/g,'')),queueRevision.current);queueRevision.current=result.revision;setStatus('Account queue saved.');})}
        {control('Clear TV queue',async()=>{setQueue([]);})}
        {queue.map((song,index)=>control('Queue '+(index+1)+': '+song.Name,()=>play(song)))}
        {control('Sign out of library',async()=>{++accountLifecycle.current;publicClient.current.cancel();browseController.current?.abort();++browseEpoch.current;const cleanup=stop(),retirement=session.current!.logout();
          setSigned(false);setPublicSection('Home');setGuestConnect(false);setConnected(null);setMode('');setItems([]);setSelected(null);setQueue([]);setGuide([]);setShelves([]);setFeatured(null);setSports([]);setPages([]);setFacets(null);setUtility(null);queueRevision.current=null;const [decoder,account]=await Promise.allSettled([cleanup,retirement]);if(account.status==='rejected')throw account.reason;if(decoder.status==='rejected')throw decoder.reason;},false,true)}
      </View>:utility==='search'?<View>
        {filterPanel?filterChoices():<>
          <TextInput accessibilityLabel="Search all media" value={term} onChangeText={setTerm} maxLength={128}
            onSubmitEditing={()=>browseAction(()=>runSearch())} selectionColor={palette.accent} placeholderTextColor={palette.muted}
            style={{color:palette.text,backgroundColor:palette.panel,padding:16,borderWidth:1,borderColor:palette.line}}/>
          {control('Search all media',()=>runSearch(),false,true)}
          <View style={{flexDirection:'row',flexWrap:'wrap'}}>{searchScopes.map(([scope,title]:string[])=>control(title,()=>runSearch({...filters,scope}),false,true))}</View>
          <View style={{flexDirection:'row',flexWrap:'wrap'}}>
            {control('Studio'+(filters.studioID?' selected':''),()=>openFilter('studioID'),false,true)}
            {control('Tag'+(filters.tag?': '+filters.tag:''),()=>openFilter('tag'),false,true)}
            {control('Collection'+(filters.collectionID?' selected':''),()=>openFilter('collectionID'),false,true)}
            {(filters.studioID||filters.tag||filters.collectionID)&&control('Clear refinements',()=>runSearch({scope:filters.scope}),false,true)}
          </View>
          <Text style={{color:palette.muted,fontSize:20}}>Studios, tags, and collections come from your server. Its tags can identify services or custom groups. Refinements search your library’s metadata.</Text>
          {facets?.truncated&&<Text style={{color:palette.muted}}>Open Collections to browse groups beyond this menu.</Text>}
          {pages.map(page=><View key={page.lane}><Text style={{color:palette.text,fontSize:28}}>{{library:'Your library',artists:'Artists',programmes:'On now and upcoming',channels:'Channels'}[page.lane as 'library']}</Text>
            {cards(page.items)}{page.next<page.total&&control('More '+page.lane+' results',()=>moreSearch(page),false,true)}</View>)}
        </>}
      </View>:utility==='collections'?<View><Text style={{color:palette.text,fontSize:28}}>Collections</Text>{cards(items)}{categoryPage&&categoryPage.next<categoryPage.total&&control('More titles',moreCategory,false,true)}</View>:<>
        {category==='Home'?<View>
          {featured&&<View style={{height:380,borderRadius:20,overflow:'hidden',backgroundColor:palette.panel,marginVertical:20}}>
            <AccountArtwork client={session.current} item={featured} backdrop/>
            <View style={{position:'absolute',bottom:0,left:0,right:0,padding:24,backgroundColor:'#061727cc'}}>
              <Text style={{color:'#CCD0D3',fontSize:18}}>FEATURED</Text><Text style={{color:'#CCD0D3',fontSize:40}}>{featured.Name}</Text>
              <View style={{flexDirection:'row',flexWrap:'wrap'}}>
                {['Movie','Episode','Audio'].includes(featured.Type)&&control(featured.UserData?.PlaybackPositionTicks?'Resume':'Play',()=>play(featured,featured.UserData?.PlaybackPositionTicks||0))}
                {control('Details',()=>openItem(featured),false,true)}
              </View>
            </View>
          </View>}
          {shelves.map((shelf,index)=><View key={shelf.title+index}><Text style={{color:palette.text,fontSize:28,marginTop:20}}>{shelf.title}</Text><ScrollView horizontal>{shelf.items.map(card)}</ScrollView></View>)}
          {!shelves.length&&<Text style={{color:palette.muted}}>Open Collections to browse the titles available to your account.</Text>}
        </View>:<View>
          <Text style={{color:palette.text,fontSize:28}}>{category}</Text>
          {category==='Live TV'&&freeTV()}
          {category==='Sports'&&control('Explore all sports and leagues', async()=>{setPublicSection('Sports');setUtility('public');},false,true)}
          {category==='Sports'&&sports.map((game,index)=><View key={index} style={{padding:20,marginVertical:10,backgroundColor:palette.panel,borderRadius:14}}>
            <Text style={{color:palette.text,fontSize:26}}>{game.event?.name||game.title||game.native_title||'Sports broadcast'}</Text>
            {(game.event?.competitors||[]).map((team:any,index:number)=><Text key={index} style={{color:palette.text,fontSize:22}}>{team.name||team.abbreviation} {team.score}</Text>)}
            <Text style={{color:palette.muted,fontSize:20}}>{game.event?.detail}</Text>
          </View>)}
          {cards(items)}{categoryPage&&categoryPage.next<categoryPage.total&&control('More titles',moreCategory,false,true)}
        </View>}
      </>}
    </ScrollView>}

    {playing && !playerExpanded && !deviceConnect && control('Now Playing',async()=>{setPlayerExpanded(true);})}
    {playing && renderedPlayer ? <View accessibilityViewIsModal={playerExpanded} style={playerExpanded?{position:'absolute',top:0,bottom:0,left:0,right:0,zIndex:10,backgroundColor:palette.background,padding:television?24:12}:{position:'absolute',width:1,height:1,opacity:0}}>
      <View style={{flexDirection:'row',justifyContent:'space-between'}}>{control('Done',async()=>setPlayerExpanded(false))}<Text style={{color:palette.text,fontSize:26}}>Now Playing</Text>{control('Stop',stop)}</View>
      <View style={{flex:1}}><KeplerVideoSurfaceView style={{flex:1}} onSurfaceViewCreated={handle=>renderedPlayer.setSurfaceHandle(handle)} onSurfaceViewDestroyed={handle=>renderedPlayer.clearSurfaceHandle(handle)}/>
        {publicNow&&['audio','audiobook'].includes(publicNow.item.kind)&&<View style={{position:'absolute',top:0,bottom:0,left:0,right:0,backgroundColor:palette.background,alignItems:'center',justifyContent:'center'}}>
          {publicNow.item.artwork?.url&&<Image source={{uri:publicNow.item.artwork.url}} resizeMode="contain" style={{width:'70%',height:'65%'}}/>}
          <Text style={{color:palette.text,fontSize:30,textAlign:'center'}}>{publicNow.item.title}</Text><Text style={{color:palette.muted,fontSize:22}}>{publicNow.item.creator}</Text>
        </View>}
      </View>
      {publicNow&&<><Text style={{color:palette.text,fontSize:25}}>{publicNow.item.title}</Text><Text style={{color:palette.muted,fontSize:17}}>{publicNow.item.attribution}</Text></>}
      {publicKind.current!=='live'&&<Text accessibilityLabel="Playback elapsed time" style={{color:palette.muted,fontSize:20}}>{Math.floor(clock.position/60)}:{String(Math.floor(clock.position%60)).padStart(2,'0')} / {Math.floor(clock.duration/60)}:{String(Math.floor(clock.duration%60)).padStart(2,'0')}</Text>}
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>
        {publicNow&&control('Previous chapter',()=>publicStep(-1))}
        {control('Play / pause',async()=>{const p=video.current;if(p){if(p.paused)await p.play();else p.pause();}})}
        {publicKind.current!=='live'&&<>{control('Back 10 seconds',()=>seek(-10))}{control('Forward 30 seconds',()=>seek(30))}</>}
        {publicNow&&control('Next chapter',()=>publicStep(1))}
        {publicNow&&control('Playing Next',async()=>setQueuePanel(value=>!value))}
      </View>
      {publicNow&&queuePanel&&<FlatList style={{maxHeight:Math.max(120,dimensions.height*.35)}} data={publicNow.items} keyExtractor={(item:any)=>item.sourceId+'/'+item.id} initialNumToRender={10} windowSize={5} renderItem={({item,index})=>control((index===publicNow.index?'Playing: ':'')+(index+1)+'. '+item.title,()=>playPublicLibrary(item,publicNow.items,publicNow.parent,index))}/>}
    </View> : null}
  </View>;
}
