// Clear TV media reaches the decoder through the captured PQ account. The HLS
// loader never fetches a server URL; installed file apps need no service worker.
(function(){'use strict';
const ROOT='https://bluefin.invalid',SEGMENT=16*1024*1024,MANIFEST=1024*1024;
const literal=value=>typeof value==='string'&&value.length>0&&value.length<=8192&&!/[^\x21-\x7e]|[%\\]/.test(value);
const resourceNumber=value=>/^(0|[1-9][0-9]{0,9})$/.test(value)&&Number(value)<=4294967295;
function resource(root,candidate){
  const invalid=()=>{throw Error('The media resource left its captured TV lease.');};
  if(!literal(root)||!literal(candidate))return invalid();
  // Match the literal capability before any URL parser can normalize traversal.
  const pattern=/^(?:https:\/\/bluefin\.invalid)?(\/Bluefin\/TV\/v1\/media\/[a-f0-9]{64}\/)([0-9]+)$/;
  const base=pattern.exec(root),next=pattern.exec(candidate);
  if(!base||!resourceNumber(base[2]))return invalid();
  const id=next?next[2]:candidate;
  if(next&&next[1]!==base[1]||!resourceNumber(id))return invalid();
  return base[1].slice(1)+id;
}
function clearManifest(text){
  if(!text.startsWith('#EXTM3U'))throw Error('Invalid TV playlist.');
  for(const line of text.split(/\r?\n/))if(/^#EXT-X-(SESSION-)?KEY:/.test(line.trim())&&line.trim().split(':').slice(1).join(':')!=='METHOD=NONE')
    throw Error('This TV output does not admit encrypted playlists.');
  return text;
}
function create({engine,account,element,ended,failed}){
  let state=null,revision=0;
  const live=owner=>state===owner&&!owner.closed&&owner.revision===revision&&owner.current()&&account.session===owner.account;
  async function stream(owner,path,range=''){
    if(!live(owner))throw Error('Playback was cancelled.');
    const value=await owner.api.webTVAccountStream(owner.account.handle,resource(owner.root,path),range);
    if(!live(owner)){value.cancel();value.free();throw Error('Playback was cancelled.');}
    const head=JSON.parse(value.head());
    if(![200,206].includes(head.status)||!Array.isArray(head.headers)){value.cancel();value.free();throw Error('The captured library refused this media resource.');}
    return {value,head};
  }
  async function read(owner,path,limit,signal,range){
    if(owner.reads>=2)throw Error('TV media read limit.');owner.reads++;
    let value,reading=false,closed=false;
    const cancel=()=>{closed=true;value?.cancel();};owner.cancels.add(cancel);signal?.addEventListener('abort',cancel,{once:true});
    try{
      if(signal?.aborted)throw Error('Playback was cancelled.');
      const opened=await stream(owner,path,range);value=opened.value;
      if(closed){value.cancel();throw Error('Playback was cancelled.');}
      const headers=new Map(opened.head.headers.map(([k,v])=>[k.toLowerCase(),v]));
      const length=Number(headers.get('content-length'));
      if(length>limit)throw Error('TV media resource limit.');
      let total=0;const parts=[];
      for(;;){
        if(!live(owner)||closed)throw Error('Playback was cancelled.');
        reading=true;let bytes;try{bytes=await value.next();}finally{reading=false;}
        if(!live(owner)||closed)throw Error('Playback was cancelled.');
        if(bytes===null)break;
        if(!(bytes instanceof Uint8Array)||!bytes.byteLength||bytes.byteLength>8192)throw Error('Invalid PQ media chunk.');
        total+=bytes.byteLength;if(total>limit)throw Error('TV media resource limit.');parts.push(bytes);
      }
      const bytes=new Uint8Array(total);let at=0;for(const part of parts){bytes.set(part,at);at+=part.byteLength;}
      return bytes;
    }finally{cancel();if(value&&!reading)value.free();owner.cancels.delete(cancel);signal?.removeEventListener('abort',cancel);owner.reads--;}
  }
  function fault(owner,error){if(live(owner)){void stop().then(()=>failed?.(error),failed);}}
  async function hls(owner){
    const Hls=globalThis.BluefinTVHls;
    if(!Hls?.isSupported())throw Error('This TV runtime does not offer the MediaSource codecs required for encrypted library playback.');
    class Loader{
      constructor(){this.controller=new AbortController();this.finished=false;this.timer=null;this.context=null;
        this.stats={aborted:false,loaded:0,retry:0,total:0,chunkCount:0,bwEstimate:0,loading:{start:0,first:0,end:0},parsing:{start:0,end:0},buffering:{start:0,first:0,end:0}};}
      finish(){if(this.finished)return false;this.finished=true;clearTimeout(this.timer);this.timer=null;return true;}
      abort(){if(this.finish()){this.stats.aborted=true;this.controller.abort();}}destroy(){this.abort();}
      getCacheAge(){return null;}getResponseHeader(){return null;}
      load(context,_config,callbacks){
        if(this.finished)return;this.context=context;
        const binary=context.responseType==='arraybuffer';this.stats.loading.start=performance.now();
        const range=Number.isSafeInteger(context.rangeStart)&&Number.isSafeInteger(context.rangeEnd)&&context.rangeEnd>context.rangeStart
          ?'bytes='+context.rangeStart+'-'+(context.rangeEnd-1):'';
        // A deadline is a terminal HLS event even if a cancelled PQ read never
        // settles. Explicit decoder teardown uses abort() and stays silent.
        this.timer=setTimeout(()=>{
          if(!this.finish())return;this.stats.aborted=true;this.stats.loading.end=performance.now();this.controller.abort();
          if(live(owner))callbacks.onTimeout(this.stats,context,null);
        },20000);
        read(owner,context.url,binary?SEGMENT:MANIFEST,this.controller.signal,range).then(bytes=>{
          if(this.finished)return;if(!live(owner)){this.abort();return;}
          const data=binary?bytes.buffer:clearManifest(new TextDecoder('utf-8',{fatal:true}).decode(bytes));
          if(!this.finish())return;
          this.stats.loaded=this.stats.total=bytes.length;this.stats.loading.first=this.stats.loading.end=performance.now();
          callbacks.onSuccess({url:new URL(context.url,owner.root).href,data,code:200},this.stats,context,null);
        }).catch(()=>{
          if(!this.finish()||!live(owner)||this.stats.aborted)return;
          this.stats.loading.end=performance.now();callbacks.onError({code:0,text:'The PQ media request failed.'},context,null,this.stats);
        });
      }
    }
    const player=owner.hls=new Hls({enableWorker:false,progressive:false,lowLatencyMode:false,loader:Loader,
      maxBufferSize:SEGMENT,backBufferLength:30,maxBufferLength:30,maxMaxBufferLength:30});
    await new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>reject(Error('The TV decoder did not finish preparation.')),30000);
      const cancel=()=>{clearTimeout(timer);reject(Error('Playback was cancelled.'));};owner.cancels.add(cancel);
      player.on(Hls.Events.ERROR,(_event,data)=>{if(data.fatal){cancel();fault(owner,Error('The TV could not decode this library stream.'));}});
      player.on(Hls.Events.MANIFEST_PARSED,()=>{clearTimeout(timer);owner.cancels.delete(cancel);resolve();});
      player.attachMedia(element);player.loadSource(owner.root);
    });
  }
  async function audio(owner){
    const opened=await stream(owner,owner.root),wire=opened.value;owner.wire=wire;
    const headers=new Map(opened.head.headers.map(([k,v])=>[k.toLowerCase(),v]));
    const mime=(headers.get('content-type')||'').split(';')[0];
    if(!['audio/mpeg','audio/aac'].includes(mime)||!globalThis.MediaSource?.isTypeSupported(mime))throw Error('This TV cannot stream the library’s negotiated audio codec.');
    const source=owner.source=new MediaSource();owner.url=URL.createObjectURL(source);element.src=owner.url;
    await new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>reject(Error('The audio decoder did not open.')),10000);
      const cancel=()=>{clearTimeout(timer);reject(Error('Playback was cancelled.'));};owner.cancels.add(cancel);
      source.addEventListener('sourceopen',()=>{clearTimeout(timer);owner.cancels.delete(cancel);resolve();},{once:true});
    });
    if(!live(owner))throw Error('Playback was cancelled.');
    const buffer=owner.buffer=source.addSourceBuffer(mime);buffer.mode='sequence';
    function update(task){return new Promise((resolve,reject)=>{
      const clean=()=>{clearTimeout(timer);owner.cancels.delete(cancel);buffer.removeEventListener('updateend',done);buffer.removeEventListener('error',cancel);};
      const done=()=>{clean();live(owner)?resolve():reject(Error('Playback was cancelled.'));};
      const cancel=()=>{clean();reject(Error('The audio decoder stopped.'));};
      const timer=setTimeout(cancel,10000);owner.cancels.add(cancel);buffer.addEventListener('updateend',done);buffer.addEventListener('error',cancel);
      try{task();}catch(error){clean();reject(error);}
    });}
    let ready,refuse,started=false,resident=0,unparsed=0,lastEnd=0;const batches=[];
    const prepared=new Promise((resolve,reject)=>{ready=resolve;refuse=reject;});
    const cancelPreparation=()=>refuse(Error('Playback was cancelled.'));owner.cancels.add(cancelPreparation);
    const prepareTimeout=setTimeout(()=>refuse(Error('The audio decoder did not prepare within its time limit.')),30000);
    owner.pump=(async()=>{
      while(live(owner)){
        const ranges=buffer.buffered,end=ranges.length?ranges.end(ranges.length-1):0,position=element.currentTime||0;
        const before=Math.max(0,position-30);
        if(ranges.length&&before>ranges.start(0)){
          await update(()=>buffer.remove(0,before));while(batches.length&&batches[0].end<=before)resident-=batches.shift().bytes;
        }
        if(started&&(end-position>30||resident>=8*1024*1024)){await new Promise(resolve=>setTimeout(resolve,250));continue;}
        const bytes=await wire.next();if(!live(owner))throw Error('Playback was cancelled.');
        if(bytes===null){if(source.readyState==='open')source.endOfStream();if(!started)throw Error('The library audio response was empty.');break;}
        if(!(bytes instanceof Uint8Array)||!bytes.byteLength||bytes.byteLength>8192)throw Error('Invalid PQ audio chunk.');
        unparsed+=bytes.byteLength;if(unparsed>8*1024*1024)throw Error('The audio decoder made no progress within its buffer limit.');
        await update(()=>buffer.appendBuffer(bytes));
        const next=buffer.buffered.length?buffer.buffered.end(buffer.buffered.length-1):0;
        if(next>lastEnd){batches.push({end:next,bytes:unparsed});resident+=unparsed;unparsed=0;lastEnd=next;}
        if(!started&&next>0){started=true;clearTimeout(prepareTimeout);owner.cancels.delete(cancelPreparation);ready();}
      }
    })().catch(error=>{refuse(error);if(live(owner))fault(owner,error);});
    try{await prepared;}finally{clearTimeout(prepareTimeout);owner.cancels.delete(cancelPreparation);}
  }
  async function stop(){
    revision++;const owner=state;state=null;if(!owner)return;
    owner.closed=true;for(const cancel of [...owner.cancels])cancel();owner.wire?.cancel();
    owner.hls?.destroy();element.pause();element.removeAttribute('src');element.load();
    await owner.pump;owner.wire?.free();if(owner.url)URL.revokeObjectURL(owner.url);
    for(const [event,handler]of owner.listeners)element.removeEventListener(event,handler);
  }
  return {async play(path,kind,current){
    await stop();const api=await engine(),captured=account.session;
    if(!captured||!current())throw Error('Playback was cancelled.');
    resource(path,path);
    const owner={api,account:captured,root:new URL(path,ROOT).href,current,revision,closed:false,cancels:new Set(),listeners:[],reads:0};state=owner;
    const done=()=>{if(live(owner))ended?.();},bad=()=>fault(owner,Error('This TV rejected the negotiated library stream.'));
    owner.listeners=[['ended',done],['error',bad]];for(const [event,handler]of owner.listeners)element.addEventListener(event,handler);
    try{if(kind==='video')await hls(owner);else await audio(owner);
      if(!live(owner))throw Error('Playback was cancelled.');element.hidden=false;await element.play();
    }catch(error){if(state===owner)await stop();throw error;}
  },stop,active:()=>!!state,position:()=>({position:Number(element.currentTime)||0,duration:Number.isFinite(element.duration)?element.duration:0,paused:element.paused}),
    pause(paused){if(paused===false||paused===undefined&&element.paused)return element.play();element.pause();return Promise.resolve();},
    seek(seconds){element.currentTime=seconds;},tracks:()=>[],selectTrack:()=>{},resource};
}
globalThis.BluefinTVAccountMedia={create,resource,clearManifest};
})();
