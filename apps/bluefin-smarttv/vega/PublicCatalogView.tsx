import React, {useEffect, useRef, useState} from 'react';
import {AppState, BackHandler, FlatList, Image, Linking, Pressable, ScrollView, Text, TextInput, useWindowDimensions, View} from 'react-native';
import {bookSections, followingPage, leagues, loadCatalogPages, pageWindow, publicURL} from './public-client.mjs';
import youtube from './youtube-catalog.cjs';
import sports from './sports-presentation.cjs';
import {SportsDiscoveryView} from './SportsDiscoveryView';

type Palette = {background:string;panel:string;hover:string;text:string;muted:string;accent:string;line:string};
type Props = {client:any;palette:Palette;onPlay:(item:any,queue:any[],parent:any|null)=>Promise<void>;onYouTubeOpen:(url:string,current:()=>boolean)=>Promise<void>;onConnect:()=>void;freeTV:()=>React.ReactNode;playing:boolean;initialSection?:string;onConnectedSports?:()=>Promise<void>};
const categories=['Home','TV Shows','Movies','Music','Sports','Live TV','Search','Libraries & sources'];
const utcDay=()=>new Date().toISOString().slice(0,10);
const readable=(item:any)=>!item.hasChildren&&(item.kind==='book'&&item.permittedActions.includes('read')||item.kind==='image'&&item.permittedActions.includes('download'));
const scope=(item:any,section:string)=>section==='Home'||section==='Search'||section==='Music'&&['audio','audiobook','musicVideo'].includes(item.kind)||section==='Movies'&&item.kind==='movie'||section==='TV Shows'&&item.kind==='episode';

