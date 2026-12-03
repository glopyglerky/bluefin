'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm'),fs=require('node:fs'),path=require('node:path');
const implementation=fs.readFileSync(path.join(__dirname,'../web/account-media.js'),'utf8');
const root='/Bluefin/TV/v1/media/'+'a'.repeat(64)+'/0';
const deferred=()=>{let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b;});return {promise,resolve,reject};};
const tick=()=>new Promise(setImmediate);

function fixture(){
  let now=0,serial=0,player,manifestParsed=0;const timers=new Map(),calls=[],faults=[];
  const segment=deferred(),segmentStarted=deferred();
  class Element extends EventTarget{
    constructor(){super();this.paused=true;this.currentTime=0;this.duration=NaN;}
    async play(){this.paused=false;}pause(){this.paused=true;}load(){}removeAttribute(){}
  }
  class Hls{
    static Events={ERROR:'error',MANIFEST_PARSED:'parsed'};static isSupported(){return true;}
    constructor(config){this.config=config;this.handlers=new Map();this.loaders=[];player=this;}
    on(name,callback){this.handlers.set(name,callback);}attachMedia(){}
    loadSource(url){
      this.load({url,responseType:'text'},{
        onSuccess:response=>{assert.match(response.data,/^#EXTM3U/);manifestParsed++;this.handlers.get(Hls.Events.MANIFEST_PARSED)();},
        onError:()=>{throw Error('The fixture manifest did not load.');},onTimeout:()=>{throw Error('The fixture manifest timed out.');}
      });
    }
    load(context,callbacks){const loader=new this.config.loader();this.loaders.push(loader);loader.load(context,{},callbacks);return loader;}
    destroy(){for(const loader of this.loaders)loader.destroy();}
  }
  const api={async webTVAccountStream(handle,route,range){
    calls.push({handle,route,range});let sent=false;
    const stalled=route.endsWith('/1');
    return {head:()=>JSON.stringify({status:200,headers:[]}),
      next(){
        if(stalled){segmentStarted.resolve();return segment.promise;}
        if(sent)return Promise.resolve(null);sent=true;
        return Promise.resolve(new TextEncoder().encode('#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n1\n'));
      },cancel(){calls.push({cancel:route});},free(){calls.push({free:route});}
    };
  }};
  const context=vm.createContext({URL,Uint8Array,TextDecoder,AbortController,BluefinTVHls:Hls,
    performance:{now:()=>now},
    setTimeout(fn,delay){const id=++serial;timers.set(id,{fn,at:now+delay});return id;},clearTimeout(id){timers.delete(id);}
  });
  vm.runInContext(implementation,context);
  const account={session:{handle:'bluefin-mesh-v1:'+'b'.repeat(64)}};
  const media=context.BluefinTVAccountMedia.create({engine:async()=>api,account,element:new Element(),failed:error=>faults.push(error)});
  return {media,account,calls,timers,segment,segmentStarted,faults,resource:context.BluefinTVAccountMedia.resource,
    get player(){return player;},get manifestParsed(){return manifestParsed;},
    advance(duration){
      const until=now+duration;
      for(;;){const next=[...timers].filter(([,value])=>value.at<=until).sort((a,b)=>a[1].at-b[1].at)[0];
        if(!next)break;timers.delete(next[0]);now=next[1].at;next[1].fn();}
      now=until;
    }
  };
}

async function stalledSegment(){
  const t=fixture();await t.media.play(root,'video',()=>true);assert.equal(t.manifestParsed,1);
  const events=[],context={url:'https://bluefin.invalid'+root.slice(0,-1)+'1',responseType:'arraybuffer'};
  const loader=t.player.load(context,{onSuccess:()=>events.push('success'),onError:()=>events.push('error'),
    onTimeout:(stats,received,details)=>{assert.equal(stats,loader.stats);assert.equal(received,context);assert.equal(details,null);events.push('timeout');}});
  await t.segmentStarted.promise;return {...t,loader,events};
}

test('a stalled segment after MANIFEST_PARSED reports one timeout without waiting for the read to settle',async()=>{
  const t=await stalledSegment();t.advance(20000);
  assert.deepEqual(t.events,['timeout']);assert(t.calls.some(call=>call.cancel?.endsWith('/1')));
  t.advance(60000);await t.media.stop();assert.deepEqual(t.events,['timeout']);assert.equal(t.timers.size,0);
});

test('late segment rejection after timeout cannot deliver a second terminal callback',async()=>{
  const t=await stalledSegment();t.advance(20000);assert.deepEqual(t.events,['timeout']);
  t.segment.reject(Error('The cancelled read finally settled.'));await tick();t.advance(60000);
  assert.deepEqual(t.events,['timeout']);await t.media.stop();
});

test('explicit HLS abort and player teardown stay silent even when the cancelled read settles late',async()=>{
  for(const action of ['abort','destroy','stop']){
    const t=await stalledSegment();if(action==='stop')await t.media.stop();else t.loader[action]();
    assert.equal(t.timers.size,0,action+' clears its deadline immediately');
    t.segment.reject(Error('The read was explicitly cancelled.'));await tick();t.advance(60000);
    assert.deepEqual(t.events,[],action);await t.media.stop();
  }
});

test('PQ media resource IDs use literal routes and canonical unsigned 32-bit decimal values',()=>{
  const {resource}=fixture();
  for(const id of ['0','1','123','4294967295'])for(const candidate of [id,root.slice(0,-1)+id,'https://bluefin.invalid'+root.slice(0,-1)+id]){
    assert.equal(resource(root,candidate),root.slice(1,-1)+id);
  }
  for(const bad of ['00','01','4294967296','9999999999','-1','1.0','1e1','0x1']){
    assert.throws(()=>resource(root,bad));assert.throws(()=>resource(root,root.slice(0,-1)+bad));
    assert.throws(()=>resource(root.slice(0,-1)+bad,root));
  }
});

test('PQ media rejects traversal, escapes and parser-trimmed characters before URL normalization',()=>{
  const {resource}=fixture(),prefix=root.slice(0,-1);
  for(const candidate of ['./1','0/../1','%31','%2e/1','0/%2E%2E/1','0\\..\\1',prefix+'./1',prefix+'0/../1',
    prefix+'%2e/1',prefix+'0/%2e%2e/1',prefix+'0\\..\\1',' '+prefix+'1',prefix+'1\t',prefix+'\n1',
    prefix+'1?token=x',prefix+'1#x',root.replace('a'.repeat(64),'c'.repeat(64)),
    'https://elsewhere.invalid'+root,'https://bluefin.invalid:443'+root,'//bluefin.invalid'+root]){
    assert.throws(()=>resource(root,candidate),candidate);
  }
  for(const badRoot of [prefix+'./0',prefix+'1/../0',prefix+'%2e/0',prefix+'1\\..\\0',' '+root,root+'\t',
    'https://elsewhere.invalid'+root])assert.throws(()=>resource(badRoot,root),badRoot);
});
