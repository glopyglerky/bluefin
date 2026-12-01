import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import {readFileSync} from 'node:fs';

const source = readFileSync(new URL('../src/handlers/bluefin_account_web/mesh-passkey.js', import.meta.url), 'utf8');
const challenge = 'a'.repeat(64), secret = 'b'.repeat(64);
const credential = {toJSON: () => ({id:'test-credential',type:'public-key',response:{proof:'fixture'}})};
const assertion = {kind:'assertion',publicKey:{challenge:'test',rpId:'accounts.example'}};
const registration = {kind:'registration',publicKey:{challenge:'test',user:{id:'user-id',name:'viewer'}}};
function element() {
  return {hidden:true,disabled:false,value:'',textContent:'',handlers:new Map(),
    addEventListener(name,handler){this.handlers.set(name,handler);},
    focus(){this.focused=true;}};
}
async function page({options=assertion,post,authenticate=async()=>credential,create=async()=>credential,
  returnOrigin,returnNonce='c'.repeat(64),rawReturn}={}) {
  const nodes = Object.fromEntries(['status','continue','return','account','username','password','verify-account'].map(name=>[name,element()]));
  nodes.account.elements = {namedItem:name=>nodes[name]};
  nodes.account.reportValidity = () => nodes.password.value.length>0;
  const calls = {get:0,create:0,requests:[]};
  const suffix=rawReturn ?? (returnOrigin ? '.web.'+Buffer.from(returnOrigin).toString('base64url')+'.'+returnNonce : '');
  const location = {protocol:'https:',pathname:'/Bluefin/Accounts/Mesh/Passkey',search:suffix?'?client=web':'',hash:'#'+challenge+'.'+secret+suffix};
  const messages=new Map();
  const fakeWindow={PublicKeyCredential:null,
    addEventListener(name,handler){messages.set(name,handler);},
    removeEventListener(name,handler){if(messages.get(name)===handler)messages.delete(name);}};

  const PublicKeyCredential = {
    parseCreationOptionsFromJSON:value=>value,
    parseRequestOptionsFromJSON:value=>value,
  };
  fakeWindow.PublicKeyCredential=PublicKeyCredential;
  const context = vm.createContext({
    document:{querySelector:selector=>nodes[selector.slice(1)]},location,
    history:{replaceState(){}},URLSearchParams,URL,TextDecoder,Uint8Array,atob,btoa,
    PublicKeyCredential,window:fakeWindow,
    navigator:{credentials:{
      get:async options=>{calls.get++;return authenticate(options,calls.get);},
      create:async options=>{calls.create++;return create(options,calls.create);},
    }},
    fetch:async(url,init)=>{
      const body=JSON.parse(init.body);
      calls.requests.push({url,body,passwordCleared:nodes.password.value==='',credentials:init.credentials,cache:init.cache,redirect:init.redirect});
      const result=post ? await post(url,body,nodes) : url.endsWith('/Options') ? {status:200,body:options} : {status:204};
      return {ok:result.status>=200&&result.status<300,status:result.status,json:async()=>result.body};
    },
  });
  vm.runInContext(source,context,{filename:'mesh-passkey.js'});
  const settle=async()=>{for(let i=0;i<4;i++)await new Promise(setImmediate);};
  await settle();
  return {nodes,calls,location,settle,
    async message(event){messages.get('message')?.(event);await settle();},
    async click(){await nodes.continue.handlers.get('click')();await settle();},
    async submit(value){nodes.password.value=value;await nodes.account.handlers.get('submit')({preventDefault(){}});await settle();}};
}

test('existing passkey prompts once automatically and returns to the originating connection',async()=>{
  const p=await page();
  assert.equal(p.calls.get,1);assert.equal(p.calls.create,0);
  assert.equal(p.location.href,'bluefin://mesh-passkey/'+challenge);
  assert.equal(p.nodes.continue.hidden,true);
  assert.deepEqual(p.calls.requests.map(r=>r.url),['./Passkey/Options','./Passkey/Verify']);
  for(const request of p.calls.requests){
    assert.equal(request.credentials,'omit');assert.equal(request.cache,'no-store');assert.equal(request.redirect,'error');
  }
});

