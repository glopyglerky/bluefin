'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm'),fs=require('node:fs'),path=require('node:path');
const source=fs.readFileSync(path.join(__dirname,'../web/device-engine.js'),'utf8');
const {REQUIRED}=require('../tools/bundle-device-engine.cjs');
function fixture({bytes=new Uint8Array([0,97,115,109,1,0,0,0]),compileError=false}={}){
 let initialized=0,requests=0;
 const api=Object.fromEntries(REQUIRED.map(name=>[name,()=>{}]));
 api.webTVDeviceContext=()=>JSON.stringify({schema:1,kind:'https'});
 const context=vm.createContext({URL,Uint8Array,ArrayBuffer,WebAssembly,AbortController,setTimeout,clearTimeout,
  location:new URL('https://tv.example.test/app/index.html'),document:{baseURI:'https://tv.example.test/app/index.html'},
  crypto:{subtle:{}},indexedDB:{},navigator:{locks:{request(){}}},BluefinTVDeviceEngineModule:api,
  fetch:async(url,options)=>{requests++;assert.equal(url,'https://tv.example.test/app/device-engine/bluefin_universal_bg.wasm');
   assert.equal(options.credentials,'omit');assert.equal(options.redirect,'error');let read=false;
   return {ok:true,url,body:{getReader:()=>({read:async()=>read?{done:true}:(read=true,{done:false,value:bytes}),cancel:async()=>{}})}};
  }});
 // The loader owns a fresh copy after its bounded read; compare its bytes.
 api.default=async value=>{initialized++;assert.deepEqual(Array.from(value.module_or_path),Array.from(bytes));if(compileError)throw new WebAssembly.CompileError('synthetic unsupported instruction');};
 vm.runInContext(source,context);
 return {engine:context.BluefinTVDeviceEngine,get initialized(){return initialized;},get requests(){return requests;}};
}
test('a TV runtime that rejects the packaged Wasm gets a useful failure with no fallback',async()=>{
 for(const options of [{bytes:new Uint8Array([0,97,115,109,1,0,0,1])},{compileError:true}]){
  const f=fixture(options);
  await assert.rejects(f.engine.load(),/cannot compile Bluefin.*Update the TV software/);
  await assert.rejects(f.engine.load(),/cannot compile Bluefin/);
  assert.equal(f.requests,1,'a failed package never opens an alternate transport');
  assert.equal(f.initialized,options.compileError?1:0);
 }
});
test('the qualified local Wasm bytes initialize the shared engine only once',async()=>{
 const f=fixture();const [a,b]=await Promise.all([f.engine.load(),f.engine.load()]);
 assert.equal(a,b);assert.equal(f.initialized,1);assert.equal(f.requests,1);
});
