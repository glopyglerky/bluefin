'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const {webcrypto}=require('node:crypto');
function platform({autoReady=true}={}){
 let delay=null;const audios=[],revoked=[],events={};
 class BrowserBlob extends Blob{
  get size(){return super.size;}
  async arrayBuffer(){if(delay)await delay;return super.arrayBuffer();}
 }
 class BrowserFile extends BrowserBlob{
  #name;constructor(parts,name){super(parts);this.#name=name;}get name(){return this.#name;}
 }
 class PlatformURL extends URL{
  static createObjectURL(){return 'blob:https://bluefin.test/fixture';}
  static revokeObjectURL(value){revoked.push(value);}
 }
 const controller={scriptURL:'https://bluefin.test/web/bluefin/media-worker.js'};
 const context=vm.createContext({Blob:BrowserBlob,File:BrowserFile,URL:PlatformURL,Uint8Array,crypto:webcrypto,setTimeout,clearTimeout,
  navigator:{serviceWorker:{controller,addEventListener:(name,fn)=>events[name]=fn}},
  document:{baseURI:'https://bluefin.test/web/bluefin/',createElement(){
   const listeners=new Map(),audio={duration:1,addEventListener:(name,fn)=>listeners.set(name,fn),removeEventListener:name=>listeners.delete(name),
    pause(){},removeAttribute(){},load(){if(autoReady&&audio.src)queueMicrotask(()=>listeners.get('canplay')?.());},ready(){listeners.get('canplay')?.();}};
   audios.push(audio);return audio;
  }}});
 vm.runInContext(fs.readFileSync(path.join(__dirname,'../device-peer-media-platform.js'),'utf8').replace(/\bexport /g,'')+
  '\nglobalThis.api={openOwnedPeerFile,readOwnedPeerFile,closeOwnedPeerFile,cancelOwnedPeerImport,setPeerMediaHandler};',context);
 return {api:context.api,File:BrowserFile,audios,revoked,events,controller,setDelay:value=>delay=value};
}
test('peer file platform accepts native Files only and reads bounded immutable slices',async()=>{
 const p=platform();await assert.rejects(p.api.openOwnedPeerFile('https://provider.example/audio.mp3'),/file picker/);
 await assert.rejects(p.api.openOwnedPeerFile({name:'copied.mp3',size:10}),/file picker/);
 await assert.rejects(p.api.openOwnedPeerFile(new p.File([],'empty.mp3')),/unavailable/);
 const file=new p.File(['ID3abcdefghij'],'owned.mp3'),record=JSON.parse(await p.api.openOwnedPeerFile(file));
 assert.equal(record.name,'owned.mp3');assert.equal(record.bytes,13);assert.equal(p.revoked.length,1);
 assert.deepEqual([...await p.api.readOwnedPeerFile(record.handle,3,4)],[97,98,99,100]);
 await assert.rejects(p.api.readOwnedPeerFile(record.handle,0,1024*1024+1),/unavailable/);
 await assert.rejects(p.api.openOwnedPeerFile(file),/Stop sharing/);
 p.api.closeOwnedPeerFile(record.handle);await assert.rejects(p.api.readOwnedPeerFile(record.handle,0,1),/unavailable/);
});
test('closing a peer file fences an already pending local slice',async()=>{
 const p=platform(),record=JSON.parse(await p.api.openOwnedPeerFile(new p.File(['ID3payload'],'owned.mp3')));
 let finish;p.setDelay(new Promise(resolve=>finish=resolve));
 const reading=p.api.readOwnedPeerFile(record.handle,0,4);p.api.closeOwnedPeerFile(record.handle);finish();
 await assert.rejects(reading,/unavailable/);
});
test('cancelled decoder preparation never admits a grant file',async()=>{
 const p=platform({autoReady:false}),opening=p.api.openOwnedPeerFile(new p.File(['ID3payload'],'owned.mp3'));
 p.api.cancelOwnedPeerImport();p.audios[0].ready();await assert.rejects(opening,/unavailable/);assert.equal(p.revoked.length,1);
});
test('peer worker bridge rejects copied controllers, URLs and credential decorations',async()=>{
 const p=platform();let calls=0;p.api.setPeerMediaHandler(async()=>{calls++;throw Error('unexpected');});
 const valid={op:'bluefin-peer-read',handle:'bluefin-peer-v1:'+'a'.repeat(64),method:'GET',range:''};
 for(const [data,source]of [[{...valid,url:'https://provider.example/audio'},p.controller],[{...valid,authorization:'secret'},p.controller],[valid,{scriptURL:p.controller.scriptURL}]]){
  const sent=[],port={postMessage:value=>sent.push(value),close(){}};
  await p.events.message({data,source,ports:[port]});assert.equal(sent[0].type,'error');
 }
 assert.equal(calls,0);
});