test('first passkey waits for account verification then opens creation without another choice',async()=>{
  const p=await page({post:async(url,body)=>{
    if(url.endsWith('/Verify'))return {status:204};
    return {status:200,body:body.password ? registration : {kind:'account_verification',username:'viewer',publicKey:null}};
  }});
  assert.equal(p.calls.get,0);assert.equal(p.calls.create,0);
  assert.equal(p.nodes.account.hidden,false);assert.equal(p.nodes.username.value,'viewer');
  await p.submit('test-password');
  assert.equal(p.calls.create,1);assert.equal(p.calls.get,0);
  assert.equal(p.nodes.password.value,'');
  const proof=p.calls.requests.find(r=>r.body.password);
  assert.equal(proof.passwordCleared,true);
  assert.deepEqual(Object.keys(proof.body).sort(),['challenge','password','secret']);
  assert.equal(p.location.href,'bluefin://mesh-passkey/'+challenge);
});

test('wrong account password stays in Connect and never starts credential creation',async()=>{
  const p=await page({post:async(url,body)=>body.password
    ? {status:401,body:{error:'unauthorized'}}
    : {status:200,body:{kind:'account_verification',username:'viewer',publicKey:null}}});
  await p.submit('wrong-password');
  assert.equal(p.calls.get,0);assert.equal(p.calls.create,0);
  assert.equal(p.nodes.password.value,'');
  assert.equal(p.nodes.account.hidden,false);
  assert.equal(p.nodes['verify-account'].disabled,false);
  assert.match(p.nodes.status.textContent,/couldn't verify/);
  assert.equal(p.calls.requests.length,2);
});

test('canceled automatic authentication leaves one explicit retry and never loops',async()=>{
  const p=await page({authenticate:async(options,attempt)=>{
    if(attempt===1){const error=new Error('canceled');error.name='NotAllowedError';throw error;}
    return credential;
  }});
  assert.equal(p.calls.get,1);
  assert.equal(p.nodes.continue.hidden,false);assert.equal(p.nodes.continue.disabled,false);
  assert.equal(p.calls.requests.length,1);
  await p.settle();assert.equal(p.calls.get,1);
  await p.click();assert.equal(p.calls.get,2);
  assert.equal(p.calls.requests.length,2);
  assert.equal(p.location.href,'bluefin://mesh-passkey/'+challenge);
});

test('canceled registration does not verify a credential or lose its same-page retry',async()=>{
  const p=await page({options:registration,create:async(options,attempt)=>{
    if(attempt===1){const error=new Error('canceled');error.name='NotAllowedError';throw error;}
    return credential;
  }});
  assert.equal(p.calls.create,1);assert.equal(p.calls.requests.length,1);
  await p.settle();assert.equal(p.calls.create,1);
  await p.click();assert.equal(p.calls.create,2);assert.equal(p.calls.requests.length,2);
});

test('a credential created elsewhere switches verification to the existing passkey',async()=>{
  const p=await page({post:async(url,body)=>url.endsWith('/Verify') ? {status:204} :
    {status:200,body:body.password ? assertion : {kind:'account_verification',username:'viewer',publicKey:null}}});
  await p.submit('test-password');
  assert.equal(p.calls.get,1);assert.equal(p.calls.create,0);
});

test('invalid account verification options do not prompt or request credentials',async()=>{
  const p=await page({options:{kind:'account_verification',publicKey:null}});
  assert.equal(p.calls.get,0);assert.equal(p.calls.create,0);
  assert.equal(p.nodes.account.hidden,true);
  assert.match(p.nodes.status.textContent,/could not identify/);
});

test('account signup registration still opens its platform prompt automatically',async()=>{
  const p=await page({options:registration});
  assert.equal(p.calls.create,1);assert.equal(p.calls.get,0);
  assert.equal(p.location.href,'bluefin://mesh-passkey/'+challenge);
});


function returnSource() {
  return {replies:[],postMessage(data,origin){this.replies.push({data:JSON.parse(JSON.stringify(data)),origin});}};
}
function handshake(source,origin='https://app.example',overrides={}) {
  return {source,origin,data:{type:'bluefin-connect-return/v1',challenge,nonce:'c'.repeat(64),...overrides}};
}

test('web return sends no completion before verification and pins the first matching parent',async()=>{
  let approve;
  const p=await page({returnOrigin:'https://app.example',authenticate:()=>new Promise(resolve=>{approve=resolve;})});
  const parent=returnSource(),other=returnSource();
  await p.message(handshake(parent));
  await p.message(handshake(other));
  assert.equal(parent.replies.length,0);assert.equal(other.replies.length,0);
  approve(credential);await p.settle();
  assert.deepEqual(parent.replies,[{origin:'https://app.example',data:{
    type:'bluefin-connect-verified/v1',challenge,nonce:'c'.repeat(64),
  }}]);
  assert.equal(other.replies.length,0);
  assert.equal(p.location.href,undefined);
  await p.message(handshake(parent));assert.equal(parent.replies.length,1);
  assert.equal(JSON.stringify(parent.replies).includes(secret),false);
  assert.equal(JSON.stringify(parent.replies).includes('test-credential'),false);
});

test('web return rejects wrong origins, nonces, challenges and unexpected fields',async()=>{
  const p=await page({returnOrigin:'https://app.example'});
  const parent=returnSource();
  await p.message(handshake(parent,'https://unrelated.example'));
  await p.message(handshake(parent,'https://app.example',{nonce:'d'.repeat(64)}));
  await p.message(handshake(parent,'https://app.example',{challenge:'d'.repeat(64)}));
  await p.message(handshake(parent,'https://app.example',{secret}));
  await p.message(handshake(null));
  assert.equal(parent.replies.length,0);
  // A valid late handshake receives the already-verified result exactly once.
  await p.message(handshake(parent));assert.equal(parent.replies.length,1);
  await p.message(handshake(parent));assert.equal(parent.replies.length,1);
});

test('a canceled passkey never notifies the bound web parent',async()=>{
  const p=await page({returnOrigin:'https://app.example',authenticate:async()=>{
    const error=new Error('canceled');error.name='NotAllowedError';throw error;
  }});
  const parent=returnSource();
  await p.message(handshake(parent));await p.settle();
  assert.equal(parent.replies.length,0);assert.equal(p.calls.get,1);
  assert.equal(p.calls.requests.length,1);
});

test('web return supports the same origin without weakening source or nonce binding',async()=>{
  const p=await page({returnOrigin:'https://accounts.example'});
  const parent=returnSource();
  await p.message(handshake(parent,'https://app.example'));
  assert.equal(parent.replies.length,0);
  await p.message(handshake(parent,'https://accounts.example'));
  assert.equal(parent.replies.length,1);
  assert.equal(parent.replies[0].origin,'https://accounts.example');
});

test('malformed opt-in return contracts refuse the request before any network effect',async()=>{
  const invalid=[
    '.web.'+Buffer.from('http://app.example').toString('base64url')+'.'+'c'.repeat(64),
    '.web.'+Buffer.from('https://app.example/path').toString('base64url')+'.'+'c'.repeat(64),
    '.web.'+Buffer.from('https://app.example').toString('base64url')+'.short',
    '.web.invalid.'+'c'.repeat(64)+'.extra',
  ];
  for(const rawReturn of invalid){
    const p=await page({rawReturn});
    assert.equal(p.calls.requests.length,0);assert.equal(p.calls.get,0);assert.equal(p.calls.create,0);
  }
});

test('lost Verify reply resumes a web popup using only its verified status',async()=>{
  const p=await page({returnOrigin:'https://app.example',options:{kind:'verified'}});
  const parent=returnSource();
  await p.message(handshake(parent));
  assert.equal(parent.replies.length,1);
  assert.equal(p.calls.get,0);assert.equal(p.calls.create,0);
  assert.deepEqual(p.calls.requests.map(r=>r.url),['./Passkey/Options']);
});

test('lost Verify reply resumes a native callback without another prompt',async()=>{
  const p=await page({options:{kind:'verified'}});
  assert.equal(p.calls.get,0);assert.equal(p.calls.create,0);
  assert.equal(p.location.href,'bluefin://mesh-passkey/'+challenge);
  assert.equal(p.calls.requests.length,1);
});
