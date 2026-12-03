'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
function runtime(controller,onRegister){
 const listeners=new Map(),registrations=[];let timer=0;
 const serviceWorker={controller,
  async register(url){registrations.push(url);await onRegister?.(serviceWorker,url);return {};},
  addEventListener(kind,fn){listeners.set(kind,fn);},
  removeEventListener(kind,fn){if(listeners.get(kind)===fn)listeners.delete(kind);}};
 const context={URL,document:{baseURI:'https://client.example/'},navigator:{serviceWorker},
  setTimeout:()=>++timer,clearTimeout:()=>{}};
 context.window=context;
 vm.runInNewContext(fs.readFileSync(path.join(__dirname,'../bootstrap.js'),'utf8'),context);
 return {runtime:context.BluefinRuntime,serviceWorker,listeners,registrations};
}
test('first media worker installation can claim and serve its registering page',async()=>{
 const state=runtime(null,(worker,url)=>{worker.controller={scriptURL:url};});
 await state.runtime.mediaWorker();
 assert.deepEqual(state.registrations,['https://client.example/media-worker.js']);
 assert.equal(state.listeners.size,0);
});
test('an older page retains its matching worker without registering a replacement',async()=>{
 const controller={scriptURL:'https://client.example/media-worker.js'};
 const state=runtime(controller);
 await state.runtime.mediaWorker();
 assert.deepEqual(state.registrations,[]);
 assert.equal(state.serviceWorker.controller,controller);
});
test('a newer page leaves the old controller intact and explains how to complete the update',async()=>{
 const controller={scriptURL:'https://client.example/media-worker-older.js'};
 const state=runtime(controller);
 await assert.rejects(state.runtime.mediaWorker(),/Close all Bluefin tabs and windows/);
 assert.deepEqual(state.registrations,['https://client.example/media-worker.js']);
 assert.equal(state.serviceWorker.controller,controller);
 assert.equal(state.listeners.size,0);
});
