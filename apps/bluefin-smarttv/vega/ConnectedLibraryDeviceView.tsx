import React,{useEffect,useRef,useState} from 'react';
import {Image,Pressable,ScrollView,Text,TextInput,View} from 'react-native';
import {account} from './AccountOwner';
import {MeshProtocolsView} from './MeshProtocolsView';
import {codeWindows,encodeTextImport,validProtocols} from './device-connect.mjs';

const hex=(bytes:number[])=>bytes.map(byte=>byte.toString(16).padStart(2,'0')).join('');
const bytes=(value:any)=>Array.isArray(value)&&value.length===32&&value.every(byte=>Number.isInteger(byte)&&byte>=0&&byte<=255)&&value.some(Boolean);
export function ConnectedLibraryDeviceView({palette,onBack}:{palette:any,onBack:()=>void}){
  const [state,setState]=useState<any>(null),[code,setCode]=useState(''),[image,setImage]=useState(''),[error,setError]=useState('');
  const [working,setWorking]=useState(false),[clock,setClock]=useState(Date.now());
  const [codeWindow,setCodeWindow]=useState(1800),[focus,setFocus]=useState(0);
  const owner=useRef(account.session),alive=useRef(true),busy=useRef(false);
  const current=()=>alive.current&&account.session===owner.current&&!!owner.current;
  async function command(value:object){
    if(!current())throw Error('The connected library account changed.');
    if(busy.current)return;
    busy.current=true;setWorking(true);setError('');
    try{
      const result=await account.nas(value);if(!current())return;
      if(!result||!Array.isArray(result.peers)||result.peers.length>64||result.peers.some((peer:any)=>!bytes(peer.endpoint_id)||!bytes(peer.certificate_sha256))
        ||typeof result.issuing!=='boolean'||!validProtocols(result.protocols))throw Error('Invalid connected library device state.');
      setState(result);setImage('');
      if(result.code){
        const rendered=await account.qr(result.code);if(current())setImage(rendered.image);
      }
    }catch(problem){if(current())setError(problem instanceof Error?problem.message:'The connected library request failed.');}
    finally{busy.current=false;if(alive.current)setWorking(false);}
  }
  useEffect(()=>{
    alive.current=true;void command({action:'status'});
    const timer=setInterval(()=>setClock(Date.now()),1000);
    return()=>{alive.current=false;clearInterval(timer);};
  },[]);
  const controls={protocols:(value:object)=>command({action:'protocols',command:value}),
    importText:(label:string,text:string)=>command({action:'protocols',command:{action:'import',label,data:encodeTextImport(text)}})};
  const button=(label:string,action:()=>unknown,cleanup=false)=><Pressable accessibilityRole="button" key={label} focusable
    disabled={working&&!cleanup} onPress={action} style={{padding:16,margin:6,borderWidth:2,borderColor:palette.line}}>
      <Text style={{color:palette.text,fontSize:22}}>{label}</Text></Pressable>;
  return <ScrollView>
    {button('Back',onBack,true)}
    <Text style={{color:palette.text,fontSize:28}}>Connected library device</Text>
    <Text style={{color:palette.muted,fontSize:20}}>Manage the library host through your current encrypted account. Its links and shares belong to that host.</Text>
    {!!error&&<Text accessibilityLiveRegion="polite" style={{color:palette.text}}>{error}</Text>}
    {button('Refresh',()=>command({action:'status'}))}
    {!!state&&!state.code&&!state.pendingPhase&&!state.issuing&&<View>
      <Text style={{color:palette.text,fontSize:18}}>Code expires after</Text>
      <View style={{flexDirection:'row',flexWrap:'wrap'}}>
        {codeWindows.map(({seconds,label})=><Pressable key={seconds} accessibilityRole="radio"
          accessibilityState={{checked:codeWindow===seconds}} onFocus={()=>setFocus(seconds)}
          onBlur={()=>setFocus(value=>value===seconds?0:value)} onPress={()=>setCodeWindow(seconds)}
          disabled={working} style={{padding:12,borderWidth:2,borderColor:focus===seconds?palette.accent:palette.line}}>
          <Text style={{color:palette.text,fontWeight:codeWindow===seconds?'bold':'normal'}}>{label}</Text>
        </Pressable>)}
      </View>
      {button('Create one-use device code',()=>command({action:'issue',lifetimeSeconds:codeWindow}))}
    </View>}
    {state?.code&&<View><Text selectable style={{color:palette.text}}>{state.code}</Text>
      {!!image&&<Image source={{uri:image}} style={{width:320,height:320}} resizeMode="contain"/>}
      {button('Close device code',()=>command({action:'close'}))}</View>}
    <TextInput accessibilityLabel="Device code for the library host" value={code} onChangeText={setCode} maxLength={3072}
      autoCorrect={false} autoCapitalize="none" placeholder="MC1-…" style={{color:palette.text,borderWidth:2,borderColor:palette.line,padding:16}}/>
    {button('Link the library host with this code',()=>{const value=code.trim();setCode('');return command({action:'claim',code:value});})}
    {!!state?.pendingPhase&&button('Resume saved device claim',()=>command({action:'resume'}))}
    {state?.canCancelPending&&button('Cancel saved device claim',()=>command({action:'cancelPending'}))}
    {state?.state==='expired'&&button('Clear expired device claim',()=>command({action:'clearExpired'}))}
    {state?.peers.map((peer:any)=><View key={hex(peer.endpoint_id)}><Text selectable style={{color:palette.text}}>{hex(peer.endpoint_id)}</Text>
      {button('Remove '+hex(peer.endpoint_id).slice(0,16),()=>command({action:'remove',endpoint:peer.endpoint_id}))}</View>)}
    {state?.protocols&&<MeshProtocolsView state={state.protocols} peers={state.peers.map((peer:any)=>hex(peer.endpoint_id))}
      saved={null} ready={!working&&current()} palette={palette} clock={clock} controller={controls}/>}
  </ScrollView>;
}
