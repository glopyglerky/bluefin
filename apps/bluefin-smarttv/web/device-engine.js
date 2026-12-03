// Load only the admitted, locally packaged account and standalone device engine.
// No account, server address, invitation URL or user descriptor selects these bytes.
(function(){
'use strict';
let pending;
async function binary(url){
  if(location.protocol==='https:'){
    const abort=new AbortController(),timer=setTimeout(()=>abort.abort(),20000);let reader;
    try{
      const response=await fetch(url,{credentials:'omit',redirect:'error',cache:'no-cache',signal:abort.signal});
      if(!response.ok||response.url!==url||!response.body)throw Error('The TV device engine is missing from this package.');
      const chunks=[];let size=0;reader=response.body.getReader();
      for(;;){const next=await reader.read();if(next.done)break;size+=next.value.byteLength;
        if(size>25*1024*1024)throw Error('TV device engine size limit.');chunks.push(next.value);}
      const bytes=new Uint8Array(size);let at=0;for(const chunk of chunks){bytes.set(chunk,at);at+=chunk.byteLength;}return bytes;
    }finally{clearTimeout(timer);abort.abort();try{await reader?.cancel();}catch(_){}}
  }
  if(location.protocol!=='file:')throw Error('Device linking requires the installed application or HTTPS.');
  return new Promise((resolve,reject)=>{
    const xhr=new XMLHttpRequest();xhr.open('GET',url,true);xhr.responseType='arraybuffer';xhr.timeout=20000;
    xhr.onprogress=e=>{if(e.loaded>25*1024*1024)xhr.abort();};
    xhr.onerror=xhr.ontimeout=xhr.onabort=()=>reject(Error('The packaged TV device engine could not be loaded.'));
    xhr.onload=()=>{if(![0,200].includes(xhr.status)||xhr.responseURL&&xhr.responseURL!==url||
       !(xhr.response instanceof ArrayBuffer)||xhr.response.byteLength>25*1024*1024)
       reject(Error('Invalid packaged TV device engine.'));else resolve(new Uint8Array(xhr.response));};
    xhr.send(null);
  });
}
async function load(){
  if(!globalThis.WebAssembly||!globalThis.crypto?.subtle||!globalThis.indexedDB||!globalThis.navigator?.locks?.request)
    throw Error('This TV runtime cannot run protected Bluefin connections.');
  const root=new URL('.',document.baseURI),entry=new URL('./device-engine/bluefin-device-engine.js',root);
  if(root.protocol!==location.protocol||root.host!==location.host||root.href!==new URL('.',location.href).href)
    throw Error('The application resource root changed.');
  const api=globalThis.BluefinTVDeviceEngineModule||await new Promise((resolve,reject)=>{
    const script=document.createElement('script');script.src=entry.href;script.async=true;
    const finish=(error)=>{clearTimeout(timer);script.onload=script.onerror=null;
      if(error){script.remove();reject(error);}else resolve(globalThis.BluefinTVDeviceEngineModule);};
    const timer=setTimeout(()=>finish(Error('The packaged TV device engine did not load. Reload Bluefin to retry.')),20000);
    script.onload=()=>finish(globalThis.BluefinTVDeviceEngineModule?null:Error('The TV engine package is incomplete.'));
    script.onerror=()=>finish(Error('The packaged TV device engine could not be loaded.'));
    document.head.appendChild(script);
  });
  if(typeof api?.default!=='function')throw Error('The TV engine initializer is missing.');
  for(const name of ['webTVDeviceContext','webDeviceLinks','webDeviceLinkCheck','webDeviceLinkImage',
    'webDeviceLinkPageExit','webQrImage','webPeerAudioShare','webPeerAudioClose','webPeerAudioCancelPending',
    'webTVPeerAudioStream','webPeerAudioRegister','webPeerAudioClear','webPeerAudioRenew','webTVAccount','webTVAccountStream','webTVAccountCancel'])
    if(typeof api[name]!=='function')throw Error('This package has an incomplete TV device engine.');
  const bytes=await binary(new URL('./bluefin_universal_bg.wasm',entry).href);
  const unsupported=()=>Error('This TV runtime cannot compile Bluefin’s packaged connection engine. Update the TV software or reinstall the complete Bluefin package.');
  if(typeof WebAssembly.validate==='function'&&!WebAssembly.validate(bytes))throw unsupported();
  try {await api.default({module_or_path:bytes});}
  catch(error){if(error?.name==='CompileError')throw unsupported();throw error;}
  const context=JSON.parse(api.webTVDeviceContext());
  if(context.schema!==1||!['https','tizen','webos'].includes(context.kind)||
     context.kind==='tizen'&&context.appId!=='BluefinTV1.app'||context.kind==='webos'&&context.appId!=='org.bluefin.tv')
    throw Error('The installed TV application identity is unavailable.');
  return api;
}
globalThis.BluefinTVDeviceEngine={load(){
  return pending ||= load();
}};
})();
