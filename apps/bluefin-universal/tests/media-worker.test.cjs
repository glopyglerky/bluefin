// Security contract tests. Actual decoder acceptance uses generated media.
const {test}=require('node:test');const assert=require('node:assert/strict');const vm=require('node:vm');const fs=require('node:fs');const {webcrypto}=require('node:crypto');
function setup(){
 const events={},requests=[];const scope={location:new URL('https://client.example/media-worker.js'),clients:{claim:async()=>{},get:async id=>({id,url:'https://client.example/'})},skipWaiting:()=>{},addEventListener:(kind,fn)=>events[kind]=fn};
 const context=vm.createContext({self:scope,URL,Headers,Response,ReadableStream,TextDecoder,Uint8Array,AbortController,MessageChannel,crypto:webcrypto,setTimeout,clearTimeout,fetch:async(url,options)=>{requests.push({url,options});return new Response('original synthetic bytes',{headers:{'Content-Type':'video/mp4'}});}});
 vm.runInContext(fs.readFileSync(require('node:path').join(__dirname,'../media-worker.js'),'utf8'),context);
 const message=async(id,data)=>{let promise,result;events.message({source:{id},data,ports:[{postMessage:r=>result=r}],waitUntil:p=>promise=p});await promise;return result;};
 const get=async(id,path,options)=>{let result;events.fetch({clientId:id,request:new Request('https://client.example'+path,options),respondWith:p=>result=p});return result;};
 return {message,get,context,requests,scope};
}
const plan={prefix:'/root/Videos/abc/',url:'https://server.example/root/Videos/abc/stream?ApiKey=discard'};
test('client binding, standard header, query stripping and acknowledged retirement',async()=>{
 const s=setup();const ack=await s.message('a',{op:'start',base:'https://server.example/root/',authorization:'MediaBrowser Client="Synthetic", Device="Browser", DeviceId="original", Version="1", Token="synthetic"',plan});assert.equal(ack.ok,true);
 assert.equal((await s.get('b',ack.route)).status,403);
 const response=await s.get('a',ack.route);assert.equal(await response.text(),'original synthetic bytes');
 assert.equal(s.requests.length,1);const {url,options}=s.requests[0];assert.equal(url,'https://server.example/root/Videos/abc/stream');assert(options.headers.has('Authorization'));assert(!options.headers.has('X-Emby-Token'));assert.equal(options.credentials,'omit');assert.equal(options.redirect,'error');
 const clear=await s.message('a',{op:'clear'});assert.equal(clear.cleared,true);assert.equal((await s.get('a',ack.route)).status,403);assert.equal(vm.runInContext('sessions.size',s.context),0);
});
test('replacement retires old capability and rejects origin/path/credential injection',async()=>{
 const s=setup(),start={op:'start',base:'https://server.example/root/',authorization:'MediaBrowser Client="Synthetic", Token="synthetic"',plan};
 const old=await s.message('a',start);const next=await s.message('a',start);assert.equal((await s.get('a',old.route)).status,403);assert.equal((await s.get('a',next.route+'?api_key=evil')).status,403);
 for(const url of ['https://evil.example/root/Videos/abc/stream','https://server.example/root/Users/private','https://server.example/root/Videos/abc/%2fprivate']){const result=await s.message('a',{...start,plan:{...plan,url}});assert.equal(result.ok,false);}
 const invalid=await s.message('a',{...start,authorization:'MediaBrowser Client="x"\r\nCookie: bad'});assert.equal(invalid.ok,false);await s.message('a',{op:'clear'});
});
test('HLS nested resources, keys and variants stay pinned and opaque',async()=>{
 const s=setup(),ack=await s.message('a',{op:'start',base:'https://server.example/root/',authorization:'MediaBrowser Client="Synthetic"',plan});assert(ack.ok);
 const text=vm.runInContext('rewrite(sessions.get("a"),"#EXTM3U\\n#EXT-X-KEY:METHOD=AES-128,URI=\\\"key.bin?api_key=discard\\\"\\nsegment.ts\\n","https://server.example/root/Videos/abc/master.m3u8")',s.context);
 assert(!text.includes('server.example'));assert(!text.includes('api_key'));assert(text.includes('URI="/bluefin-media/'));
 assert.throws(()=>vm.runInContext('rewrite(sessions.get("a"),"#EXTM3U\\nhttps://evil.example/a.ts","https://server.example/root/Videos/abc/master.m3u8")',s.context));await s.message('a',{op:'clear'});
});
test('sliding live resources stay bounded without a total-session resource deadline',async()=>{
 const s=setup(),ack=await s.message('a',{op:'start',base:'https://server.example/root/',authorization:'MediaBrowser Client="Synthetic"',plan});assert(ack.ok);
 const count=vm.runInContext('(()=>{const s=sessions.get("a");for(let n=0;n<5000;n++)resource(s,`segment${n}.ts`,"https://server.example/root/Videos/abc/master.m3u8");return s.resources.size;})()',s.context);
 assert.equal(count,2048);assert.equal((await s.get('a',ack.route)).status,200);await s.message('a',{op:'clear'});
});


