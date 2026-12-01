// Native media delivery for a directly linked, explicitly selected owned song.
// HTTPS uses the existing range worker. Installed TV apps stream supported raw
// MPEG/ADTS through MediaSource, with bounded buffers and fresh Rust range reads.
(function(){
'use strict';
const MAX_BYTES=2*1024*1024*1024,MAX_BUFFER=8*1024*1024,AHEAD=30,BEHIND=90;
const handlePattern=/^bluefin-peer-v1:[a-f0-9]{64}$/;
const mimes={mp3:'audio/mpeg',aac:'audio/aac',m4a:'audio/mp4',flac:'audio/flac',wav:'audio/wav',aiff:'audio/aiff'};
const cancelled=()=>Object.assign(Error('The shared song selection changed.'),{name:'AbortError'});
function opened(value){
  if(!value||!handlePattern.test(value.handle)||!/^[a-f0-9]{64}$/.test(value.issuer)||
     !/^[a-f0-9]{64}$/.test(value.item?.id)||typeof value.item.title!=='string'||value.item.title.length>512||
     !Object.hasOwn(mimes,value.item.format)||!Number.isSafeInteger(value.item.byteLength)||
     value.item.byteLength<1||value.item.byteLength>MAX_BYTES)throw Error('Invalid shared song response.');
  return value;
}
function head(stream,item){
  const value=JSON.parse(stream.head());
  if(value.status!==200||!Array.isArray(value.headers))throw Error('The shared song range was not admitted.');
  const headers=new Map(value.headers);
  if(headers.get('Content-Type')!==mimes[item.format]||headers.get('Content-Length')!==String(item.byteLength))
    throw Error('The shared song metadata changed.');
}
function create({engine,element,ended,failed,notice}){
  let state=null,pending=null,revision=0,blocked=null;
  const active=(owner,run)=>state===owner&&!owner.closed&&owner.revision===revision&&owner.current()&&(!run||owner.run===run&&!run.cancelled);
  function detach(owner){
    if(element.__bluefinTVPeerOwner!==owner)return;
    let error;
    for(const action of [()=>element.pause(),()=>element.removeAttribute('src'),()=>element.load()]){
      try{action();}catch(problem){error ||= problem;}
    }
    delete element.__bluefinTVPeerOwner;element.hidden=owner.previousHidden;if(error)throw Error('The shared-song decoder did not retire cleanly.');
  }
  async function releaseRun(owner){
    const run=owner.run;if(!run)return;
    run.cancelled=true;clearTimeout(run.wakeTimer);run.wake?.();run.stream?.cancel();
    for(const cancel of [...run.waits])cancel();
    try{detach(owner);}finally{
      try{await run.pump;}catch(_){}
      if(run.stream){run.stream.free();run.stream=null;}
      run.dispose?.();if(run.url)URL.revokeObjectURL(run.url);
      if(owner.run===run)owner.run=null;
    }
  }
  async function cleanup(owner){
    if(owner.retiring)return owner.retiring;
    owner.closed=true;clearInterval(owner.renew);clearInterval(owner.probe);
    owner.api.webPeerAudioCancelPending();
    let decoderError;try{detach(owner);}catch(error){decoderError=error;}
    owner.run?.stream?.cancel();if(owner.run){owner.run.cancelled=true;owner.run.wake?.();}
    owner.retiring=(async()=>{
      let workerError;
      if(owner.workerGeneration)try{await owner.api.webPeerAudioClear(owner.workerGeneration);}catch(error){workerError=error;}
      // Closing cancels an in-flight read before waiting for its reader mutex.
      await owner.api.webPeerAudioClose(owner.handle);
      await releaseRun(owner);
      for(const [name,fn] of owner.listeners)element.removeEventListener(name,fn);
      if(workerError||decoderError)throw workerError||decoderError;
      if(state===owner)state=null;
    })().catch(error=>{blocked=error;throw error;});
    return owner.retiring;
  }
  function fault(owner,error){
    if(!active(owner)||owner.faulted)return;
    owner.faulted=true;
    Promise.resolve().then(()=>cleanup(owner)).then(()=>failed?.(error),cleanupError=>failed?.(cleanupError));
  }
  function waitUpdate(owner,run,task){
    return new Promise((resolve,reject)=>{
      if(!active(owner,run))return reject(cancelled());
      const buffer=run.buffer;
      const clean=()=>{clearTimeout(timer);run.waits.delete(cancel);buffer.removeEventListener('updateend',done);buffer.removeEventListener('error',bad);buffer.removeEventListener('abort',bad);};
      const done=()=>{clean();active(owner,run)?resolve():reject(cancelled());};
      const bad=()=>{clean();reject(Error('This TV could not decode the shared audio stream.'));};
      const cancel=()=>{clean();reject(cancelled());};
      const timer=setTimeout(()=>{clean();reject(Error('The shared audio decoder did not respond.'));},10000);
      run.waits.add(cancel);buffer.addEventListener('updateend',done);buffer.addEventListener('error',bad);buffer.addEventListener('abort',bad);
      try{task();}catch(error){clean();reject(error);}
    });
  }
  function waitForPlayback(owner,run){
    return new Promise(resolve=>{
      let done=false;
      const wake=()=>{if(done)return;done=true;clearTimeout(run.wakeTimer);element.removeEventListener('timeupdate',wake);element.removeEventListener('seeking',wake);run.wake=null;resolve();};
      run.wake=wake;run.wakeTimer=setTimeout(wake,500);
      element.addEventListener('timeupdate',wake);element.addEventListener('seeking',wake);
      if(!active(owner,run))wake();
    });
  }
  async function probe(owner){
    if(!active(owner)||owner.probing||owner.run?.reading)return;
    owner.probing=true;let stream;
    try{
      stream=owner.api.webTVPeerAudioStream(owner.handle,'GET','bytes=0-0');
      const status=JSON.parse(stream.head());
      if(status.status!==206)throw Error('The shared song grant is no longer available.');
      const bytes=await stream.next();
      if(!(bytes instanceof Uint8Array)||bytes.byteLength!==1)throw Error('The song owner stopped sharing.');
      if(!active(owner))return;
    }catch(error){if(active(owner))fault(owner,error);}
    finally{stream?.cancel();stream?.free();owner.probing=false;}
  }
  async function mse(owner,target,paused){
    if(!['mp3','aac'].includes(owner.item.format)||!globalThis.MediaSource?.isTypeSupported(mimes[owner.item.format]))
      throw Error('This installed TV cannot stream this audio format. MP3 or ADTS AAC requires native MediaSource support; other formats need the HTTPS range player.');
    await releaseRun(owner);if(!active(owner))throw cancelled();
    const source=new MediaSource(),run={source,cancelled:false,stream:null,buffer:null,pump:null,url:null,reading:false,wake:null,wakeTimer:null,waits:new Set()};
    owner.run=run;element.__bluefinTVPeerOwner=owner;
    run.url=URL.createObjectURL(source);element.src=run.url;element.preload='auto';element.hidden=false;
    await new Promise((resolve,reject)=>{
      const clean=()=>{clearTimeout(timer);run.waits.delete(cancel);source.removeEventListener('sourceopen',ready);source.removeEventListener('sourceclose',closed);};
      const ready=()=>{clean();active(owner,run)?resolve():reject(cancelled());};
      const closed=()=>{clean();reject(Error('The shared audio output closed before preparation.'));};
      const cancel=()=>{clean();reject(cancelled());};
      const timer=setTimeout(()=>{clean();reject(Error('The TV streaming decoder did not open.'));},10000);
      run.waits.add(cancel);source.addEventListener('sourceopen',ready);source.addEventListener('sourceclose',closed);
      run.dispose=cancel;if(source.readyState==='open')ready();
    });
    if(!active(owner,run))throw cancelled();
    run.buffer=source.addSourceBuffer(mimes[owner.item.format]);
    run.buffer.mode='sequence';
    // On a seek outside the resident buffer the exact grant is read again
    // from byte zero. The native parser discards earlier frames; no estimated
    // byte/time conversion or complete-file memory cache is used.
    run.buffer.appendWindowStart=Math.max(0,target-2);
    run.stream=owner.api.webTVPeerAudioStream(owner.handle,'GET','');head(run.stream,owner.item);
    let resolveReady,rejectReady,readyDone=false,received=0,resident=0,unparsed=0;
    const batches=[];let parsedTime=Number(run.buffer.timestampOffset)||0;
    const ready=new Promise((resolve,reject)=>{resolveReady=resolve;rejectReady=reject;});
    const readyTimer=setTimeout(()=>rejectReady(Error('Preparing this shared-song position took too long. Try a nearer position.')),60000);
    const maybeReady=()=>{
      if(readyDone||!active(owner,run))return;
      const ranges=run.buffer.buffered;
      for(let i=0;i<ranges.length;i++)if(ranges.start(i)<=target+.1&&ranges.end(i)>target+.1){
        readyDone=true;clearTimeout(readyTimer);element.currentTime=Math.max(ranges.start(i),target);resolveReady();return;
      }
    };
    run.pump=(async()=>{
      for(;;){
        if(!active(owner,run))throw cancelled();
        const ranges=run.buffer.buffered,position=element.currentTime||target;
        const end=ranges.length?ranges.end(ranges.length-1):0;
        const cutoff=Math.max(0,position-(resident>=MAX_BUFFER?5:BEHIND));
        if(ranges.length&&cutoff>ranges.start(0)){
          await waitUpdate(owner,run,()=>run.buffer.remove(0,cutoff));
          // Retire only complete appended batches whose native end timestamp
          // is behind the actual removal boundary. A tiny eviction cannot
          // reset the byte budget for all the remaining native audio.
          while(batches.length&&batches[0].end<=cutoff)resident-=batches.shift().bytes;
        }
        if(readyDone&&(end-position>AHEAD||resident>=MAX_BUFFER)){
          await waitForPlayback(owner,run);continue;
        }
        run.reading=true;let bytes;
        try{bytes=await run.stream.next();}finally{run.reading=false;}
        if(!active(owner,run))throw cancelled();
        if(bytes===null){
          if(received!==owner.item.byteLength)throw Error('The shared song ended before its verified length.');
          if(source.readyState==='open')source.endOfStream();
          owner.duration=Number.isFinite(element.duration)?element.duration:end;
          maybeReady();
          if(!readyDone)throw Error('The requested song position is outside this recording.');
          return;
        }
        if(!(bytes instanceof Uint8Array)||bytes.byteLength<1||bytes.byteLength>8192||received+bytes.byteLength>owner.item.byteLength)
          throw Error('The shared song exceeded its admitted range.');
        received+=bytes.byteLength;
        await waitUpdate(owner,run,()=>run.buffer.appendBuffer(bytes));
        const buffered=run.buffer.buffered,count=buffered.length;
        const after=count?buffered.end(count-1):0,offset=Number(run.buffer.timestampOffset);
        unparsed+=bytes.byteLength;
        // Sequence-mode timestamp progress also observes frames discarded
        // before appendWindowStart during a seek. Without native progress,
        // stop after 2 MiB instead of buffering an arbitrary file in a parser.
        const progress=Math.max(after,Number.isFinite(offset)?offset:0);
        if(progress>parsedTime){
          if(count){batches.push({end:after,bytes:unparsed});resident+=unparsed;}
          parsedTime=progress;unparsed=0;
        }
        if(unparsed>2*1024*1024)throw Error('The shared audio decoder made no bounded frame progress.');
        maybeReady();
      }
    })();
    run.pump.catch(error=>{
      clearTimeout(readyTimer);rejectReady(error);
      if(readyDone&&active(owner,run))fault(owner,error);
    });
    try{await ready;if(!active(owner,run))throw cancelled();if(!paused)await element.play();}
    finally{clearTimeout(readyTimer);}
  }
  async function worker(owner){
    const value=JSON.parse(await owner.api.webPeerAudioRegister(owner.handle));
    if(typeof value.generation!=='string'||!/^[a-f0-9]{32}$/.test(value.generation))throw Error('Invalid peer media worker generation.');
    owner.workerGeneration=value.generation;
    const expected=new URL('./bluefin-media/'+value.generation+'/0',document.baseURI);
    if(value.route!==expected.pathname||expected.origin!==location.origin)throw Error('Invalid shared-song player route.');
    if(!active(owner)){
      try{await owner.api.webPeerAudioClear(value.generation);owner.workerGeneration=null;}
      catch(error){blocked=error;throw error;}
      throw cancelled();
    }
    element.__bluefinTVPeerOwner=owner;element.hidden=false;element.src=expected.href;element.preload='auto';
    await element.play();if(!active(owner))throw cancelled();
    owner.renew=setInterval(()=>{if(active(owner))owner.api.webPeerAudioRenew(value.generation).catch(error=>fault(owner,error));},10000);
  }
  async function play(code,current=()=>true){
    if(blocked)throw blocked;if(state||pending)throw Error('Stop the current shared song before opening another.');
    const own=++revision;
    const task=(async()=>{
      const api=await engine();if(own!==revision||document.hidden||!current())throw cancelled();
      const context=JSON.parse(api.webTVDeviceContext());
      const raw=JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'peerOpen',code}),true));
      let value;try{value=opened(raw);}catch(error){
        if(handlePattern.test(raw?.handle||''))try{await api.webPeerAudioClose(raw.handle);}catch(retirement){blocked=retirement;throw retirement;}
        throw error;
      }
      const owner={...value,api,current,previousHidden:element.hidden,revision:own,closed:false,retiring:null,run:null,listeners:[],duration:0,probe:null,probing:false,renew:null,workerGeneration:null};
      state=owner;
      if(own!==revision||document.hidden||!current()){await cleanup(owner);throw cancelled();}
      const onEnded=()=>{if(active(owner)&&element.ended)ended?.();},onError=()=>{if(element.error)fault(owner,Error('The TV could not play the shared song.'));};
      owner.listeners=[['ended',onEnded],['error',onError]];
      for(const [event,fn] of owner.listeners)element.addEventListener(event,fn);
      try{
        if(context.kind==='https'&&navigator.serviceWorker)await worker(owner);
        else await mse(owner,0,false);
        if(!active(owner)||document.hidden)throw cancelled();
        // Revalidate an idle buffer against the real grant; HEAD alone would
        // only inspect local metadata and cannot detect sender revocation.
        owner.probe=setInterval(()=>{probe(owner);},5000);
        return {item:owner.item,issuer:owner.issuer};
      }catch(error){await cleanup(owner);throw error;}
    })();
    pending=task;
    try{return await task;}finally{if(pending===task)pending=null;}
  }
  async function stop(){
    revision++;const task=pending,owner=state;
    if(owner)await cleanup(owner);
    if(task)try{await task;}catch(_){}
    if(state&&state!==owner)await cleanup(state);
    if(blocked)throw blocked;
  }
  async function seek(seconds){
    const owner=state;if(!owner||!active(owner)||!Number.isFinite(seconds)||seconds<0)return;
    const target=owner.duration>0?Math.min(seconds,owner.duration):seconds;
    if(owner.workerGeneration){element.currentTime=target;return;}
    const buffer=owner.run?.buffer,paused=element.paused;
    if(buffer)for(let i=0;i<buffer.buffered.length;i++)if(target>=buffer.buffered.start(i)&&target<buffer.buffered.end(i)){
      element.currentTime=target;return;
    }
    if(owner.seeking)return;owner.seeking=true;notice?.('Preparing the requested shared-song position…');
    try{await mse(owner,target,paused);notice?.('');}catch(error){if(active(owner))fault(owner,error);}
    finally{owner.seeking=false;}
  }
  return {play,stop,seek,active:()=>!!state,
    pause(paused){if(!state||!active(state))return Promise.resolve();if(paused===false||paused===undefined&&element.paused)return Promise.resolve(element.play());element.pause();return Promise.resolve();},
    position(){const owner=state;if(!owner||!active(owner))return {position:0,duration:0,paused:true};
      return {position:Number.isFinite(element.currentTime)?element.currentTime:0,duration:Number.isFinite(element.duration)&&element.duration!==Infinity?element.duration:owner.duration,paused:element.paused};},
    tracks:()=>[],selectTrack(){},validate:opened};
}
globalThis.BluefinTVPeerAudio={create,validate:opened};
})();
