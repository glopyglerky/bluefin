import React,{useEffect,useRef,useState} from 'react';
import {AppState,FlatList,Pressable,Text,TextInput,View} from 'react-native';
import {catalogGeometry,followingPage,loadCatalogPages,pageWindow} from './public-client.mjs';

type Props={client:any;enabled:boolean;palette:any;onPlay:(id:string)=>Promise<void>};
export function PublicLiveDirectoryView({client,enabled,palette,onPlay}:Props){
  const [revision,setRevision]=useState(0),[query,setQuery]=useState(''),[activeQuery,setActiveQuery]=useState(''),[rows,setRows]=useState<any[]>([]);
  const [busy,setBusy]=useState(false),[problem,setProblem]=useState(''),[focused,setFocused]=useState(''),[selected,setSelected]=useState<any>(null);
  const window=useRef<any>(pageWindow()),controller=useRef<AbortController|null>(null),serial=useRef(0),mounted=useRef(true),loading=useRef(false),retry=useRef(0),headerHeight=useRef(0);
  const prefs=client.preferences(),available=enabled&&client.directoryAvailable();
  const [country,setCountry]=useState(prefs.directoryCountry==='unselected'?'':prefs.directoryCountry);
  useEffect(()=>setCountry(prefs.directoryCountry==='unselected'?'':prefs.directoryCountry),[prefs.directoryCountry]);
  useEffect(()=>client.subscribe(()=>setRevision(v=>v+1)),[client]);
  useEffect(()=>{mounted.current=true;return()=>{mounted.current=false;controller.current?.abort();};},[]);
  useEffect(()=>{
    const subscription=AppState.addEventListener('change',state=>{if(state!=='active'){controller.current?.abort();++serial.current;loading.current=false;setBusy(false);setSelected(null);}});
    return()=>subscription.remove();
  },[]);
  function control(label:string,action:()=>void,checked?:boolean){
    return <Pressable key={label} accessibilityLabel={label} accessibilityRole={checked===undefined?'button':'checkbox'} accessibilityState={checked===undefined?undefined:{checked}}
      onFocus={()=>setFocused(label)} onPress={action} style={{padding:14,marginVertical:5,borderWidth:2,borderRadius:10,borderColor:focused===label?palette.accent:palette.line,backgroundColor:palette.panel}}>
      <Text style={{color:palette.text,fontSize:21}}>{label}</Text>
    </Pressable>;
  }
  function fail(error:any){if(mounted.current&&error?.name!=='AbortError')setProblem(error?.message||'This directory could not be loaded.');}
  async function load(index:number){
    if(loading.current||!available)return;
    controller.current?.abort();const request=new AbortController(),own=++serial.current;controller.current=request;
    const current=()=>mounted.current&&own===serial.current&&!request.signal.aborted&&client.directoryAvailable();
    loading.current=true;setBusy(true);setProblem('');retry.current=index;
    try{
      await loadCatalogPages(window.current,index,
        (cursor:string|null)=>client.directoryBrowse({...activeQuery?{query:activeQuery}:{},...cursor?{cursor}:{}},request.signal),
        current,()=>setRows(window.current.pages.flatMap((part:any)=>part.items)));
    }catch(error){if(current())fail(error);}
    finally{if(own===serial.current){retry.current=window.current.retryIndex;loading.current=false;setBusy(false);}}
  }
  useEffect(()=>{
    controller.current?.abort();++serial.current;loading.current=false;window.current=pageWindow();setRows([]);setSelected(null);setProblem('');
    if(available)void load(0);
    return()=>{controller.current?.abort();++serial.current;loading.current=false;};
  },[activeQuery,revision,enabled]);
  function searchChannels(){
    controller.current?.abort();++serial.current;loading.current=false;setBusy(false);setSelected(null);setProblem('');
    if(activeQuery===query.trim()){window.current=pageWindow();setRows([]);void load(0);}else setActiveQuery(query.trim());
  }
  function next(){if(problem)return;const last=window.current.pages.at(-1),point=last&&followingPage(window.current,last.index);if(point)void load(point.index);}
  function earlier(){if(problem)return;const first=window.current.pages[0];if(first?.index>0)void load(first.index-1);}
  const rowHeight=100,geometry=catalogGeometry(window.current,rowHeight);
  const header=<View>
    <Text style={{color:palette.text,fontSize:26,marginTop:18}}>Public channel directory</Text>
    <Text style={{color:palette.muted,fontSize:18}}>IPTV.org lists public broadcaster streams. Broadcaster rights, regional restrictions and schedules still apply. This is separate from your connected library’s channels.</Text>
    {control('IPTV.org directory',()=>{void client.setDirectory(!prefs.directoryEnabled).catch(fail);},prefs.directoryEnabled)}
    <Text style={{color:palette.muted,fontSize:18}}>Filter by the broadcaster’s country. This does not change your content-rights country.</Text>
    <TextInput value={country} onChangeText={value=>setCountry(value.toUpperCase())} maxLength={2} accessibilityLabel="Broadcaster country" placeholder="All countries" placeholderTextColor={palette.muted}
      style={{padding:14,color:palette.text,borderWidth:1,borderColor:palette.line}}/>
    {control('Filter broadcaster country',()=>{void client.setDirectoryCountry(country.trim()||'unselected').catch(fail);})}
    {control('All broadcaster countries',()=>{void client.setDirectoryCountry('unselected').catch(fail);})}
    {available&&<><TextInput value={query} onChangeText={setQuery} accessibilityLabel="Find a public channel" placeholder="Channel or category" placeholderTextColor={palette.muted} maxLength={256}
      style={{padding:14,color:palette.text,borderWidth:1,borderColor:palette.line}} onSubmitEditing={searchChannels}/>
      {control('Find public channels',searchChannels)}
      {window.current.pages[0]?.index>0&&control('Earlier public channels',earlier)}</>}
    {!!problem&&<><Text style={{color:palette.text}}>{problem}</Text>{control(window.current.continuePending?'Continue channel pages':'Retry channel page',()=>void load(retry.current))}</>}
    {selected&&<View style={{padding:14,backgroundColor:palette.panel}}>
      <Text style={{color:palette.text,fontSize:26}}>{selected.name}</Text><Text style={{color:palette.muted,fontSize:20}}>{selected.description}</Text>
      {control('Watch '+selected.name,()=>{void onPlay(selected.id).catch(fail);})}
      <Text selectable style={{color:palette.muted,fontSize:18}}>{selected.credit}{'\n'}{selected.sourceUrl}{'\n'}{selected.licenseUrl}</Text>
      {control('Close channel details',()=>setSelected(null))}
    </View>}
  </View>;
  const last=window.current.pages.at(-1),continuation=last&&followingPage(window.current,last.index);
  return <FlatList style={{maxHeight:800}} data={available?rows:[]} keyExtractor={(item:any)=>item.id}
    ListHeaderComponent={<View><View onLayout={event=>{headerHeight.current=event.nativeEvent.layout.height;}}>{header}</View><View style={{height:geometry.leading}} accessible={false}/></View>}
    renderItem={({item}:any)=><Pressable accessibilityLabel={item.name} accessibilityRole="button" onPress={()=>setSelected(item)}
      onFocus={()=>setFocused('channel:'+item.id)} style={{height:rowHeight-8,marginVertical:4,padding:14,borderWidth:2,borderRadius:10,borderColor:focused==='channel:'+item.id?palette.accent:palette.line,backgroundColor:palette.panel,justifyContent:'center'}}>
      <Text numberOfLines={2} style={{color:palette.text,fontSize:21}}>{item.name}</Text>
    </Pressable>}
    maintainVisibleContentPosition={{minIndexForVisible:0}}
    onEndReached={available&&!problem?next:undefined} onEndReachedThreshold={.7}
    onScroll={event=>{
      if(loading.current||problem||!available)return;
      const offset=Math.max(0,event.nativeEvent.contentOffset.y-headerHeight.current),target=Math.floor(offset/rowHeight);
      if(target>=geometry.start&&target<geometry.end||target>=window.current.frontier)return;
      const point=[...window.current.known].reverse().find((value:any)=>value.start<=target&&value.count!==0);
      if(point)void load(point.index);
    }} scrollEventThrottle={120}
    initialNumToRender={10} maxToRenderPerBatch={10} windowSize={5}
    ListEmptyComponent={<Text style={{color:palette.muted,fontSize:20}}>{busy?'Loading public channels…':available?'No channels in this range. Try another search or country.':'Enable Free TV and this directory to browse.'}</Text>}
    ListFooterComponent={<View><View style={{height:geometry.trailing}} accessible={false}/>{busy&&<Text style={{color:palette.muted}}>Loading…</Text>}{continuation&&!problem&&control('Continue public channels',next)}</View>}/>;
}