test('standalone peer worker accepts only an opaque handle and no credential or URL fields',async()=>{
 const s=setup(),handle='bluefin-peer-v1:'+'a'.repeat(64);
 for(const extra of [{authorization:'secret'},{base:'https://provider.example/'},{plan:{url:'https://provider.example/audio'}},{meshHandle:'bluefin-mesh-v1:'+'b'.repeat(64)}]){
  assert.equal((await s.message('a',{op:'start-peer',handle,...extra})).ok,false);
 }
 assert.equal(s.requests.length,0);assert.equal(vm.runInContext('sessions.size',s.context),0);
 const accepted=await s.message('a',{op:'start-peer',handle});assert.equal(accepted.ok,true);
 assert.equal((await s.get('b',accepted.route)).status,403);
 await s.message('a',{op:'clear-peer',generation:accepted.generation});
});
test('standalone peer ranges use window-bound backpressure without network or account authority',async()=>{
 const s=setup(),handle='bluefin-peer-v1:'+'a'.repeat(64),messages=[];
 s.scope.clients.get=async id=>({id,url:'https://client.example/',postMessage(message,ports){
  messages.push(message);const port=ports[0];let pulled=false;
  port.onmessage=event=>{
   if(event.data.op==='cancel'){port.close();return;}
   if(event.data.op==='pull'&&!pulled){pulled=true;port.postMessage({type:'chunk',bytes:new Uint8Array([2,3,4])});}
   else if(event.data.op==='pull'){port.postMessage({type:'end'});port.close();}
  };
  port.postMessage({type:'head',status:206,headers:[['Content-Type','audio/mpeg'],['Content-Length','3'],['Content-Range','bytes 2-4/10'],['Authorization','discard']]});
 }});
 const old=await s.message('a',{op:'start-peer',handle});
 const response=await s.get('a',old.route,{headers:{Range:'bytes=2-4'}});
 assert.equal(response.status,206);assert.deepEqual([...new Uint8Array(await response.arrayBuffer())],[2,3,4]);
 assert.equal(response.headers.has('Authorization'),false);assert.equal(s.requests.length,0);
 assert.deepEqual(Object.keys(messages[0]).sort(),['handle','method','op','range']);assert.equal(messages[0].range,'bytes=2-4');
 const next=await s.message('a',{op:'start-peer',handle:'bluefin-peer-v1:'+'b'.repeat(64)});
 await s.message('a',{op:'clear-peer',generation:old.generation});
 assert.equal(vm.runInContext('sessions.get("a").generation',s.context),next.generation);
 await s.message('a',{op:'clear-peer',generation:next.generation});assert.equal((await s.get('a',next.route)).status,403);
});
