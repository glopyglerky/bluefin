// The TV presentation owns an opaque account handle. The port owns identity,
// authentication, server routing and the durable Connect retry journal.
(function(root){'use strict';
const handle=/^bluefin-mesh-v1:(?:[a-f0-9]{32}|[a-f0-9]{64})$/;
const stopped=()=>Object.assign(Error('The TV account changed or the request was cancelled.'),{name:'AbortError'});
function route(input){
  if(typeof input!=='string'||input.length>8192||!input.startsWith('/')||input.startsWith('//')||/[\\#\x00-\x1f]/.test(input))throw Error('Invalid account route.');
  const url=new URL(input,'https://bluefin.invalid');
  if(url.origin!=='https://bluefin.invalid'||url.pathname.includes('%')||input.split('?')[0].includes('..'))throw Error('Invalid account route.');
  const query=Array.from(url.searchParams);
  if(query.some(([name])=>/^(api_?key|token|access_token|authorization|x-emby-token|x-emby-authorization)$/i.test(name)))throw Error('Credentials are not account query parameters.');
  return {path:url.pathname.slice(1),query};
}
function create({invoke,cancel=()=>{}}){
  if(typeof invoke!=='function')throw Error('The native PQ account port is unavailable.');
  let session=null,revision=0,transition=false,visible=true;
  const listeners=new Set();
  const notify=()=>{for(const listener of listeners)listener(session);};
  const current=(owner,version)=>visible&&session===owner&&revision===version;
  let activeReads=0;const waiting=[];
  function cancelQueued(){for(const entry of waiting.splice(0)){entry.clean();entry.reject(stopped());}}
  function releaseRead(){
    activeReads--;
    while(waiting.length){const entry=waiting.shift();entry.clean();
      if(!current(entry.owner,entry.version)||entry.signal?.aborted){entry.reject(stopped());continue;}
      activeReads++;entry.resolve();break;
    }
  }
  async function read(owner,version,signal,work){
    if(!current(owner,version)||signal?.aborted)throw stopped();
    if(activeReads<4)activeReads++;
    else await new Promise((resolve,reject)=>{
      if(waiting.length>=64){reject(Error('The TV account request queue is full.'));return;}
      const entry={owner,version,signal,resolve,reject,clean:()=>signal?.removeEventListener('abort',abort)};
      const abort=()=>{const index=waiting.indexOf(entry);if(index>=0){waiting.splice(index,1);entry.clean();reject(stopped());}};
      waiting.push(entry);signal?.addEventListener('abort',abort,{once:true});if(signal?.aborted)abort();
    });
    try {if(!current(owner,version)||signal?.aborted)throw stopped();return await work();}
    catch(error){if(!current(owner,version)||signal?.aborted)throw stopped();throw error;}
    finally {releaseRead();}
  }
  async function control(op,fields={}){
    if(!visible)throw stopped();if(transition)throw Error('The saved account operation is still finishing.');
    transition=true;const version=revision;
    try{
      const result=await invoke({op,...fields});
      if(version!==revision||!visible)throw stopped();
      if(result?.kind==='connected'){
        if(!handle.test(result.handle)||!/^[a-f0-9-]{32,36}$/i.test(result.user||''))throw Error('Invalid native account owner.');
        session=Object.freeze({handle:result.handle,user:result.user});cancelQueued();notify();
      }else if(result?.kind==='empty'){session=null;cancelQueued();notify();}
      return result;
    }finally{transition=false;}
  }
  async function request(path,method='GET',body,signal){
    if(signal?.aborted)throw stopped();const owner=session,version=revision;
    if(!owner||!visible)throw Error('Connect this TV to your library first.');
    const admitted={op:'request',handle:owner.handle,method,...route(path),body:body??null};
    const value=await read(owner,version,signal,()=>invoke(admitted,signal));
    if(!current(owner,version)||signal?.aborted)throw stopped();return value;
  }
  async function scoped(op,fields={}){
    const owner=session,version=revision;if(!owner||!visible)throw stopped();
    const work=()=>invoke({op,handle:owner.handle,...fields});
    let result;try{result=await (op==='stopMedia'?work():read(owner,version,undefined,work));}
    catch(error){if(op!=='stopMedia'&&!current(owner,version))throw stopped();throw error;}
    if(!current(owner,version))throw stopped();return result;
  }
  async function suspend(){
    revision++;visible=false;session=null;cancelQueued();notify();cancel();
    await invoke({op:'suspend'});
  }
  async function logout(){
    const owner=session;revision++;session=null;cancelQueued();notify();cancel();
    if(owner)await invoke({op:'logout',handle:owner.handle});
    else await invoke({op:'discard'});
  }
  return {
    get session(){return session;},get busy(){return transition;},
    subscribe(fn){listeners.add(fn);fn(session);return()=>listeners.delete(fn);},
    begin(code){if(typeof code!=='string'||code.length>3072)throw Error('Enter the complete Bluefin connection code.');return control('begin',{code:code.trim()});},
    resume(){visible=true;return control('resume');},proceed(){return control('proceed');},
    requestAccess(){return control('requestAccess');},approvalStatus(){return control('approvalStatus');},
    async discard(){revision++;session=null;cancelQueued();notify();cancel();return invoke({op:'discard'});},
    qr(code){return invoke({op:'qr',code});},
    request,artwork(item,backdrop=false){return scoped('artwork',{item,backdrop});},
    media(path,kind){if(!['audio','video'].includes(kind))throw Error('Invalid TV media kind.');const value=route(path);if(value.query.length)throw Error('Invalid TV media route.');return scoped('media',{path:value.path,kind});},
    stopMedia(){return session?scoped('stopMedia'):Promise.resolve();},
    nas(command,signal){return request('/Bluefin/Connect/Devices','POST',command,signal);},
    suspend,logout,
  };
}
function nativePort(port){
  if(typeof port?.invoke!=='function')throw Error('The Vega native account port is unavailable.');
  async function call(action,input){
    const text=await port.invoke(action,JSON.stringify(input));
    if(typeof text!=='string'||text.length>16*1024*1024)throw Error('Invalid native account reply.');
    const reply=JSON.parse(text);if(reply?.ok!==true)throw Error(reply?.error||'The native account request failed.');return reply.value;
  }
  return {async invoke(command,signal){
    if(signal?.aborted)throw stopped();
    let value=await call('account',command),job=value.job,aborted=false;
    const abort=()=>{aborted=true;if(job)void call('accountCancel',{job}).catch(()=>{});};
    signal?.addEventListener('abort',abort,{once:true});if(signal?.aborted)abort();
    const deadline=Date.now()+120000;
    try{
      while(!value.done){
        if(!Number.isSafeInteger(job)||job<1)throw Error('Invalid native account job.');
        if(aborted)throw stopped();if(Date.now()>deadline){abort();throw Error('The account request is still finishing. Resume its saved operation.');}
        await new Promise(resolve=>setTimeout(resolve,100));value=await call('accountPoll',{job});
      }
      if(aborted||signal?.aborted)throw stopped();if(value.error)throw Error(value.error);return value.value;
    }finally{signal?.removeEventListener('abort',abort);}
  }};
}
const api={create,nativePort,route};
if(typeof module==='object'&&module.exports)module.exports=api;else root.BluefinTVAccount=api;
})(globalThis);
