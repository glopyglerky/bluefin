// HTTPS TV peer output uses the unchanged bounded media worker.
// Packaged file origins use the explicit native MediaSource adapter instead.
let registration,transition=Promise.resolve();
const generation=value=>typeof value==='string'&&/^[a-f0-9]{32}$/.test(value);
async function worker(){
  if(location.protocol!=='https:'||!globalThis.isSecureContext||!navigator.serviceWorker)
    throw Error('This runtime cannot use the HTTPS peer media worker.');
  const expected=new URL('./media-worker.js',document.baseURI),root=new URL('.',expected).href;
  if(expected.origin!==location.origin)throw Error('Invalid media worker origin.');
  registration ||= navigator.serviceWorker.register(expected.href,{scope:root}).catch(error=>{registration=undefined;throw error;});
  const registered=await registration;
  if(registered.scope!==root)throw Error('The peer media worker has a different scope.');
  return new Promise((resolve,reject)=>{
    const current=()=>navigator.serviceWorker.controller?.scriptURL===expected.href?navigator.serviceWorker.controller:null;
    const finish=()=>{const found=current();if(found){clearTimeout(timer);navigator.serviceWorker.removeEventListener('controllerchange',finish);resolve(found);}};
    const timer=setTimeout(()=>{navigator.serviceWorker.removeEventListener('controllerchange',finish);reject(Error('The peer media worker did not take control. Reload Bluefin and retry.'));},10000);
    navigator.serviceWorker.addEventListener('controllerchange',finish);finish();
  });
}
async function message(value){
  const owned=await worker();
  return new Promise((resolve,reject)=>{
    const channel=new MessageChannel(),timer=setTimeout(()=>{channel.port1.close();reject(Error('Peer media acknowledgement is still pending.'));},12000);
    channel.port1.onmessage=event=>{clearTimeout(timer);channel.port1.close();event.data?.ok?resolve(event.data):reject(Error('The peer media operation was not acknowledged.'));};
    try{owned.postMessage(value,[channel.port2]);}catch(error){clearTimeout(timer);channel.port1.close();reject(error);}
  });
}
function serial(task){const value=transition.then(task,task);transition=value.catch(()=>{});return value;}
export async function registerPeerMedia(handle){
  if(typeof handle!=='string'||!/^bluefin-peer-v1:[a-f0-9]{64}$/.test(handle))throw Error('Invalid shared audio handle.');
  return serial(async()=>{
    const result=await message({op:'start-peer',handle}),base=new URL('./bluefin-media/',document.baseURI);
    if(!generation(result.generation)||result.route!==base.pathname+result.generation+'/0')throw Error('Invalid peer output route.');
    return JSON.stringify({generation:result.generation,route:result.route});
  });
}
export async function clearPeerMedia(value){
  if(!generation(value))throw Error('Invalid peer output generation.');
  await serial(()=>message({op:'clear-peer',generation:value}));
}
export async function renewPeerMedia(value){
  if(!generation(value))throw Error('Invalid peer output generation.');
  await message({op:'renew',generation:value});
}