export function PublicCatalogView({client,palette,onPlay,onYouTubeOpen,onConnect,freeTV,playing,initialSection = 'Home',onConnectedSports}:Props){
  const dimensions=useWindowDimensions(),television=dimensions.width>dimensions.height;
  const [revision,setRevision]=useState(0),[section,setSection]=useState(initialSection),[route,setRoute]=useState<any>({kind:'home'});
  const [rows,setRows]=useState<any[]>([]),[busy,setBusy]=useState(false),[problem,setProblem]=useState(''),[focused,setFocused]=useState('');
  const [youtubeInput,setYouTubeInput]=useState('');
  const [foreground,setForeground]=useState(AppState.currentState==='active'),[gameRefresh,setGameRefresh]=useState(0);
  const [query,setQuery]=useState(''),[country,setCountry]=useState(''),[kind,setKind]=useState('rss'),[url,setURL]=useState(''),[title,setTitle]=useState('');
  const discoveryBack = useRef<(() => boolean) | null>(null);
  const [sportsMode, setSportsMode] = useState<'discover'|'leagues'>('discover');
  const [league,setLeague]=useState(client.preferences().league),[date,setDate]=useState(utcDay()),[dateDraft,setDateDraft]=useState(utcDay()),[sportsTab,setSportsTab]=useState('Scores');
  const [scoreboard,setScoreboard]=useState<any>(null),[standings,setStandings]=useState<any>(null),[game,setGame]=useState<any>(null),[gameTab,setGameTab]=useState('Summary'),[playLimit,setPlayLimit]=useState(80);
  const routeRef=useRef(route),sectionRef=useRef(section),playingRef=useRef(playing),gameRef=useRef(game),mounted=useRef(true),serial=useRef(0),loading=useRef(false);
  const request=useRef<AbortController|null>(null),history=useRef<any[]>([]);
  const bookScroll=useRef<ScrollView|null>(null),bookOffset=useRef(0),bookHeight=useRef(300);
  routeRef.current=route;sectionRef.current=section;playingRef.current=playing;gameRef.current=game;
  const preferences=client.preferences();
  useEffect(()=>client.subscribe(()=>{setRevision((value:number)=>value+1);setCountry(client.preferences().country==='unselected'?'':client.preferences().country);}),[client]);
  useEffect(()=>{mounted.current=true;setCountry(preferences.country==='unselected'?'':preferences.country);return()=>{mounted.current=false;request.current?.abort();};},[]);
  useEffect(()=>{
    const current=routeRef.current;
    if(current.kind==='reader'){
      request.current?.abort();++serial.current;setRoute({kind:'detail',item:current.item});setBusy(false);
    }else if(current.kind==='youtube'){
      request.current?.abort();++serial.current;loading.current=false;setBusy(false);setRows([]);
      setRoute({...current,window:youtube.window(current.window.source),scope:null});
      setProblem('Source settings changed. Review this source and refresh.');
    }
  },[revision]);
  useEffect(()=>{
    const subscription=AppState.addEventListener('change',state=>{
      setForeground(state==='active');
      if(state!=='active'&&routeRef.current.kind==='reader'){
        request.current?.abort();++serial.current;setRoute({kind:'detail',item:routeRef.current.item});setBusy(false);
      }
      else if(state!=='active'&&routeRef.current.kind==='youtube'){
        const current=routeRef.current;request.current?.abort();++serial.current;loading.current=false;
        setRows([]);setBusy(false);setRoute({...current,window:youtube.window(current.window.source),scope:null});
        setProblem('Return to Bluefin and refresh this YouTube source.');
      }
    });
    return()=>subscription.remove();
  },[]);
  function begin(){
    request.current?.abort();const controller=new AbortController();request.current=controller;
    const own=++serial.current;return {signal:controller.signal,cancel:()=>controller.abort(),current:()=>mounted.current&&own===serial.current&&!controller.signal.aborted};
  }
  async function action(fn:()=>Promise<unknown>){
    try{setProblem('');await fn();}catch(error){if(mounted.current&&(error as any)?.name!=='AbortError')setProblem(error instanceof Error?error.message:'This public action could not complete.');}
  }
  function control(label:string,fn:()=>void,checked?:boolean){
    return <Pressable key={label} accessible accessibilityLabel={label} accessibilityRole={checked===undefined?'button':'checkbox'}
      accessibilityState={checked===undefined?undefined:{checked}} onFocus={()=>setFocused(label)} onPress={fn}
      style={{padding:14,margin:5,borderWidth:2,borderColor:focused===label?palette.accent:palette.line,backgroundColor:checked||focused===label?palette.hover:palette.panel,borderRadius:10}}>
      <Text style={{color:palette.text,fontSize:television?21:18}}>{label}</Text>
    </Pressable>;
  }
  function textInput(label:string,value:string,update:(value:string)=>void,maxLength:number,onSubmit?:()=>void){
    return <TextInput accessibilityLabel={label} placeholder={label} value={value} onChangeText={update} maxLength={maxLength}
      autoCapitalize="none" selectionColor={palette.accent} placeholderTextColor={palette.muted} onSubmitEditing={onSubmit}
      style={{color:palette.text,backgroundColor:palette.panel,padding:14,marginVertical:8,borderWidth:1,borderColor:palette.line,fontSize:20}}/>;
  }
  function remember(){
    if(history.current.length>=16)history.current.shift();
    history.current.push({route:routeRef.current,section:sectionRef.current,rows});
  }
  function back(){
    if(routeRef.current.kind==='youtube'){request.current?.abort();++serial.current;loading.current=false;setBusy(false);}
    if(routeRef.current.kind==='reader'){
      const item=routeRef.current.item,previous=history.current.pop();request.current?.abort();++serial.current;setBusy(false);
      setRoute(previous?.route||{kind:'detail',item});if(previous){setSection(previous.section);setRows(previous.rows);}return true;
    }
    if(playingRef.current)return false;
    if(sectionRef.current==='Sports'&&discoveryBack.current?.())return true;
    if(game){request.current?.abort();++serial.current;setBusy(false);setGame(null);return true;}
    const previous=history.current.pop();
    if(previous){request.current?.abort();++serial.current;setRoute(previous.route);setSection(previous.section);setRows(previous.rows);return true;}
    if(routeRef.current.kind!=='home'||sectionRef.current!=='Home'){navigate('Home');return true;}
    return false;
  }
  useEffect(()=>{const subscription=BackHandler.addEventListener('hardwareBackPress',back);return()=>subscription.remove();},[route,section,game,rows]);
  function navigate(next:string){
    request.current?.abort();++serial.current;loading.current=false;history.current=[];setSection(next);setGame(null);setRows([]);setProblem('');
    if(next==='Sports')setSportsMode('discover');
    setRoute({kind:next==='Search'?'search':next==='Libraries & sources'?'sources':'home'});
  }
  useEffect(()=>{
    if(!client.ready||route.kind!=='home'||!['Home','TV Shows','Movies','Music'].includes(section))return;
    const owner=begin();setBusy(true);
    void (async()=>{
      const values:any[]=[];
      for(const source of client.sources()){
        if(!owner.current())return;
        if(!client.enabled(source.id)||source.id.startsWith('custom-'))continue;
        try{
          const page=await client.browse(source.id,{},owner.signal);
          values.push(...page.items.filter((item:any)=>client.visible(item)&&scope(item,section)));
          if(owner.current())setRows(values.slice(0,200));
        }catch(error){if((error as any)?.name==='AbortError')throw error;if(owner.current())setProblem('Some sources could not refresh. Other available titles remain below.');}
      }
      if(owner.current())setRows(values.slice(0,200));
    })().catch(error=>{if(owner.current())setProblem(error.message);}).finally(()=>{if(owner.current())setBusy(false);});
    return()=>owner.cancel();
  },[section,route.kind,revision,client.ready]);
  async function browse(sourceId:string,extra:any={}){
    const youtubeSource=client.youtubeSource(sourceId);
    if(youtubeSource){
      if(extra.query)throw Error('YouTube browsing preserves the channel or playlist order. Browse without a search term.');
      await openYouTube(youtubeSource,sourceId);return;
    }
    remember();const window=pageWindow();const next={kind:'browse',sourceId,extra,window};routeRef.current=next;setRoute(next);setRows([]);
    await loadPage(next,0);
  }
  async function loadPage(view:any,index:number){
    if(loading.current||routeRef.current!==view)return;
    const owner=begin();loading.current=true;setBusy(true);
    try{
      await loadCatalogPages(view.window,index,
        (cursor:string|null)=>client.browse(view.sourceId,{...view.extra,...(cursor?{cursor}:{})},owner.signal),
        ()=>owner.current()&&routeRef.current===view,
        ()=>setRows(view.window.pages.flatMap((page:any)=>page.items).filter((item:any)=>client.visible(item))));
    }finally{if(request.current?.signal===owner.signal){loading.current=false;if(mounted.current)setBusy(false);}}
  }
  function nextPage(){
    const view=routeRef.current;if(view.kind!=='browse'||loading.current||view.window.error)return;
    const last=view.window.pages.at(-1),next=last&&followingPage(view.window,last.index);
    if(next)void action(()=>loadPage(view,next.index));
  }
  function previousPage(){
    const view=routeRef.current;if(view.kind!=='browse'||loading.current||view.window.error)return;
    const first=view.window.pages[0];if(first?.index>0)void action(()=>loadPage(view,first.index-1));
  }
  function retryPage(){
    const view=routeRef.current;if(view.kind==='browse')void action(()=>loadPage(view,view.window.retryIndex));
  }
  function refreshSource(){
    const view=routeRef.current;if(view.kind!=='browse'||loading.current)return;
    view.window=pageWindow();setRows([]);void action(()=>loadPage(view,0));
  }
  async function openYouTube(input:string,sourceId:string|null=null,refresh=false){
    const scope=client.youtubeScope(input,sourceId);
    if(!refresh)remember();
    request.current?.abort();++serial.current;loading.current=false;
    const view={kind:'youtube',input:scope.source.watchUrl,sourceId,scope,window:youtube.window(scope.source)};
    routeRef.current=view;setRoute(view);setRows([]);setProblem('');
    await loadYouTube(view,view.window.known[0]);
  }
  async function loadYouTube(view:any,point:any){
    if(loading.current||routeRef.current!==view)return;
    if(!view.scope?.current())throw Error('The YouTube source changed. Review its settings and refresh.');
    const owner=begin();loading.current=true;view.failure='';setBusy(true);setProblem('');
    try{
      const current=()=>owner.current()&&view.scope.current()&&routeRef.current===view;
      const page=await youtube.load(view.window,point,(cursor:string|null)=>client.youtubeBrowse(view.input,cursor,view.sourceId,owner.signal),
        current,()=>{if(current())setRows(youtube.rows(view.window));});
      if(current()&&page.availability!=='ready')throw Error(youtube.message(page.availability));
    }catch(error){if(owner.current())view.failure=error instanceof Error?error.message:'YouTube could not load this page.';throw error;}
    finally{if(owner.current()){loading.current=false;setBusy(false);}}
  }
  function nextYouTube(){
    const view=routeRef.current;if(view.kind!=='youtube'||loading.current||view.failure||problem)return;
    const point=youtube.next(view.window);if(point)void action(()=>loadYouTube(view,point));
  }
  function previousYouTube(){
    const view=routeRef.current;if(view.kind!=='youtube'||loading.current||view.failure||problem)return;
    const point=youtube.earlier(view.window);if(point)void action(()=>loadYouTube(view,point));
  }
  async function youtubeHandoff(url:string){
    const view=routeRef.current;
    if(view.kind!=='youtube'||!view.scope?.current()||AppState.currentState!=='active')throw Error('Review this source and refresh before opening YouTube.');
    await onYouTubeOpen(url,()=>mounted.current&&routeRef.current===view&&view.scope?.current()&&AppState.currentState==='active');
  }
  function youtubeContent(){
    const valid=route.scope?.current()&&AppState.currentState==='active',values=valid?rows:[];
    const header=<View>
      <Text style={{color:palette.text,fontSize:30}}>{route.window.source.kind==='playlist'?'YouTube playlist':'YouTube channel'}</Text>
      <Text style={{color:palette.muted,fontSize:20}}>Public titles in YouTube order. Video playback opens in the official YouTube app or page.</Text>
      {control('Back',back)}
      {control('Refresh YouTube source',()=>void action(()=>openYouTube(route.input,route.sourceId,true)))}
      {valid&&control('Open original YouTube source',()=>void action(()=>youtubeHandoff(route.window.source.watchUrl)))}
      <Text style={{color:palette.muted,fontSize:17}}>Bluefin uses YouTube API Services for public metadata without sending a Bluefin account. Opening the official app or page uses YouTube’s terms and Google’s privacy policy.</Text>
      {control('YouTube Terms of Service',()=>void action(()=>Linking.openURL('https://www.youtube.com/t/terms')))}
      {control('Google Privacy Policy',()=>void action(()=>Linking.openURL('https://policies.google.com/privacy')))}
      {!valid&&<Text style={{color:palette.text,fontSize:20}}>This source, account or foreground view changed. Enable the source and refresh to continue.</Text>}
      {values.length>0&&<Text accessibilityLabel="YouTube catalog range" style={{color:palette.muted,fontSize:20}}>
        Showing videos {values[0].number}–{values[values.length-1].number} in YouTube order.
      </Text>}
      {valid&&youtube.earlier(route.window)&&control('Earlier YouTube videos',previousYouTube)}
    </View>;
    return <FlatList data={values} keyExtractor={(entry:any)=>entry.key} initialNumToRender={8} maxToRenderPerBatch={8}
      windowSize={5} removeClippedSubviews maintainVisibleContentPosition={{minIndexForVisible:0}}
      ListHeaderComponent={header} onEndReached={valid?nextYouTube:undefined} onEndReachedThreshold={0.7}
      onScroll={valid?event=>{if(event.nativeEvent.contentOffset.y<80)previousYouTube();}:undefined} scrollEventThrottle={120}
      renderItem={({item:entry}:any)=><View style={{padding:12,marginVertical:6,borderWidth:1,borderColor:palette.line}}>
        <Text style={{color:palette.text,fontSize:television?25:21}}>{entry.number}. {entry.value.title}</Text>
        {control('Open on YouTube: '+entry.value.title,()=>void action(()=>youtubeHandoff(entry.value.selection.watchUrl)))}
      </View>}
      ListEmptyComponent={!busy?<Text style={{color:palette.muted,fontSize:20}}>No public videos are loaded in this view.</Text>:null}
      ListFooterComponent={<View>{busy&&<Text style={{color:palette.muted}}>Loading YouTube videos…</Text>}
        {valid&&youtube.next(route.window)&&control('More YouTube videos',()=>void action(()=>loadYouTube(route,youtube.next(route.window))))}
        {valid&&!!problem&&control('Retry YouTube page',()=>void action(()=>loadYouTube(route,youtube.next(route.window)||route.window.known[0])))}
      </View>}/>;
  }
  async function openItem(item:any){
    if(!client.visible(item))throw Error('This title is no longer available.');
    remember();request.current?.abort();++serial.current;setRoute({kind:'detail',item});setProblem('');
  }
  async function search(){
    const text=query.trim();setRoute({kind:'search',queried:!!text});setRows([]);if(!text)return;
    const owner=begin();setBusy(true);const found:any[]=[];let failures=0;
    try{
      for(const source of client.sources()){
        if(!client.enabled(source.id)||!source.supportsSearch)continue;
        try{const page=await client.browse(source.id,{query:text},owner.signal);found.push(...page.items.filter((item:any)=>client.visible(item)));}
        catch(error){if((error as any)?.name==='AbortError')throw error;failures++;}
        if(!owner.current())return;setRows(found.slice(0,200));
      }
      if(owner.current()&&failures)setProblem('Some public sources could not refresh. Their source pages offer a retry.');
    }finally{if(owner.current())setBusy(false);}
  }
  async function play(item:any){
    const queue=item.hasChildren&&item.kind==='audiobook'?await client.chapters(item):[item];
    if(!queue.length)throw Error('This book has no available chapters.');
    await onPlay(queue[0],queue,item.hasChildren?item:null);
  }
  async function readBook(item:any,retry=false){
    if(!client.visible(item))throw Error('This book is no longer available.');
    if(!retry)remember();bookOffset.current=0;const owner=begin();setRoute({kind:'reader',item,page:0});setBusy(true);setProblem('');
    try{
      const value=await client.readResource(item,item.kind==='image'?'download':'read',owner.signal);
      if(owner.current()&&client.visible(item))setRoute({kind:'reader',item:value.item,book:value,sections:value.mimeType==='text/plain'?bookSections(value.text):null,page:0});
    }finally{if(owner.current())setBusy(false);}
  }
  function bookReader(){
    const item=route.item;
    if(!client.visible(item))return <View><Text style={{color:palette.text}}>This book is no longer available.</Text>{control('Back to book',back)}</View>;
    if(!route.book)return <View><Text style={{color:palette.text,fontSize:26}}>{item.title}</Text>
      <Text style={{color:palette.muted,fontSize:20}}>{busy?'Loading the complete resource…':'The book did not load. Open the source or retry.'}</Text>
      {control('Retry book',()=>void action(()=>readBook(item,true)))}{control('Back to book',back)}</View>;
    if(route.book.mimeType.startsWith('image/')){
      const selection=route,own=serial.current;
      return <View style={{flex:1}}>
        <Text style={{color:palette.text,fontSize:28}}>{item.title}</Text>
        <Text style={{color:palette.muted,fontSize:18}}>{item.attribution}</Text>
        {route.imageError?<View>
          <Text accessibilityLiveRegion="polite" style={{color:palette.text,fontSize:20}}>This TV could not display the complete image. Retry it or open the original source.</Text>
          {control('Retry image',()=>void action(()=>readBook(item,true)))}
        </View>:<Image source={{uri:route.book.dataUrl}} resizeMode="contain" accessibilityLabel={item.title} style={{flex:1,width:'100%',minHeight:240}}
          onError={()=>{if(mounted.current&&own===serial.current&&routeRef.current===selection&&client.visible(item))setRoute({...selection,imageError:true});}}/>}
        {control('Open original image',()=>void action(()=>Linking.openURL(publicURL(item.sourceUrl).href)))}
        {control('Back to title',back)}
      </View>;
    }
    if(route.book.mimeType==='application/pdf')return <View>
      <Text style={{color:palette.text,fontSize:26}}>{item.title}</Text>
      <Text style={{color:palette.muted,fontSize:20}}>This complete PDF is available at its publisher. This TV has no built-in PDF renderer.</Text>
      {control('Open publisher',()=>void action(()=>Linking.openURL(publicURL(item.sourceUrl).href)))}{control('Back to title',back)}
    </View>;
    const pages=route.sections as string[],page=route.page as number;
    function changePage(delta:number){bookOffset.current=0;setRoute({...route,page:Math.max(0,Math.min(page+delta,pages.length-1))});bookScroll.current?.scrollTo({y:0,animated:false});}
    function scroll(delta:number){bookOffset.current=Math.max(0,bookOffset.current+delta*Math.max(200,bookHeight.current*.75));bookScroll.current?.scrollTo({y:bookOffset.current,animated:true});}
    return <View style={{flex:1}}>
      <Text style={{color:palette.text,fontSize:28}}>{item.title}</Text>
      <Text style={{color:palette.muted,fontSize:16}}>{item.attribution}</Text>
      <Text style={{color:palette.muted,fontSize:18}}>Section {page+1} of {pages.length} · Complete text</Text>
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>
        {control('Back to book',back)}{page>0&&control('Previous section',()=>changePage(-1))}
        {control('Scroll text up',()=>scroll(-1))}{control('Scroll text down',()=>scroll(1))}
        {page+1<pages.length&&control('Next section',()=>changePage(1))}
      </View>
      <ScrollView key={page} ref={bookScroll} style={{flex:1,padding:16,borderWidth:1,borderColor:palette.line}}
        onLayout={event=>{bookHeight.current=event.nativeEvent.layout.height;}}
        onScroll={event=>{bookOffset.current=event.nativeEvent.contentOffset.y;}} scrollEventThrottle={100}>
        <Text selectable accessibilityLabel="Book text" style={{color:palette.text,fontSize:television?24:21,lineHeight:television?36:32}}>{pages[page]}</Text>
      </ScrollView>
    </View>;
  }
  function itemCard(item:any){
    return <Pressable key={item.sourceId+'/'+item.id} accessibilityRole="button" accessibilityLabel={item.title}
      onFocus={()=>setFocused(item.sourceId+'/'+item.id)} onPress={()=>void action(()=>openItem(item))}
      style={{flexDirection:'row',padding:14,marginVertical:6,borderWidth:2,borderRadius:12,borderColor:focused===item.sourceId+'/'+item.id?palette.accent:palette.line,backgroundColor:palette.panel}}>
      {item.artwork?.url&&<Image source={{uri:item.artwork.url}} resizeMode="cover" style={{width:television?140:90,height:television?100:90,marginRight:16,borderRadius:8}}/>}
      <View style={{flex:1}}><Text style={{color:palette.text,fontSize:television?25:21,fontWeight:'600'}}>{item.title}</Text>
        <Text style={{color:palette.muted,fontSize:18}}>{item.creator}</Text>
        <Text numberOfLines={2} style={{color:palette.muted,fontSize:16}}>{item.license?.label||item.license?.name}</Text>
      </View>
    </Pressable>;
  }
  async function refreshSports(signal:AbortSignal){
    if(sportsTab==='Standings'){
      const feed=await client.sports('publicSportsStandings',{league},signal);
      if(!signal.aborted&&AppState.currentState==='active')setStandings(feed);
    }else{
      const feed=await client.sports('publicSportsScoreboard',{league,date},signal);
      if(!signal.aborted&&AppState.currentState==='active')setScoreboard(feed);
    }
  }
  useEffect(()=>{
    if(section!=='Sports'||sportsMode!=='leagues'||route.kind!=='home'||game)return;
    const owner=begin();let waiting=false;
    const update=async()=>{if(waiting||!owner.current()||AppState.currentState!=='active')return;waiting=true;setBusy(true);
      try{await refreshSports(owner.signal);if(owner.current())setProblem('');}
      catch(error){if(owner.current())setProblem(error instanceof Error?error.message:'Sports could not refresh.');}
      finally{waiting=false;if(owner.current())setBusy(false);}};
    void update();
    const timer=setInterval(()=>{if(date===utcDay()||scoreboard?.events?.some((event:any)=>event.status?.state==='in'))void update();},30000);
    return()=>{clearInterval(timer);owner.cancel();};
  },[section,sportsMode,route.kind,league,date,sportsTab,game]);
  async function openGame(event:any){
    const owner=begin();setBusy(true);const selected={id:event.id,league,name:event.name,shortName:event.shortName??null,date:event.date??null,
      homeId:String(event.home?.id||''),awayId:String(event.away?.id||''),venue:event.venue??null,broadcasts:event.broadcasts||[]};
    try{const feed=await client.sports('publicSportsEvent',{league,event:selected},owner.signal);const presentation=sports.presentation(feed,selected);if(owner.current()&&AppState.currentState==='active'){setGame({selection:selected,feed,presentation,error:''});setGameTab('Summary');setPlayLimit(80);}}
    finally{if(owner.current())setBusy(false);}
  }
  useEffect(()=>{
    if(!game||section!=='Sports'||sportsMode!=='leagues'||!foreground)return;
    const selected=game.selection,owner=begin();let waiting=false;
    const update=async()=>{
      if(waiting||!owner.current()||AppState.currentState!=='active')return;
      waiting=true;setBusy(true);
      try{
        const feed=await client.sports('publicSportsEvent',{league:selected.league,event:selected},owner.signal);
        const presentation=sports.presentation(feed,selected);
        if(owner.current()&&AppState.currentState==='active')setGame((current:any)=>current?.selection===selected?{selection:selected,feed,presentation,error:''}:current);
      }catch(error){
        if(owner.current()&&AppState.currentState==='active')setGame((current:any)=>current?.selection===selected?{...current,error:error instanceof Error?error.message:'The game could not refresh.'}:current);
      }finally{waiting=false;if(owner.current())setBusy(false);}
    };
    void update();
    const timer=setInterval(()=>{
      const current=gameRef.current;
      if(current?.selection===selected&&(current.feed.event.status?.state==='in'||current.feed.event.status?.state==='pre'))void update();
    },30000);
    return()=>{clearInterval(timer);owner.cancel();setBusy(false);};
  },[section,sportsMode,foreground,game?.selection?.id,game?.selection?.league,revision,gameRefresh]);
  async function openSportsListing(offer:any){
    const selected=gameRef.current,own=serial.current,revision=client.revision;
    if(!selected)return;
    const checked=sports.presentation(selected.feed,selected.selection);
    if(!checked.offers.some((value:any)=>value.url===offer.url&&value.broadcaster===offer.broadcaster&&value.medium===offer.medium))throw Error('This coverage listing changed.');
    await onYouTubeOpen(offer.url,()=>mounted.current&&gameRef.current===selected&&serial.current===own&&client.revision===revision&&AppState.currentState==='active');
  }
  function reportedSports(coverageOnly:boolean){
    const value=sports.presentation(game.feed,game.selection);
    return <View accessibilityLabel={coverageOnly?'Reported coverage':'Reported game state'} accessibilityLiveRegion="polite">
      <Text style={{color:palette.muted,fontSize:18}}>{game.error?'Refresh failed. Showing the previous provider response.':value.freshness}</Text>
      {!!game.error&&<Text style={{color:palette.text,fontSize:20}}>{game.error}</Text>}
      <Text style={{color:palette.text,fontSize:26,marginTop:16}}>{coverageOnly?'Reported coverage':'Reported game state'}</Text>
      {!coverageOnly?<>{value.rows.map((row:string[],index:number)=><View key={row[0]+index} style={{marginVertical:8}}>
        <Text style={{color:palette.muted,fontSize:18}}>{row[0]}</Text><Text style={{color:palette.text,fontSize:22}}>{row[1]}</Text>
      </View>)}{!value.rows.length&&<Text style={{color:palette.muted}}>Detailed game state has not been reported for this game.</Text>}</>:
        <><Text style={{color:palette.muted,fontSize:18}}>Provider listings do not establish regional availability, subscription access or a playable stream.</Text>
        {!!value.observedAt&&<Text style={{color:palette.muted,fontSize:16}}>ESPN · observed {value.observedAt}</Text>}
        {value.offers.map((offer:any)=><View key={offer.id} style={{marginVertical:12}}>
          <Text style={{color:palette.text,fontSize:22}}>{offer.broadcaster} · {offer.medium}</Text><Text style={{color:palette.muted,fontSize:18}}>{offer.note}</Text>
          {control('Open provider listing: '+offer.broadcaster,()=>void action(()=>openSportsListing(offer)))}
        </View>)}{!value.offers.length&&<Text style={{color:palette.muted}}>No coverage listings were reported for this game.</Text>}</>}
    </View>;
  }
  function team(value:any){return <View key={value.id} style={{marginVertical:8}}><Text style={{color:palette.text,fontSize:22}}>{value.name} {value.score??''}</Text>
    {control((client.follows(value,league)?'Unfollow ':'Follow ')+value.name,()=>void action(()=>client.follow(value,league)),client.follows(value,league))}</View>;}
  function sportContent(){
    if(game){
      const event=game.feed.event,presentation=sports.presentation(game.feed,game.selection);
      return <ScrollView><Text style={{color:palette.text,fontSize:30}}>{event.name}</Text>
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>{['Summary','Stats','Plays','Coverage'].map(value=>control(value,()=>setGameTab(value),gameTab===value))}</View>
      {gameTab==='Summary'?<><Text style={{color:palette.text,fontSize:22}}>{event.status?.detail}</Text><Text style={{color:palette.muted,fontSize:20}}>{event.date} {event.venue}</Text>{team(event.home)}{team(event.away)}{reportedSports(false)}</>:
        gameTab==='Coverage'?reportedSports(true):
        gameTab==='Stats'?<>{(event.stats||[]).map((stat:any,index:number)=><Text key={stat.name+index} style={{color:palette.text,fontSize:21,marginVertical:8}}>{stat.label||stat.name}: {stat.away??'Not reported'} / {stat.home??'Not reported'}</Text>)}{!event.stats?.length&&<Text style={{color:palette.muted}}>Statistics are not available for this game yet.</Text>}</>:
        <>{(event.plays||[]).slice(0,playLimit).map((value:any,index:number)=><Text key={value.id||index} style={{color:palette.text,fontSize:20,marginVertical:10}}>{value.clock} {value.text}</Text>)}
          {event.plays?.length>playLimit&&control('More plays',()=>setPlayLimit(value=>Math.min(1000,value+80)))}
          {!event.plays?.length&&<Text style={{color:palette.muted}}>Plays are not available for this game yet.</Text>}</>}
      {gameTab!=='Summary'&&gameTab!=='Coverage'&&<Text style={{color:palette.muted,fontSize:18}}>{game.error?'Refresh failed. Showing the previous provider response.':presentation.freshness}</Text>}
      {control(game.error?'Retry game refresh':'Refresh game',()=>setGameRefresh(value=>value+1))}
      {control('Back to scores',()=>{request.current?.abort();++serial.current;setBusy(false);setGame(null);})}
    </ScrollView>;}
    return <ScrollView><Text style={{color:palette.text,fontSize:30}}>Sports</Text>
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>{leagues.map(([key,label]:string[])=>control(label,()=>{setLeague(key);setScoreboard(null);setStandings(null);void action(()=>client.setLeague(key));},league===key))}</View>
      {textInput('Date YYYY-MM-DD',dateDraft,setDateDraft,10,()=>setDate(dateDraft))}{control('Show date',()=>setDate(dateDraft))}
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>{['Scores','Standings','Following'].map(value=>control(value,()=>setSportsTab(value),sportsTab===value))}</View>
      {sportsTab==='Standings'?(standings?.groups||[]).map((group:any,index:number)=><View key={group.id||index}>
        <Text style={{color:palette.text,fontSize:26}}>{group.name}</Text>{(group.entries||[]).map((entry:any)=><View key={entry.team.id} style={{marginVertical:12}}>
          <Text style={{color:palette.text,fontSize:22}}>{entry.rank??''} {entry.team.name}</Text><Text style={{color:palette.muted,fontSize:18}}>{Object.entries(entry.stats||{}).slice(0,8).map(([key,value])=>key+': '+value).join(' · ')}</Text>{team(entry.team)}</View>)}</View>):
        (scoreboard?.events||[]).filter((event:any)=>sportsTab!=='Following'||client.follows(event.home,league)||client.follows(event.away,league)).map((event:any)=><View key={event.id} style={{marginVertical:12,padding:14,borderWidth:1,borderColor:palette.line,borderRadius:12}}>
          {control(event.name,()=>void action(()=>openGame(event)))}<Text style={{color:palette.text,fontSize:23}}>{event.away?.name} {event.away?.score??''} — {event.home?.name} {event.home?.score??''}</Text>
          <Text style={{color:palette.muted,fontSize:19}}>{event.status?.detail} {event.date}</Text>{team(event.home)}{team(event.away)}</View>)}
      {!busy&&!problem&&sportsTab!=='Standings'&&!scoreboard?.events?.length&&<Text style={{color:palette.muted,fontSize:20}}>No games were returned for this league and date.</Text>}
      {sportsTab==='Following'&&!preferences.following.length&&<Text style={{color:palette.muted,fontSize:20}}>Follow a team on Scores to see its games here. Following stays on this device.</Text>}
      {control('Refresh Sports',()=>{const owner=begin();void action(()=>refreshSports(owner.signal));})}
      <Text style={{color:palette.muted,fontSize:16}}>ESPN · {(sportsTab==='Standings'?standings:scoreboard)?.fetchedAt||'Waiting for the provider'}</Text>
    </ScrollView>;
  }
  function sourceControls(){
    return <ScrollView><Text style={{color:palette.text,fontSize:30}}>Libraries & sources</Text>
      {control('Free libraries',()=>void action(()=>client.setMaster(!preferences.enabled)),preferences.enabled)}
      {textInput('Content country, for example US',country,value=>setCountry(value.toUpperCase()),2)}
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>{control('Use content country',()=>void action(()=>client.setCountry(country)))}{control('Clear content country',()=>void action(()=>client.setCountry('unselected')))}</View>
      <Text style={{color:palette.muted,fontSize:18}}>Country-restricted public-domain collections require your explicit country selection.</Text>
      {client.sources().map((source:any)=><View key={source.id} style={{marginVertical:14}}>
        {control(source.title,()=>void action(()=>client.setSource(source.id,!(Object.hasOwn(preferences.overrides,source.id)?preferences.overrides[source.id]:source.defaultEnabled))),Object.hasOwn(preferences.overrides,source.id)?preferences.overrides[source.id]:source.defaultEnabled)}
        <Text style={{color:palette.muted,fontSize:19}}>{source.description}</Text>
        {!source.eligibility.eligible&&<Text style={{color:palette.muted}}>{source.eligibility.reason}</Text>}
        {client.enabled(source.id)&&control('Browse '+source.title,()=>void action(()=>browse(source.id)))}
        {source.id.startsWith('custom-')&&control('Remove '+source.title,()=>void action(()=>client.removeSource(source.id)))}
      </View>)}
      {control('Restore removed titles and source defaults',()=>void action(()=>client.restore()))}
      <Text style={{color:palette.text,fontSize:27,marginTop:20}}>Add a public source</Text>
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>{['rss','opds','peertube','catalog','website','youtube','m3u'].map(value=>control(value,()=>setKind(value),kind===value))}</View>
      {textInput('Public HTTPS source URL',url,setURL,4096)}{textInput('Optional source title',title,setTitle,160)}
      {control('Add source',()=>void action(async()=>{await client.addSource({kind,url,...(title.trim()?{title:title.trim()}:{})});setURL('');setTitle('');}))}
      <Text style={{color:palette.muted,fontSize:18}}>RSS podcasts, open OPDS books, PeerTube, public M3U television and publisher catalogs use their advertised permissions. YouTube sources browse public titles here and open videos in the official app or page.</Text>
      {textInput('YouTube channel, handle or playlist',youtubeInput,setYouTubeInput,2048)}
      {preferences.enabled&&control('Browse YouTube source',()=>void action(()=>openYouTube(youtubeInput.trim())))}
      {!preferences.enabled&&<Text style={{color:palette.muted}}>Enable Free libraries to browse YouTube sources.</Text>}
      {freeTV()}
    </ScrollView>;
  }
  function detail(){
    const item=route.item;
    if(!client.visible(item))return <View><Text style={{color:palette.text}}>This title was removed or its source is off.</Text>{control('Back',back)}</View>;
    return <ScrollView>{item.artwork?.url&&<Image source={{uri:item.artwork.url}} resizeMode="contain" style={{width:'100%',height:Math.min(360,dimensions.height*.4)}}/>}
      <Text style={{color:palette.text,fontSize:32}}>{item.title}</Text><Text style={{color:palette.muted,fontSize:23}}>{item.creator}</Text>
      <Text style={{color:palette.text,fontSize:21,marginVertical:14}}>{item.description}</Text>
      {item.hasChildren&&control('Browse '+(item.kind==='audiobook'?'chapters':'catalog'),()=>void action(()=>browse(item.sourceId,item.catalogCursor?{cursor:item.catalogCursor}:{parentItemId:item.id})))}
      {(item.permittedActions.includes('play')||item.hasChildren&&item.kind==='audiobook')&&control(item.hasChildren?'Play audiobook':'Play',()=>void action(()=>play(item)))}
      {item.permittedActions.includes('download')&&control('Open permitted download',()=>void action(async()=>{const plan=await client.plan(item,'download');await Linking.openURL(publicURL(plan.streamUrl).href);}))}
      {readable(item)&&control(item.kind==='image'?'View complete image':'Read in Bluefin',()=>void action(()=>readBook(item)))}
      {control('Open original',()=>void action(()=>Linking.openURL(publicURL(item.sourceUrl).href)))}
      {control('Remove from library',()=>void action(async()=>{await client.remove(item);back();}))}
      <Text selectable style={{color:palette.muted,fontSize:18,marginVertical:14}}>{item.attribution}{'\n'}{item.license?.label||item.license?.name}{'\n'}{item.license?.url}</Text>
      {item.artwork&&<Text selectable style={{color:palette.muted,fontSize:16}}>{item.artwork.attribution} {item.artwork.licenseName} {item.artwork.sourceUrl}</Text>}
      {control('Back',back)}
    </ScrollView>;
  }
  const browseRoute=route.kind==='browse',searchRoute=route.kind==='search';
  const listHeader=<View>
    <Text style={{color:palette.text,fontSize:32,marginBottom:12}}>{browseRoute?client.source(route.sourceId)?.title:section}</Text>
    {searchRoute&&<><Text style={{color:palette.text,fontSize:30}}>Welcome to Bluefin</Text><Text style={{color:palette.muted,fontSize:21}}>Explore public movies, shows, music, Sports and Live TV.</Text>
      {textInput('Search public libraries',query,setQuery,160,()=>void action(search))}{control('Search public libraries',()=>void action(search))}
      {!route.queried&&<View><Text style={{color:palette.text,fontSize:27}}>Explore</Text>{['TV Shows','Movies','Music','Sports','Live TV'].map(value=>control(value,()=>navigate(value)))}</View>}</>}
    {browseRoute&&<View style={{flexDirection:'row',flexWrap:'wrap'}}>{control('Back',back)}{route.window.pages[0]?.index>0&&control('Previous titles',previousPage)}
      {!!route.window.error&&<>{control(route.window.continuePending?'Continue source pages':'Retry source page',retryPage)}{control('Refresh source',refreshSource)}</>}</View>}
    {!browseRoute&&!searchRoute&&client.sources().filter((source:any)=>client.enabled(source.id)).map((source:any)=>control('Browse '+source.title,()=>void action(()=>browse(source.id))))}
    {!preferences.enabled&&<Text style={{color:palette.muted,fontSize:21}}>Free libraries are off. Enable them in Libraries & sources.</Text>}
  </View>;
  function sportsContent() {
    function mode(value:'discover'|'leagues') {
      request.current?.abort();
      ++serial.current;
      setBusy(false);
      setProblem('');
      setGame(null);
      setSportsMode(value);
    }
    return <View style={{flex:1}}>
      <View style={{flexDirection:'row', flexWrap:'wrap'}}>
        {onConnectedSports && control('Connected Sports guide', () => {void action(onConnectedSports);})}
        {control('All sports and leagues', () => mode('discover'), sportsMode === 'discover')}
        {control('League scores and standings', () => mode('leagues'), sportsMode === 'leagues')}
      </View>
      {sportsMode === 'discover'
        ? <SportsDiscoveryView client={client} palette={palette} backAction={discoveryBack}
            onOpenSource={onYouTubeOpen} onConnectedSports={onConnectedSports} />
        : sportContent()}
    </View>;
  }
  const content=!client.ready?<Text style={{color:palette.text}}>Loading this device’s source settings…</Text>:
    route.kind==='youtube'?youtubeContent():route.kind==='reader'?bookReader():route.kind==='detail'?detail():route.kind==='sources'?sourceControls():section==='Sports'?sportsContent():
    section==='Live TV'?<ScrollView>{freeTV()}</ScrollView>:
    <FlatList data={rows} keyExtractor={(item:any)=>item.sourceId+'/'+item.id} renderItem={({item})=>itemCard(item)}
      initialNumToRender={10} maxToRenderPerBatch={10} windowSize={5} removeClippedSubviews
      maintainVisibleContentPosition={{minIndexForVisible:0}} ListHeaderComponent={listHeader}
      onEndReached={browseRoute?nextPage:undefined} onEndReachedThreshold={0.7}
      onScroll={browseRoute?(event)=>{if(event.nativeEvent.contentOffset.y<80)previousPage();}:undefined} scrollEventThrottle={120}
      ListEmptyComponent={!busy?<Text style={{color:palette.muted,fontSize:21,marginVertical:20}}>{searchRoute&&!route.queried?'Choose an Explore category or enter a search.':'No available titles in this view. Review source and country settings or browse a source.'}</Text>:null}
      ListFooterComponent={<View>{busy&&<Text style={{color:palette.muted}}>Loading…</Text>}{browseRoute&&!route.window.error&&route.window.pages.length>0&&followingPage(route.window,route.window.pages.at(-1).index)&&control('More titles',nextPage)}</View>}/>;
  const navigation=<ScrollView horizontal={!television} style={television?{width:240,flexGrow:0}:{flexGrow:0,maxHeight:80}}>
    <View style={{flexDirection:television?'column':'row'}}>{categories.map(value=>control(value,()=>navigate(value),section===value))}
      {control('Connect a library',onConnect)}</View>
  </ScrollView>;
  return <View style={{flex:1,flexDirection:television?'row':'column',backgroundColor:palette.background}}>
    {television&&navigation}<View style={{flex:1,paddingHorizontal:television?20:0}}>
      {!!client.notice&&<Text accessibilityLiveRegion="polite" style={{color:palette.muted,fontSize:18}}>{client.notice}</Text>}
      {!!problem&&<Text accessibilityLiveRegion="polite" style={{color:palette.text,fontSize:20,marginVertical:10}}>{problem}</Text>}
      {content}
    </View>{!television&&navigation}
  </View>;
}
