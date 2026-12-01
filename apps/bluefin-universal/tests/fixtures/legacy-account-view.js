// Test-only adapter for retired HTTPS account protocol and presentation cases.
// This file is never bundled. It seeds the private view installer, bypassing no
// production entry point: the shipped accept() remains tested without this helper.
// New Connect/acceptance tests must use setup(), never setupLegacy().
globalThis.legacyAccountFixture=(()=>{
async function connect(raw){
 const epoch=state.epoch,base=validateBase(raw);assertLive(epoch);state.base=base;
 let info;try{info=await http('System/Info/Public','GET',undefined,[],null,false,false,base);}
 catch(error){if(error.status===404)throw Error('This address hosts the Bluefin app. Open local music here, use a device invitation when available, or open your server’s trusted Bluefin address to sign in.');throw error;}
 assertLive(epoch);
 if(typeof info?.ServerName!=='string')throw Error('No Bluefin server was found at this address.');
 const options=await http('Bluefin/Accounts/Options','GET',undefined,[],null,false,false,base).catch(()=>({}));
 assertLive(epoch);state.server=info.ServerName;state.options=options;state.phase='options';
}
async function signIn(name,password,create){
 const epoch=state.epoch,base=state.base;assertLive(epoch);authTask=true;
 try{
  if(create){if(!state.options.allowSignups||password.length<15)throw Error('Use a password with at least 15 characters.');
   await http('Bluefin/Accounts/Create','POST',{username:name,password},[],null,false,false,base);assertLive(epoch);}
  const next=account(await http('Users/AuthenticateByName','POST',{Username:name,Pw:password},[],null,false,true,base));
  if(pageRetired||epoch!==state.epoch){await retireLateAccount(next,base);assertLive(epoch);}
  await installAccountView(next,'https',epoch);
 }finally{authTask=false;password='';}
}
return {connect,signIn};
})();
