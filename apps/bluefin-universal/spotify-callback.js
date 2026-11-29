// The callback only hands a code back to its originating client. It never redeems one.
(function(root){
'use strict';
function callback(raw){
 try{
  const url=new URL(raw),states=url.searchParams.getAll('state'),codes=url.searchParams.getAll('code'),errors=url.searchParams.getAll('error');
  if(url.protocol!=='https:'||url.username||url.password||url.hash||states.length!==1||codes.length>1||errors.length>1)return null;
  const state=states[0],code=codes[0]||'',error=errors[0]||'';
  if(!/^bluefin-(?:browser|native)-[a-zA-Z0-9_-]{20,200}$/.test(state)||code.length>4096||error.length>256||(!code&&!error)||(code&&error))return null;
  return {state,code,error,origin:url.origin,returnURL:url.href,native:state.startsWith('bluefin-native-')};
 }catch(_){return null;}
}
function start(){
 const value=callback(root.location.href),status=document.getElementById('spotify-callback-status');
 try{root.history.replaceState(null,'',root.location.pathname);}catch(_){if(status)status.textContent='Close this page and restart Spotify sign-in from Bluefin.';return;}
 if(!value){status.textContent='This Spotify return address is incomplete or expired. Start again from Bluefin.';return;}
 if(value.native){
  // The prefix selects presentation only. The native client must validate its own state, verifier and registered URL.
  if(value.error){status.textContent='Spotify permission was not granted. Return to Bluefin to try again.';return;}
  document.getElementById('spotify-native-return').hidden=false;
  const field=document.getElementById('spotify-return-address');field.value=value.returnURL;
  status.textContent='Spotify returned to Bluefin. Finish this connection in the app.';
  document.getElementById('spotify-copy-return').onclick=async()=>{
   try{await root.navigator.clipboard.writeText(value.returnURL);status.textContent='Return address copied. Paste it into Bluefin.';}
   catch(_){field.focus();field.select();status.textContent='Select and copy the return address, then paste it into Bluefin.';}
  };
  return;
 }
 if(!root.opener){status.textContent='The Bluefin sign-in window is no longer open. Close this page and connect Spotify again from Bluefin.';return;}
 root.addEventListener('message',event=>{
  if(event.origin===value.origin&&event.source===root.opener&&event.data?.type==='bluefin-spotify-accepted'&&event.data.state===value.state){status.textContent='Spotify returned to Bluefin. You can close this window.';root.close();}
 });
 root.opener.postMessage({type:'bluefin-spotify-callback',state:value.state,code:value.code,error:value.error},value.origin);
 status.textContent='Return to your Bluefin window to finish connecting Spotify.';
}
if(typeof module==='object'&&module.exports)module.exports={callback};else start();
})(typeof globalThis==='object'?globalThis:this);
