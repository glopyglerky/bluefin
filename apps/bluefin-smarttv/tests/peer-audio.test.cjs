'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm'),fs=require('node:fs'),path=require('node:path');
const implementation=fs.readFileSync(path.join(__dirname,'../web/peer-audio.js'),'utf8');
const deferred=()=>{let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b;});return {promise,resolve,reject};};
const tick=()=>new Promise(setImmediate);
async function until(check){for(let i=0;i<100;i++){if(check())return;await tick();}throw Error('Expected peer state did not arrive.');}
function fixture(options={}){
 const handle='bluefin-peer-v1:'+'a'.repeat(64),generation='c'.repeat(32);
 const item={id:'b'.repeat(64),title:'Explicit fixture song',byteLength:options.bytes||64*1024*1024,format:options.format||'mp3'};
 const calls=[],timers=new Map(),intervals=new Map(),streams=[],sources=[],faults=[];let serial=0,reads=0,plays=0,revoked=false;
 const location=new URL(options.https?'https://tv.example.test/app/index.html':'file:///apps/BluefinTV1/res/wgt/index.html');
 class Element extends EventTarget{
  constructor(){super();this.hidden=true;this.paused=true;this.currentTime=0;this.duration=NaN;this.ended=false;this.error=null;this.src='';}
  play(){plays++;this.paused=false;return Promise.resolve();}pause(){this.paused=true;}load(){}removeAttribute(name){if(name==='src')this.src='';}
 }
 const element=new Element();
 class Buffer extends EventTarget{
  constructor(){super();this.first=0;this.last=0;this.timestampOffset=0;this.appendWindowStart=0;this.updating=false;
   const self=this;this.buffered={get length(){return self.last>self.first?1:0;},start(){return self.first;},end(){return self.last;}};}
  appendBuffer(bytes){
   calls.push({append:bytes.byteLength});this.updating=true;
   const step=options.secondsPerChunk??1;this.timestampOffset+=step;
   if(this.timestampOffset>this.appendWindowStart){this.first=Math.max(this.first,this.appendWindowStart);this.last=this.timestampOffset;}
   queueMicrotask(()=>{this.updating=false;this.dispatchEvent(new Event('updateend'));});
  }
  remove(_start,end){calls.push({remove:end});this.first=Math.min(end,this.last);this.updating=true;
   queueMicrotask(()=>{this.updating=false;this.dispatchEvent(new Event('updateend'));});}
 }
 class MediaSource extends EventTarget{
  static isTypeSupported(mime){return options.supported!==false&&['audio/mpeg','audio/aac'].includes(mime);}
  constructor(){super();this.readyState='closed';sources.push(this);
   if(!options.holdSourceOpen)queueMicrotask(()=>{this.readyState='open';this.dispatchEvent(new Event('sourceopen'));});}
  addSourceBuffer(mime){calls.push({mime});this.buffer=new Buffer();return this.buffer;}
  endOfStream(){this.readyState='ended';element.duration=this.buffer.last;}
 }
 class LocalURL extends URL{}
 LocalURL.createObjectURL=()=> 'blob:fixture/'+ ++serial;LocalURL.revokeObjectURL=value=>calls.push({revokeURL:value});
 const api={
  webTVDeviceContext:()=>JSON.stringify({schema:1,kind:options.https?'https':'tizen',appId:'BluefinTV1.app'}),
  async webDeviceLinks(raw){calls.push({operation:JSON.parse(raw)});if(options.open)return options.open.promise;return JSON.stringify({handle,issuer:'d'.repeat(64),item});},
  webPeerAudioCancelPending(){calls.push({cancelPending:true});},
  async webPeerAudioClose(value){calls.push({close:value});if(options.closeError)throw Error('Retirement not acknowledged');if(options.close)await options.close.promise;},
  async webPeerAudioRegister(value){calls.push({register:value});if(options.register)return options.register.promise;return JSON.stringify({generation,route:'/app/bluefin-media/'+generation+'/0'});},
  async webPeerAudioClear(value){calls.push({clear:value});if(options.clear)await options.clear.promise;},
  async webPeerAudioRenew(value){calls.push({renew:value});},
  webTVPeerAudioStream(value,method,range){
   calls.push({stream:value,method,range});let offset=0,closed=false,freed=false;
   const probe=range==='bytes=0-0',stream={
    head:()=>JSON.stringify({status:probe?206:200,headers:[['Content-Type',item.format==='mp3'?'audio/mpeg':'audio/aac'],['Content-Length',String(probe?1:item.byteLength)]]}),
    async next(){if(closed||revoked)throw Error('Grant revoked');reads++;if(probe){if(offset++)return null;return new Uint8Array([1]);}
     if(offset>=item.byteLength)return null;const bytes=new Uint8Array(Math.min(8192,item.byteLength-offset));offset+=bytes.length;return bytes;},
    cancel(){closed=true;calls.push({streamCancelled:true});},free(){assert.equal(freed,false);freed=true;calls.push({streamFreed:true});}
   };streams.push(stream);return stream;
  }
 };
 const context=vm.createContext({URL:LocalURL,document:{baseURI:location.href,hidden:false},location,navigator:options.https?{serviceWorker:{}}:{},
  Uint8Array,Map,Set,MediaSource,Error,
  setTimeout(fn,ms){const id=++serial;timers.set(id,{fn,ms});return id;},clearTimeout(id){timers.delete(id);},
  setInterval(fn,ms){const id=++serial;intervals.set(id,{fn,ms});return id;},clearInterval(id){intervals.delete(id);}
 });
 vm.runInContext(implementation,context);
 const player=context.BluefinTVPeerAudio.create({engine:async()=>api,element,failed:error=>faults.push(error),ended:()=>calls.push({ended:true})});
 return {player,element,api,item,handle,generation,calls,timers,intervals,streams,sources,faults,context,
  get reads(){return reads;},get plays(){return plays;},revoke(){revoked=true;}};
}
test('TV Stop waits for a late peer open and closes that exact handle before admitting another decoder',async()=>{
 const opened=deferred(),closed=deferred(),t=fixture({open:opened,close:closed});
 const playing=t.player.play('BFM1-fixture').then(()=>null,error=>error);
 await until(()=>t.calls.some(x=>x.operation));let stopped=false;
 const stopping=t.player.stop().then(()=>{stopped=true;});await tick();assert.equal(stopped,false);
 opened.resolve(JSON.stringify({handle:t.handle,issuer:'d'.repeat(64),item:t.item}));
 await until(()=>t.calls.some(x=>x.close));assert.equal(t.plays,0);assert.equal(stopped,false);
 closed.resolve();await stopping;assert.equal((await playing).name,'AbortError');assert.equal(t.player.active(),false);
});
test('TV Stop also waits for late HTTPS worker registration to be cleared',async()=>{
 const registration=deferred(),clear=deferred(),t=fixture({https:true,register:registration,clear});
 const playing=t.player.play('BFM1-fixture').then(()=>null,error=>error);
 await until(()=>t.calls.some(x=>x.register));let stopped=false;const stopping=t.player.stop().then(()=>{stopped=true;});
 await until(()=>t.calls.some(x=>x.close));registration.resolve(JSON.stringify({generation:t.generation,route:'/app/bluefin-media/'+t.generation+'/0'}));
 await until(()=>t.calls.some(x=>x.clear));assert.equal(stopped,false);assert.equal(t.plays,0);
 clear.resolve();await stopping;assert.equal((await playing).name,'AbortError');
});
test('TV cleanup failures retain the blocked owner and never start a replacement',async()=>{
 const t=fixture({https:true,closeError:true});await t.player.play('BFM1-fixture');
 await assert.rejects(t.player.stop(),/not acknowledged/);const count=t.calls.filter(x=>x.operation).length;
 await assert.rejects(t.player.play('BFM1-second'),/not acknowledged/);
 assert.equal(t.calls.filter(x=>x.operation).length,count);assert.equal(t.plays,1);
});
test('TV packaged formats without a native bounded streaming path close the grant explicitly',async()=>{
 const t=fixture({format:'m4a'});await assert.rejects(t.player.play('BFM1-fixture'),/cannot stream this audio format/);
 assert.deepEqual(t.calls.filter(x=>x.close).map(x=>x.close),[t.handle]);assert.equal(t.plays,0);assert.equal(t.player.active(),false);
});
test('TV Stop cancels decoder startup without waiting for a sourceopen event that will never arrive',async()=>{
 const t=fixture({holdSourceOpen:true}),playing=t.player.play('BFM1-fixture').then(()=>null,error=>error);
 await until(()=>t.sources.length===1);await t.player.stop();
 assert.equal((await playing).name,'AbortError');assert.equal(t.player.active(),false);assert.equal(t.plays,0);
 assert.equal(t.timers.size,0);assert.equal(t.intervals.size,0);
});
test('TV native streaming applies byte backpressure and keeps an in-buffer seek on the same exact grant',async()=>{
 const t=fixture({secondsPerChunk:.001});await t.player.play('BFM1-fixture');
 await until(()=>t.reads>=1024);await tick();
 assert(t.reads<=1025,'does not drain a 64 MiB grant into memory');assert.equal(t.calls.filter(x=>x.stream).length,1);
 const reads=t.reads;await t.player.seek(.4);assert.equal(t.element.currentTime,.4);
 assert.equal(t.calls.filter(x=>x.stream).length,1);assert.equal(t.reads,reads);
 await t.player.stop();assert.equal(t.calls.filter(x=>x.streamFreed).length,1);assert.equal(t.timers.size,0);
});
test('TV native streaming cancels an unparseable stream within the parser byte limit',async()=>{
 const t=fixture({secondsPerChunk:0});
 await assert.rejects(t.player.play('BFM1-fixture'),/no bounded frame progress/);
 assert(t.reads<=257);assert.equal(t.plays,0);assert.equal(t.player.active(),false);assert.equal(t.timers.size,0);
});
test('TV idle playback probes real grant bytes and retires after sender revocation',async()=>{
 const t=fixture();await t.player.play('BFM1-fixture');await until(()=>t.reads>=31);await tick();
 t.revoke();for(const item of [...t.intervals.values()])item.fn();
 await until(()=>t.faults.length===1);
 assert.match(t.faults[0].message,/revoked/i);assert.equal(t.player.active(),false);
 assert.equal(t.calls.filter(x=>x.operation?.operation==='peerOpen').length,1);
 assert(t.calls.some(x=>x.range==='bytes=0-0'));assert.equal(t.intervals.size,0);
});
test('TV malformed peer metadata still closes a returned opaque handle',async()=>{
 const value=deferred(),t=fixture({open:value});const playing=t.player.play('BFM1-fixture');
 value.resolve(JSON.stringify({handle:t.handle,issuer:'d'.repeat(64),item:{...t.item,byteLength:3*1024*1024*1024}}));
 await assert.rejects(playing,/Invalid shared song response/);assert.equal(t.calls.at(-1).close,t.handle);assert.equal(t.plays,0);
});
