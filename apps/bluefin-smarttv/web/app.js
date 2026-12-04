(function () {
  'use strict';
  var policy=window.BluefinPolicy, platform=window.BluefinPlatform;
  var content=document.getElementById('content'), status=document.getElementById('status');
  var leaseAvailable=false, catalogController=null, searchState=null, searchFacets=null, homeHistory=null, artURLs=[];
  var searchScopes=[['all','All Media',''],['tvShows','TV Shows','Series,Season,Episode'],['movies','Movies','Movie'],['music','Music','Audio,MusicAlbum,MusicArtist,MusicVideo,Playlist'],['liveTv','Live TV','TvChannel,LiveTvProgram']];
  var token='', user='', lease=null, current=null, viewName='library', page=0, busy=false, epoch=0;
  var queue={queue:[],cursor:0,positionTicks:0}, queueRevision=null, lastReport=0, requestControllers=[];
  var stopPublicGuide=null,guideClock=null, publicPlaying=false, playbackGeneration=0, freeTVEnabled=true;
  var publicSurface=null,publicView=false,publicSelection=null,publicQueue=[],publicQueueIndex=0,publicParent=null,publicDirectory=null;
  var connectionPanel=content.querySelector('.signin');
  try { freeTVEnabled=localStorage.getItem("bluefin.freeTV.enabled")!=="false"; } catch(_) {}
  function stopGuideClock(){if(stopPublicGuide){stopPublicGuide();stopPublicGuide=null;}if(guideClock){clearInterval(guideClock.timer);guideClock=null;}}
  var accountEngine=null,accountMedia=null,libraryDevice=null,accountLifecycle=0,pageExited=false,accountSuspension=null;
  function accountForeground(){return !document.hidden&&!pageExited;}
  function accountCancelled(){return Object.assign(Error('The TV account changed or the app entered the background.'),{name:'AbortError'});}
  var accountClient=window.BluefinTVAccount.create({invoke:async function(command){
    const generation=accountLifecycle,cleanup=['suspend','logout','discard','stopMedia'].includes(command.op);
    if(!cleanup&&!accountForeground())throw accountCancelled();
    accountEngine ||= await window.BluefinTVDeviceEngine.load();
    if(!cleanup&&(generation!==accountLifecycle||!accountForeground()))throw accountCancelled();
    return JSON.parse(await accountEngine.webTVAccount(JSON.stringify(command)));
  },cancel:function(){accountLifecycle++;accountEngine?.webTVAccountCancel();}});
  function suspendAccount(){accountSuspension=accountClient.suspend();return accountSuspension;}
  async function resumeAccount(generation=accountLifecycle){
    await accountSuspension;
    if(generation!==accountLifecycle||!accountForeground())return;
    await acceptAccount(await accountClient.resume());
  }
  function message(text){status.textContent=text;}
  function button(text,action,primary){var node=document.createElement('button');node.textContent=text;if(primary)node.className='primary';node.onclick=function(){guard(action);};return node;}
  function el(tag,text,cls){var node=document.createElement(tag);if(text!==undefined)node.textContent=text;if(cls)node.className=cls;return node;}
  function guard(action){try{Promise.resolve(action()).catch(showError);}catch(e){showError(e);}}
  function showError(e){message(e.message||'The server request failed.');}
  function request(path,method,body,keepalive,signal){
    return accountClient.request(path,method||'GET',body,signal);
  }
  function grantURL(path,release){
    var pattern=release?/^\/Bluefin\/TV\/v1\/leases\/[a-f0-9]{64}$/:/^\/Bluefin\/TV\/v1\/media\/[a-f0-9]{64}\/[0-9]{1,10}$/;
    if(!pattern.test(path))throw Error('The library returned an invalid playback lease.');return path;
  }
  var challenge=null;
  function node(id){return document.getElementById(id)||(connectionPanel&&connectionPanel.querySelector('#'+id));}
  function cancelChallenge(){challenge=null;return Promise.resolve();}
  async function acceptAccount(result){
    if(result?.kind!=='connected'){
      token='';user='';leaseAvailable=false;
      if(result?.kind==='pairing')message('The exact connection is saved. Finish approval in the other app, then resume.');
      else message(result?.reason==='claim_expired'?'The connection code expired. Create a fresh code.':'No connected library is saved.');
      return;
    }
    const owner=accountClient.session,generation=accountLifecycle;
    if(!owner||owner.handle!==result.handle)return;
    await stop();
    if(accountClient.session!==owner||generation!==accountLifecycle)return;
    if(!accountForeground()){await suspendAccount();return;}
    token=result.handle;user=result.user;epoch++;searchFacets=null;homeHistory=null;searchState=null;
    if(catalogController)catalogController.abort();
    leaseAvailable=false;
    try {const caps=await request('/Bluefin/TV/v1');leaseAvailable=!!(caps&&caps.version===1&&caps.mediaLease);}catch(error){if(error.name==='AbortError'||token!==result.handle)throw error;}
    node('nav').hidden=false;node('utilities').hidden=false;
    message(leaseAvailable?'':'This library does not provide TV playback.');await show('home');
  }
  function connect(event){event.preventDefault();if(busy)return;busy=true;
    const code=node('accountCode').value.trim();node('accountCode').value='';
    guard(async function(){try{await acceptAccount(await accountClient.begin(code));}finally{busy=false;}});
  }
  function showApproval(value){
    challenge=value;const panel=node('deviceChallenge');panel.hidden=false;panel.textContent='';
    panel.appendChild(el('p','Scan in a signed-in Bluefin app and approve this TV.'));
    panel.appendChild(el('p',value.code));
    if(typeof value.image==='string'&&/^data:image\/(png|svg\+xml);base64,[A-Za-z0-9+/]+=*$/.test(value.image)){
      const image=el('img');image.src=value.image;image.alt='Approve this TV in Bluefin';image.width=image.height=320;panel.appendChild(image);
    }
    panel.appendChild(button('Check approval',async function(){
      const state=await accountClient.approvalStatus();if(state.enrollmentReady)await acceptAccount(await accountClient.resume());else showApproval(state);
    }));
  }
  function queryPath(path,values){return path+'?'+values.map(function(pair){return encodeURIComponent(pair[0])+'='+encodeURIComponent(String(pair[1]));}).join('&');}
  function itemsPath(kind,offset){var values=[['UserId',user],['Recursive',true],['Limit',40],['StartIndex',offset||0],['Fields','Overview,RunTimeTicks,PrimaryImageAspectRatio'],['SortBy','SortName'],['SortOrder','Ascending']];if(kind)values.push(['IncludeItemTypes',kind]);return queryPath('/Items',values);}
  function settled(promise){return promise.then(function(value){return {value:value};},function(error){return {error:error};});}
  function rows(value){var list=Array.isArray(value)?value:value&&value.Items;if(!Array.isArray(list)||list.length>250)throw new Error('Invalid library response.');return list.filter(function(item){return item&&/^[a-f0-9-]{32,36}$/i.test(item.Id||'');});}
  function readCatalog(path){return request(path,'GET',undefined,false,catalogController&&catalogController.signal);}
  function cancelCatalog(){if(catalogController)catalogController.abort();catalogController=window.AbortController?new AbortController():null;}
  function homeRecommendations(){
    var generation=epoch,account=token;function current(){if(generation!==epoch||account!==token)throw new Error('Home changed.');}
    return readCatalog('/Bluefin/Home/Recommendations').then(function(value){
      current();if(!value||!Array.isArray(value.recommendations)||value.recommendations.length>12)throw new Error('Invalid Home recommendations.');
      homeHistory=value.searchHistorySupported&&Number.isSafeInteger(value.searchHistoryGeneration)?{generation:value.searchHistoryGeneration}:null;
      return value.recommendations.map(function(row){return {title:String(row.title||'Recommended for you').slice(0,256),reason:row.reason,items:rows(row.items).slice(0,18)};});
    }).catch(function(error){
      current();if(error.status!==404)throw error;homeHistory=null;
      return readCatalog(queryPath('/Movies/Recommendations',[['UserId',user],['CategoryLimit',4],['ItemLimit',12],['Fields','Overview']])).then(function(value){
        if(!Array.isArray(value)||value.length>12)throw new Error('Invalid recommendations.');
        var labels={SimilarToRecentlyPlayed:'Because you watched',SimilarToLikedItem:'Because you like',HasDirectorFromRecentlyPlayed:'More from',HasActorFromRecentlyPlayed:'More with',HasLikedDirector:'From a director you like:',HasLikedActor:'With an actor you like:'};
        return value.filter(function(row){return labels[row.RecommendationType];}).map(function(row){return {title:labels[row.RecommendationType]+' '+String(row.BaselineItemName||'a favorite').slice(0,128),items:rows(row.Items).slice(0,18)};});
      });
    });
  }
  function artwork(item,element,backdrop){
    var kind=backdrop&&item.BackdropImageTags&&item.BackdropImageTags.length?'Backdrop':'Primary';
    if(kind==='Primary'&&!(item.ImageTags&&item.ImageTags.Primary))return;
    var version=epoch,account=token;
    accountClient.artwork(item.Id,backdrop).then(function(source){
      if(version!==epoch||account!==token||!source?.uri?.startsWith('data:image/'))return;
      element.style.backgroundImage='linear-gradient(180deg,transparent,rgba(6,23,39,.92)),url("'+source.uri+'")';
    }).catch(function(){});
  }
  function home(){
    var version=epoch;
    return Promise.all([
      settled(readCatalog('/Users/'+encodeURIComponent(user)+'/Items/Resume?Limit=12&Fields=Overview').then(rows)),
      settled(readCatalog('/Shows/NextUp?UserId='+encodeURIComponent(user)+'&Limit=12&Fields=Overview').then(rows)),
      settled(readCatalog('/Users/'+encodeURIComponent(user)+'/Items/Latest?Limit=18&Fields=Overview').then(rows)),
      settled(homeRecommendations())]).then(function(results){
      if(version!==epoch)return;var resume=results[0].value||[],next=results[1].value||[],latest=results[2].value||[],recommended=results[3].value||[];
      var featured=resume[0]||(recommended.filter(function(s){return s.items.length;})[0]||{items:[]}).items[0]||next[0]||latest[0];
      content.appendChild(el('h2','Home'));
      if(featured){var hero=el('section',undefined,'hero');hero.appendChild(el('small','FEATURED'));hero.appendChild(el('h1',featured.Name||'Untitled'));
        var actions=el('div',undefined,'actions');if(['Movie','Episode','Audio'].indexOf(featured.Type)>=0)actions.appendChild(button(featured.UserData&&featured.UserData.PlaybackPositionTicks?'Resume':'Play',function(){return play(featured,featured.UserData&&featured.UserData.PlaybackPositionTicks||0);},true));
        actions.appendChild(button('Details',function(){return details(featured);}));hero.appendChild(actions);artwork(featured,hero,true);content.appendChild(hero);}
      var shelves=[{title:'Continue watching',items:resume},{title:'Up next',items:next}].concat(recommended,[{title:'Recently added',items:latest}]);
      shelves.forEach(function(shelf){if(shelf.items.length){var section=el('section',undefined,'shelf');section.appendChild(el('h2',shelf.title));renderItems(shelf.items,section);content.appendChild(section);}});
      if(!featured)content.appendChild(el('p','Open Collections to browse the titles available to your account.'));
      if(results.some(function(result){return result.error;}))message('Some Home sections could not refresh. Your available account media is shown.');
      focusFirst(content);
    });
  }
  function cleanFilters(value){value=value||{};return {scope:searchScopes.some(function(scope){return scope[0]===value.scope;})?value.scope:'all',
    studioID:/^[a-f0-9-]{32,36}$/i.test(value.studioID||'')?value.studioID:'',tag:typeof value.tag==='string'?value.tag.slice(0,512):'',
    collectionID:/^[a-f0-9-]{32,36}$/i.test(value.collectionID||'')?value.collectionID:''};}
  function hasFacets(filters){return !!(filters.studioID||filters.tag||filters.collectionID);}
  function searchCall(lane,state,start){
    var filters=state.filters,values=[['UserId',user],['Limit',40],['StartIndex',start||0]],path;
    if(state.term)values.push(['SearchTerm',state.term]);
    if(lane==='library'){path='/Items';values.push(['Recursive',true],['Fields','Overview,RunTimeTicks,PrimaryImageAspectRatio']);
      var type=searchScopes.filter(function(scope){return scope[0]===filters.scope;})[0][2];if(type)values.push(['IncludeItemTypes',type]);
      if(filters.studioID)values.push(['StudioIds',filters.studioID]);if(filters.tag)values.push(['Tags',filters.tag]);if(filters.collectionID)values.push(['ParentId',filters.collectionID]);
    }else if(lane==='artists'){path='/Artists';values.push(['Recursive',true]);}
    else if(lane==='programmes'){path='/LiveTv/Programs';values.push(['MinEndDate',state.after]);}
    else path='/LiveTv/Channels';
    return queryPath(path,values);
  }
  function appendPage(page,value){
    var found=rows(value),seen=new Set(page.items.map(function(item){return item.Id.replace(/-/g,'').toLowerCase();}));
    found.forEach(function(item){var key=item.Id.replace(/-/g,'').toLowerCase();if(!seen.has(key)){seen.add(key);page.items.push(item);}});
    page.next+=(Array.isArray(value)?value:value.Items).length;page.total=found.length?Math.max(page.next,Number(value.TotalRecordCount)||page.next):page.next;
  }
  function renderSearch(){
    var host=content.querySelector('.results');if(!host||!searchState)return;host.textContent='';
    searchState.pages.forEach(function(page){if(page.items.length){host.appendChild(el('h2',page.title));renderItems(page.items,host);}
      if(page.next<page.total){var more=button(page.loading?'Loading…':'More '+page.title.toLowerCase(),function(){return searchMore(page.lane);});more.disabled=page.loading;host.appendChild(more);}});
    searchState.problems.forEach(function(problem){host.appendChild(el('p',problem));});
    if(!searchState.pages.some(function(page){return page.items.length||page.loading;}))host.appendChild(el('p','No matching media for this account.'));
  }
  function search(term,filters){
    if(viewName!=='search')return;cancelCatalog();var version=++epoch;
    var selected=cleanFilters(filters||searchState&&searchState.filters),lanes=hasFacets(selected)?['library']:selected.scope==='liveTv'?['programmes','channels']:['library'];
    if(!hasFacets(selected)&&['all','music'].indexOf(selected.scope)>=0)lanes.push('artists');if(!hasFacets(selected)&&selected.scope==='all')lanes=lanes.concat(['programmes','channels']);
    var names={library:'Your library',artists:'Artists',programmes:'On now and upcoming',channels:'Channels'};
    var own=searchState={term:String(term||'').trim().slice(0,128),filters:selected,after:new Date().toISOString(),problems:[],pages:lanes.map(function(lane){return {lane:lane,title:names[lane],items:[],next:0,total:0,loading:true};})};
    renderSearch();
    if(!own.term&&selected.scope==='all'&&!hasFacets(selected)){own.pages=[];renderSearch();return Promise.resolve();}
    return Promise.all(own.pages.map(function(page){return readCatalog(searchCall(page.lane,own,0)).then(function(value){if(version===epoch&&own===searchState)appendPage(page,value);})
      .catch(function(error){if(version===epoch)own.problems.push(page.title+': '+error.message);}).finally(function(){page.loading=false;});}))
      .then(function(){if(version===epoch)renderSearch();});
  }
  function searchMore(lane){
    var own=searchState,page=own&&own.pages.filter(function(value){return value.lane===lane;})[0],version=epoch;
    if(!page||page.loading||page.next>=page.total)return Promise.resolve();page.loading=true;renderSearch();
    return readCatalog(searchCall(lane,own,page.next)).then(function(value){if(version===epoch&&own===searchState)appendPage(page,value);})
      .catch(function(error){if(version===epoch)own.problems.push(error.message);}).finally(function(){page.loading=false;if(version===epoch)renderSearch();});
  }
  function searchChoice(title,key,options,selected,onChange){
    var label=el('label',title),control=el('select');control.setAttribute('aria-label',title);control.id='filter-'+key;
    options.forEach(function(option){var item=el('option',option[1]);item.value=option[0];control.appendChild(item);});control.value=selected||'';control.onchange=function(){onChange(control.value);};label.appendChild(control);return label;
  }
  function searchScreen(initial){
    var filters=cleanFilters({scope:initial}),form=el('form',undefined,'searchbox'),input=el('input');input.type='search';input.placeholder='Search all media';input.maxLength=128;input.setAttribute('aria-label','Search all media');
    var go=el('button','Search','primary');go.type='submit';form.appendChild(input);form.appendChild(go);form.onsubmit=function(event){event.preventDefault();guard(function(){return search(input.value,filters);});};
    content.appendChild(el('h2','Search'));content.appendChild(form);
    var controls=el('div',undefined,'filters');function changed(key,value){filters[key]=value;guard(function(){return search(input.value,filters);});}
    controls.appendChild(searchChoice('Media type','scope',searchScopes.map(function(scope){return [scope[0],scope[1]];}),filters.scope,function(value){changed('scope',value);}));
    content.appendChild(controls);content.appendChild(el('p','Refinements use your server’s library metadata. Tags can identify services or custom groups.','muted'));content.appendChild(el('div',undefined,'results'));
    var accountToken=token,accountUser=user;
    function currentFacets(){return accountToken===token&&accountUser===user&&viewName==='search'&&content.contains(controls);}
    var loading=searchFacets?Promise.resolve(searchFacets):Promise.all([
      settled(request('/Studios?UserId='+encodeURIComponent(user)+'&Limit=200')),
      settled(request('/Items/Filters2?UserId='+encodeURIComponent(user))),
      settled(request('/Items?UserId='+encodeURIComponent(user)+'&Recursive=true&IncludeItemTypes=BoxSet&Limit=200'))]).then(function(results){
        if(!currentFacets())return null;var facets={studios:[],tags:[],collections:[],truncated:false};
        if(results[0].value){facets.studios=rows(results[0].value).map(function(item){return [item.Id,item.Name];});facets.truncated=Number(results[0].value.TotalRecordCount)>facets.studios.length;}
        if(results[1].value&&Array.isArray(results[1].value.Tags)){facets.tags=results[1].value.Tags.filter(function(tag){return typeof tag==='string';}).slice(0,512).map(function(tag){return [tag,tag];});facets.truncated=facets.truncated||results[1].value.Tags.length>512;}
        if(results[2].value){facets.collections=rows(results[2].value).map(function(item){return [item.Id,item.Name];});facets.truncated=facets.truncated||Number(results[2].value.TotalRecordCount)>facets.collections.length;}
        searchFacets=facets;return facets;
      });
    loading.then(function(facets){if(!facets||!currentFacets())return;
      controls.appendChild(searchChoice('Studio','studio',[['','All studios']].concat(facets.studios),'',function(value){changed('studioID',value);}));
      controls.appendChild(searchChoice('Tag','tag',[['','All tags']].concat(facets.tags),'',function(value){changed('tag',value);}));
      controls.appendChild(searchChoice('Collection','collection',[['','All collections']].concat(facets.collections),'',function(value){changed('collectionID',value);}));
      if(facets.truncated)content.appendChild(el('p','More server groups are available through Collections.','muted'));
    }).catch(function(error){if(currentFacets())message(error.message);});
    input.focus();return search('',filters);
  }
  function collections(){
    var version=epoch;content.appendChild(el('h2','Collections'));
    return readCatalog('/Users/'+encodeURIComponent(user)+'/Views').then(function(result){if(version!==epoch)return;renderItems(rows(result),content);focusFirst(content);});
  }
  function sports(){
    var version=epoch;content.appendChild(el('h2','Sports'));
    return readCatalog('/sports/api/v1/home').then(function(feed){if(version!==epoch)return;
      if(!feed||feed.schema!==1||!Array.isArray(feed.games)||!Array.isArray(feed.local_broadcasts)||feed.presentation_only!==true)throw new Error('Invalid sports feed.');
      feed.games.concat(feed.local_broadcasts).slice(0,200).forEach(function(game){var event=game.event||{},card=el('section',undefined,'sports-card');card.appendChild(el('h3',event.name||game.title||game.native_title||'Sports broadcast'));
        (event.competitors||[]).slice(0,4).forEach(function(team){card.appendChild(el('p',(team.name||team.abbreviation||'')+' '+(team.score||'')));});
        if(event.detail)card.appendChild(el('p',event.detail));if(/^[a-f0-9-]{32,36}$/i.test(game.channel_id||''))card.appendChild(button(game.channel_name||'Open channel',function(){return details({Id:game.channel_id,Type:'TvChannel'});}));content.appendChild(card);});
      if(!feed.games.length&&!feed.local_broadcasts.length)content.appendChild(el('p','Your server has no selected sports events right now.'));
    }).catch(function(error){if(error.status!==404)throw error;return readCatalog('/LiveTv/Programs?UserId='+encodeURIComponent(user)+'&IsSports=true&Limit=40&MinEndDate='+encodeURIComponent(new Date().toISOString())).then(function(value){if(version===epoch)renderItems(rows(value),content);});});
  }
  var browseHistory = [];
  var playbackOpener = null;
  function pushBrowse() {
    var saved = {page: document.createDocumentFragment(), focus: document.activeElement, scroll: window.scrollY};
    while (content.firstChild) saved.page.appendChild(content.firstChild);
    browseHistory.push(saved);
    if (browseHistory.length > 16) browseHistory.shift();
  }
  function backToBrowse() {
    if (!browseHistory.length) {
      if (viewName !== 'home') return show('home');
      return platform.exit();
    }
    var saved = browseHistory.pop();
    epoch++;
    content.textContent = '';
    content.appendChild(saved.page);
    if (content.contains(saved.focus)) saved.focus.focus();
    else focusFirst(content);
    window.scrollTo(0, saved.scroll);
  }
  function show(name){
    var navigation=++deviceNavigation;
    var leaving=deviceLinks&&viewName==='connect'&&name!=='connect'?deviceLinks.leave():Promise.resolve();
    return leaving.then(function(){if(navigation!==deviceNavigation)return false;return Promise.resolve(showPage(name)).then(function(){return navigation===deviceNavigation;});});
  }
  function showPage(name){
    if(libraryDevice&&name!=='libraryDevice'){libraryDevice.destroy().catch(showError);libraryDevice=null;}
    stopGuideClock();if(publicSurface)publicSurface.cancel();publicView=false;
    cancelCatalog();browseHistory=[];viewName=name==='library'?'home':name;page=0;epoch++;searchState=null;content.textContent='';document.getElementById('tracklist').textContent='';
    var version=epoch;
    Array.prototype.forEach.call(document.querySelectorAll('#nav [data-view]'),function(control){control.setAttribute('aria-current',control.dataset.view===viewName?'page':'false');});
    if(viewName==='connect')return connectionScreen();
    if(viewName==='freeTV')return freeTV();
    if(viewName==='libraryDevice'&&token)return libraryDeviceScreen();
    if(!token&&viewName==='account')return libraryAccountScreen();
    if(publicSurface&&viewName==='sources')return publicOpen('settings');
    if(publicSurface&&viewName==='sports')return publicOpen('sports').then(function(){
      if(token&&version===epoch)content.appendChild(button('Library sports broadcasts',function(){return show('librarySports');}));
    });
    if(!token&&publicSurface){
      if(viewName==='guide')return freeTV();
      if(viewName==='search')return publicOpen('search');
      return publicOpen('home',viewName==='music'?'music':viewName==='movies'||viewName==='shows'?'movie':null);
    }
    if(viewName==='search')return searchScreen('all');
    if(viewName==='guide')return guide();
    if(viewName==='queue')return showQueue();
    if(viewName==='home')return home().then(function(){return appendPublic(null,version);});
    if(viewName==='librarySports'||viewName==='sports')return sports();
    if(viewName==='collections')return collections().then(function(){return appendPublic(null,version);});
    if(viewName==='account'){
      content.appendChild(el('h2','Account'));content.appendChild(button('Connected library device',function(){return show('libraryDevice');}));content.appendChild(button('Libraries & sources',function(){return show('sources');}));
      content.appendChild(el('p','Library sign-out closes account access. Direct device links and sharing permissions are managed separately in Connect.'));content.appendChild(button('Music queue',function(){return show('queue');}));content.appendChild(button('Sign out of library',signOut));focusFirst(content);return Promise.resolve();
    }
    var section={movies:['Movies','Movie'],shows:['TV Shows','Series'],music:['Music','Audio,MusicAlbum,MusicArtist,Playlist']}[viewName];
    if(!section)return Promise.resolve();content.appendChild(el('h2',section[0]));
    return loadItems(section[1],0).then(function(){return appendPublic(viewName==='music'?'music':'movie',version);});
  }
  function renderItems(items,host){
    var grid=el('div',undefined,'grid');items.slice(0,200).forEach(function(item){
      var tile=button('',function(){return details(item);});tile.className='tile poster';var copy=el('span',undefined,'poster-copy');
      copy.appendChild(el('strong',item.Name||'Untitled'));if(item.ProductionYear)copy.appendChild(el('small',String(item.ProductionYear)));
      var position=item.UserData&&Number(item.UserData.PlaybackPositionTicks),duration=Number(item.RunTimeTicks);
      if(position>0&&duration>0){var progress=el('progress');progress.max=duration;progress.value=Math.min(duration,position);progress.setAttribute('aria-label','Watched');copy.appendChild(progress);}
      tile.appendChild(copy);artwork(item,tile,false);grid.appendChild(tile);
    });host.appendChild(grid);if(!items.length)host.appendChild(el('p','No items are visible to this account.'));
  }
  function loadItems(types,offset){var version=epoch;return readCatalog(itemsPath(types,offset)).then(function(result){if(version!==epoch)return;var old=content.querySelector('.results');if(old)old.remove();var host=el('div',undefined,'results');renderItems(result.Items||[],host);var actions=el('div',undefined,'actions');if(offset)actions.appendChild(button('Previous page',function(){return loadItems(types,Math.max(0,offset-40));}));if((result.Items||[]).length===40)actions.appendChild(button('Next page',function(){return loadItems(types,offset+40);}));host.appendChild(actions);content.appendChild(host);focusFirst(host);});}
  function details(item){if((item.Type==='Program'||item.Type==='LiveTvProgram')&&/^[a-f0-9-]{32,36}$/i.test(item.ChannelId||''))item={Id:item.ChannelId,Type:'TvChannel'};epoch++;var version=epoch;return request('/Items/'+encodeURIComponent(item.Id)+'?Fields=Overview,MediaStreams,ExternalUrls,RunTimeTicks').then(function(detail){if(version!==epoch)return;pushBrowse();var host=el('section',undefined,'detail');host.appendChild(el('h1',detail.Name||'Untitled'));if(detail.Overview)host.appendChild(el('p',detail.Overview));var actions=el('div',undefined,'actions');
    if(detail.IsFolder||['Series','Season','MusicAlbum','MusicArtist','Playlist','BoxSet','CollectionFolder'].indexOf(detail.Type)>=0){actions.appendChild(button('Browse',function(){return browse(detail);},true));}
    else {actions.appendChild(button('Play',function(){return play(detail);},true));if(detail.UserData&&detail.UserData.PlaybackPositionTicks)actions.appendChild(button('Resume',function(){return play(detail,detail.UserData.PlaybackPositionTicks);}));if(detail.Type==='Audio')actions.appendChild(button('Add to queue',function(){queue=policy.apply({op:'queue',state:queue,action:'add',item:detail.Id.replace(/-/g,'')});message('Added to this TV queue.');}));}
    (detail.ExternalUrls||[]).slice(0,10).forEach(function(link){try{var handoff=policy.apply({op:'handoff',url:link.Url});var label=(handoff.kind==='player'?'Watch on ':'Open on ')+handoff.provider;actions.appendChild(button(label,function(){return stop().then(function(){return platform.handoff(handoff.url);});}));}catch(e){/* Only exact supported public provider watch URLs get a handoff. */}});
    actions.appendChild(button('Back',backToBrowse));host.appendChild(actions);content.appendChild(host);focusFirst(host);
  });}
  function browse(item,offset) {
    offset=offset||0;var version = ++epoch;
    var filter=item.Type==='MusicArtist'?'ArtistIds='+encodeURIComponent(item.Id)+'&IncludeItemTypes=MusicAlbum,Audio,MusicVideo&Recursive=true':'ParentId='+encodeURIComponent(item.Id);
    return readCatalog('/Items?UserId='+encodeURIComponent(user)+'&'+filter+'&Limit=40&StartIndex='+offset+'&Fields=Overview,MediaStreams,ExternalUrls,RunTimeTicks').then(function(result) {
      if (version !== epoch) return;
      pushBrowse();
      content.appendChild(el('h2',item.Name));
      content.appendChild(button('Back',backToBrowse));
      renderItems(result.Items||[],content);
      if(offset)content.appendChild(button('Previous page',function(){return browse(item,Math.max(0,offset-40));}));
      if((result.Items||[]).length===40)content.appendChild(button('Next page',function(){return browse(item,offset+40);}));
      focusFirst(content);
    });
  }
  function guide(beginning, channelOffset, focusText) {
    stopGuideClock();cancelCatalog();
    var halfHour = 30 * 60 * 1000, duration = 4 * halfHour, channelLimit = 24;
    var now = Date.now(), start = beginning === undefined ? Math.floor(now / halfHour) * halfHour : beginning;
    var finish = start + duration, offset = channelOffset || 0, version = ++epoch;
    var timeLabel = new Intl.DateTimeFormat(undefined, {hour:'numeric', minute:'2-digit'});
    function time(value) { return timeLabel.format(new Date(value)); }
    function visit(at, from, focusText) {
      return guide(at, from, focusText);
    }

    content.textContent = '';
    content.appendChild(el('h2', 'Live TV'));
    var controls = el('div', undefined, 'actions guide-controls');
    controls.appendChild(button('Earlier', function() { return visit(start-duration, offset, 'Earlier'); }));
    controls.appendChild(button('Now', function() { return visit(undefined, offset, 'Now'); }));
    controls.appendChild(button('Later', function() { return visit(start+duration, offset, 'Later'); }));
    controls.appendChild(el('span', new Date(start).toLocaleDateString(undefined, {weekday:'long', month:'short', day:'numeric'})));
    content.appendChild(controls);
    var preferred = Array.prototype.find.call(controls.querySelectorAll('button'), function(control) { return control.textContent === focusText; });
    if (focusText) (preferred || controls.querySelector('button')).focus();
    var body = el('div', undefined, 'guide-body');
    body.appendChild(el('p', 'Loading guide…'));
    content.appendChild(body);

    function channelKey(id) {
      if (typeof id !== 'string') return '';
      return /^(?:[0-9a-f]{32}|[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$/i.test(id) ? id.replace(/-/g,'').toLowerCase() : id;
    }
    return readCatalog('/LiveTv/Channels?Limit='+channelLimit+'&StartIndex='+offset+'&AddCurrentProgram=true').then(function(result) {
      if (version !== epoch) return;
      var channels = (result.Items || []).slice(0, channelLimit);
      if (!channels.length) { body.textContent = 'No live channels.'; return; }
      var query = '&ChannelIds='+encodeURIComponent(channels.map(function(ch) { return ch.Id; }).join(','))+
        '&MaxStartDate='+encodeURIComponent(new Date(finish).toISOString())+
        '&MinEndDate='+encodeURIComponent(new Date(start).toISOString());
      var programmes = [], next = 0, pending = false, complete = false;
      var progress = el('p', 'Loading programmes…');
      progress.setAttribute('role', 'status');
      var continuation = button('Loading programmes…', loadProgrammes);
      continuation.setAttribute('aria-disabled', 'true');
      var scheduleBody = el('div');
      body.textContent = '';
      body.appendChild(progress);body.appendChild(continuation);body.appendChild(scheduleBody);
      function renderSchedule() {
        var old = document.activeElement, key = old && old.dataset.guideKey;
        var oldGrid = scheduleBody.querySelector('.guide-scroll');
        var scroll = oldGrid ? oldGrid.scrollLeft : 0;
        var selected = scheduleBody.querySelector('.guide-selection');
        var selectedText = selected ? selected.textContent : '';
        stopGuideClock();scheduleBody.textContent = '';
        var byChannel = Object.create(null);
        programmes.forEach(function(program) {
          var a = Date.parse(program.StartDate), b = Date.parse(program.EndDate);
          if (!program.ChannelId || !(a < b && a < finish && b > start)) return;
          var id=channelKey(program.ChannelId),row=byChannel[id]||(byChannel[id]=[]);
          row.push({a:Math.max(a,start), b:Math.min(b,finish), title:program.Name||'Programme'});
        });
        var selection = el('div', selectedText, 'guide-selection');
        selection.setAttribute('role', 'status');
        scheduleBody.appendChild(selection);
        var grid = el('div', undefined, 'guide-scroll');
        var clockCells=[];
        var heading = el('div', undefined, 'guide-row guide-heading');
        heading.appendChild(el('strong', 'Channel'));
        var scale = el('div', undefined, 'guide-scale');
        for (var i=0; i<4; i++) scale.appendChild(el('span',time(start+i*halfHour)));
        var currentTime=el('div',undefined,'guide-current-time'),nowLabel=el('span',undefined,'guide-now-label');
        currentTime.appendChild(nowLabel);scale.appendChild(currentTime);
        heading.appendChild(scale);
        grid.appendChild(heading);
        channels.forEach(function(channel) {
          var channelName = [channel.Number, channel.Name].filter(Boolean).join(' · ') || 'Channel';
          var row = el('div', undefined, 'guide-row');
          row.appendChild(el('strong', channelName, 'guide-channel'));
          var timeline = el('div', undefined, 'guide-timeline'), cursor = start;
          function block(from, to, title, onNow, programme) {
            var cell = el('div', undefined, onNow ? 'guide-cell on-now' : 'guide-cell');
            cell.style.flexBasis = ((to-from)*100/duration)+'%';
            var label = cell;
            if (programme && to-from >= 2*60*1000) {
              label = button('', function() {
                selection.textContent = channelName+' · '+title+' · '+time(programme.a)+'–'+time(programme.b);
              });
              label.className = 'guide-cell-button';
              label.dataset.guideKey = channel.Id+'|'+programme.a+'|'+programme.b+'|'+title;
              label.setAttribute('aria-label',title+', '+channelName+', '+time(programme.a)+' to '+time(programme.b));
              cell.appendChild(label);
            }
            label.appendChild(el('span', title));
            var timeNode=el('small',onNow?'On now':time(from));label.appendChild(timeNode);
            clockCells.push({cell:cell,label:label,timeNode:timeNode,from:from,to:to,programme:!!programme});
            timeline.appendChild(cell);
          }
          var entries = byChannel[channelKey(channel.Id)] || [], inline = channel.CurrentProgram;
          if (inline && (!inline.ChannelId || channelKey(inline.ChannelId) === channelKey(channel.Id))) {
            var from = Date.parse(inline.StartDate), to = Date.parse(inline.EndDate);
            if (from < to && from < finish && start < to && !entries.some(function(entry) { return from < entry.b && entry.a < to; })) {
              entries.push({a:Math.max(from,start),b:Math.min(to,finish),title:inline.Name||'Programme'});
            }
          }
          entries.sort(function(a,b) { return a.a-b.a || a.b-b.b; }).forEach(function(program) {
            if (program.b <= cursor) return;
            if (cursor < program.a) block(cursor, program.a, '—', false);
            block(Math.max(cursor,program.a), program.b, program.title, program.a <= now && program.b > now, program);
            cursor = program.b;
          });
          if (cursor < finish) block(cursor, finish, cursor === start ? (complete ? 'No guide data' : 'Guide incomplete') : '—', false);
          row.appendChild(timeline);
          grid.appendChild(row);
        });
        scheduleBody.appendChild(grid);grid.scrollLeft = scroll;
        var clock={timer:null,update:function(){
          if(guideClock!==clock)return;
          if(version!==epoch||!content.contains(grid)){stopGuideClock();return;}
          if(document.hidden)return;
          var at=Date.now(),within=start<=at&&at<finish,past=Math.max(0,Math.min(1,(at-start)/duration))*100;
          grid.style.setProperty('--guide-now-position',past+'%');
          currentTime.hidden=!within;currentTime.style.left=past+'%';currentTime.classList.toggle('at-end',past>80);
          nowLabel.textContent='Now '+time(at);
          clockCells.forEach(function(entry){
            var elapsed=Math.max(0,Math.min(1,(at-entry.from)/(entry.to-entry.from)))*100;
            var onNow=entry.programme&&entry.from<=at&&at<entry.to;
            entry.cell.style.setProperty('--guide-elapsed-percent',elapsed+'%');
            entry.cell.classList.toggle('on-now',onNow);entry.label.setAttribute('aria-current',onNow?'time':'false');
            entry.timeNode.textContent=onNow?'On now':time(entry.from);
          });
        }};
        guideClock=clock;clock.update();clock.timer=setInterval(clock.update,30000);
        if (key) {
          var restored = Array.prototype.find.call(grid.querySelectorAll('button'), function(control) { return control.dataset.guideKey === key; });
          (restored || controls.querySelector('button')).focus();
        }
      }
      var pages = el('div', undefined, 'actions');
      if (offset > 0) pages.appendChild(button('Previous channels', function() { return visit(start,Math.max(0,offset-channelLimit),'Previous channels'); }));
      if ((result.TotalRecordCount || 0) > offset+channels.length) pages.appendChild(button('Next channels', function() { return visit(start,offset+channelLimit,'Next channels'); }));
      body.appendChild(pages);
      function loadProgrammes() {
        if (pending || complete || version !== epoch) return Promise.resolve();
        pending = true;
        progress.textContent = programmes.length ? 'Loading more programmes. Loaded guide remains available.' : 'Loading programmes. You can change channels or time while waiting.';
        continuation.textContent = 'Loading programmes…';continuation.setAttribute('aria-disabled', 'true');
        return readCatalog('/LiveTv/Programs?Limit=250&StartIndex='+next+'&SortBy=StartDate&SortOrder=Ascending'+query).then(function(schedule) {
          if (version !== epoch) return;
          if (!schedule || !Array.isArray(schedule.Items) || schedule.Items.length > 250 || schedule.Items.some(function(item) { return !item || typeof item !== 'object'; })) throw Error('Invalid programme page.');
          var count = schedule.Items.length, total = schedule.TotalRecordCount;
          if (total !== undefined && (!Number.isSafeInteger(total) || total < next+count)) throw Error('Invalid programme count.');
          if (!count && total > next) throw Error('The guide page was empty before its reported end.');
          programmes = programmes.concat(schedule.Items);next += count;
          complete = total === undefined ? count < 250 : next >= total;
          renderSchedule();
          progress.textContent = complete ? 'Guide loaded.' : 'Partial guide: '+next+' programmes loaded. Load more to continue.';
          continuation.textContent = 'Load more programmes';
          // Retain a bounded TV window. Other times and channel pages remain available.
          if (!complete && next >= 5000) { progress.textContent = 'Partial guide: TV limit reached. Choose another time or channel page.';complete = true; }
          continuation.hidden = complete;
          continuation.setAttribute('aria-disabled', complete ? 'true' : 'false');
          if (complete && document.activeElement === continuation) (scheduleBody.querySelector('button') || controls.querySelector('button')).focus();
        }).catch(function(error) {
          if (version !== epoch) return;
          progress.textContent = (next ? 'Partial guide retained. ' : 'Programme guide unavailable. ')+(error.message || 'Request interrupted.')+' Retry to continue.';
          continuation.textContent = 'Retry programmes';continuation.setAttribute('aria-disabled', 'false');
        }).then(function() { pending = false; });
      }
      renderSchedule();
      if (focusText && !preferred) {
        var target = Array.prototype.find.call(pages.querySelectorAll('button'), function(control) { return control.textContent === focusText; });
        if (target && document.activeElement === controls.querySelector('button')) target.focus();
      }
      return loadProgrammes();
    }).catch(function(error) {
      if (version !== epoch) return;
      body.textContent = '';
      body.appendChild(el('p',error.message||'Guide unavailable.'));
      body.appendChild(button('Retry',function() { return visit(start,offset,'Retry'); }));
    });
  }
  function mapBounded(items, transform) { var cursor=0, result=new Array(items.length); function next(){var index=cursor++;if(index>=items.length)return Promise.resolve();return Promise.resolve(transform(items[index],index)).then(function(value){result[index]=value;return next();});}return Promise.all([next(),next(),next(),next()]).then(function(){return result;}); }
  function showQueue(){content.appendChild(el('h2','Music queue'));var actions=el('div',undefined,'actions');actions.appendChild(button('Load account queue',function(){return request('/Bluefin/Music/Queue').then(function(result){if(result.queue.itemIds.length>200)throw new Error('This TV supports queues up to 200 songs.');queue={queue:result.queue.itemIds.map(function(id){return id.replace(/-/g,'');}),cursor:result.queue.cursor||0,positionTicks:0};queueRevision=result.revision;return show('queue');});}));actions.appendChild(button('Save account queue',function(){if(queueRevision===null)throw new Error('Load the account queue first to avoid replacing newer changes.');return request('/Bluefin/Music/Queue','PUT',{protocolVersion:1,expectedRevision:queueRevision,queue:{itemIds:queue.queue,cursor:queue.queue.length?queue.cursor:null,shuffle:false,repeat:'off'}}).then(function(result){queueRevision=result.revision;message('Account queue saved.');});}));actions.appendChild(button('Clear this TV queue',function(){queue=policy.apply({op:'queue',state:queue,action:'clear'});return show('queue');}));content.appendChild(actions);if(!queue.queue.length){content.appendChild(el('p','Add a song from Music.'));focusFirst(content);return;}
    return mapBounded(queue.queue,function(id){return request('/Items/'+id).catch(function(){return null;});}).then(function(items){items.forEach(function(item,index){if(item)content.appendChild(button((index===queue.cursor?'▶ ':'')+(item.Name||'Song'),function(){queue.cursor=index;return play(item);}));});focusFirst(content);});}
  var playbackControlsTimer = 0;
  var controlsVisible = false;
  function setControlsVisible(visible) {
    controlsVisible = visible;
    var bar = document.querySelector('.playbar');
    var player = node('now');
    if (!visible && bar.contains(document.activeElement)) player.focus();
    player.classList.toggle('show-controls', visible);
    bar.setAttribute('aria-hidden', visible ? 'false' : 'true');
    Array.prototype.forEach.call(bar.querySelectorAll('button'), function(control) {
      control.tabIndex = visible ? 0 : -1;
    });
  }
  function showPlaybackControls() {
    if (!lease && !publicPlaying) return;
    clearTimeout(playbackControlsTimer);
    setControlsVisible(true);
    playbackControlsTimer = setTimeout(function() {
      if ((lease || publicPlaying) && !platform.position().paused && node('tracklist').children.length === 0) {
        setControlsVisible(false);
      }
    }, 4500);
  }
  function resetPlaybackControls() {
    clearTimeout(playbackControlsTimer);
    setControlsVisible(false);
  }
  function publicOpen(kind,scope){
    if(!publicSurface)throw Error('The public catalog is not ready.');
    publicView=true;return publicSurface.open(kind,content,scope);
  }
  function appendPublic(scope,version){
    if(!publicSurface||version!==epoch)return Promise.resolve();
    var host=el('section',undefined,'public-catalog-section');content.appendChild(host);
    return publicSurface.open('home',host,scope);
  }
  var deviceLinks=null,peerAudio=null,peerPlaying=false,deviceNavigation=0;
  function deviceLogo(){
    var picture=document.createElement('picture'),dark=document.createElement('source'),image=document.createElement('img');
    dark.media='(prefers-color-scheme: dark)';dark.srcset='assets/bluefin-connect-dark.svg';
    image.src='assets/bluefin-connect-light.svg';image.alt='Bluefin';picture.appendChild(dark);picture.appendChild(image);return picture;
  }
  function renderDeviceLinks(){
    if(viewName!=='connect'||!deviceLinks)return;
    var old=document.activeElement,key=old&&old.dataset&&old.dataset.deviceFocus,scroll=window.scrollY;
    content.textContent='';content.appendChild(el('h1','Bluefin Connect'));content.appendChild(deviceLinks.view());if(token)content.appendChild(button('Connected library device',function(){return show('libraryDevice');}));
    var controls=Array.from(content.querySelectorAll('[data-device-focus]'));
    var restored=controls.find(function(control){return control.dataset.deviceFocus===key&&!control.disabled;});
    if(restored)restored.focus({preventScroll:true});else if(!key)focusFirst(content);
    window.scrollTo(0,scroll);
  }
  function ensureDeviceLinks(){
    if(deviceLinks)return deviceLinks;
    if(!window.BluefinTVDeviceEngine||!window.BluefinTVDeviceLinks||!window.BluefinTVPeerAudio)
      throw Error('This TV package is missing its standalone device connection components.');
    peerAudio=window.BluefinTVPeerAudio.create({engine:window.BluefinTVDeviceEngine.load,element:node('video'),
      ended:function(){guard(stop);},failed:function(error){guard(stop);showError(error);},notice:message});
    deviceLinks=window.BluefinTVDeviceLinks.create({engine:window.BluefinTVDeviceEngine.load,changed:renderDeviceLinks,
      logo:deviceLogo,account:function(){return show('account');},playPeer:playPeerSong,stopPeer:stop,
      beforeForgetPeer:function(){return peerAudio.active()?stop():Promise.resolve();}});
    return deviceLinks;
  }
  function connectionScreen(){
    var owner=ensureDeviceLinks(),navigation=deviceNavigation;
    return owner.open().then(function(){if(viewName!=='connect'||navigation!==deviceNavigation||document.hidden)return;renderDeviceLinks();return owner.act('status');}).then(function(){if(viewName==='connect'&&navigation===deviceNavigation)renderDeviceLinks();});
  }
  function output(){if(accountMedia&&accountMedia.active())return accountMedia;return peerPlaying||peerAudio&&peerAudio.active()?peerAudio:platform;}
  function playPeerSong(code){
    ensureDeviceLinks();var account=token,past=stop(),own=playbackGeneration;
    var valid=function(){return own===playbackGeneration&&account===token&&!document.hidden;};
    return past.then(function(){if(!valid())throw Error('The shared song selection changed.');return peerAudio.play(code,valid);})
      .then(function(value){
        if(!valid())return peerAudio.stop().then(function(){throw Error('The shared song selection changed.');});
        peerPlaying=true;publicPlaying=true;publicSelection=null;current=null;lease=null;
        node('now').hidden=false;document.body.classList.add('playing');node('playingTitle').textContent=value.item.title;
        node('next').disabled=true;node('previous').disabled=true;node('upNext').disabled=true;
        playbackOpener=document.activeElement;showPlaybackControls();node('pause').focus();message('');
      });
  }
  function libraryAccountScreen(){
    if(!connectionPanel)throw Error('The connection form is unavailable.');
    content.appendChild(connectionPanel);node('accountCode').focus();message('');return Promise.resolve();
  }
  async function libraryDeviceScreen(){
    const captured=accountClient.session;
    const allowed=function(){return accountClient.session===captured&&!!captured;};
    const visible=function(){return viewName==='libraryDevice'&&!document.hidden;};
    const render=function(){if(!visible()||!libraryDevice)return;content.textContent='';content.appendChild(el('h1','Connected library device'));
      content.appendChild(button('Back to Connect',function(){return show('connect');}));content.appendChild(libraryDevice.view());};
    libraryDevice=window.BluefinTVConnectedDevice.createServer({engine:window.BluefinTVDeviceEngine.load,
      request:function(command){return accountClient.nas(command);},allowed:allowed,visible:visible,changed:render,logo:deviceLogo});
    render();await libraryDevice.act('status');render();
  }

  function playLibrary(item,items,parent){
    if(!publicSurface||!publicSurface.client.visible(item)||parent&&!publicSurface.client.visible(parent))throw Error('This public item is unavailable.');
    if(busy)return Promise.reject(Error('Wait for the current action.'));
    if(typeof platform.playLibrary!=='function')throw Error('Public media is unavailable on this TV.');
    busy=true;var account=token,opener=document.activeElement,selection=item,queueItems=(items||[item]).slice(0,512),index=queueItems.indexOf(item),owner;
    var stopping=stop();owner=playbackGeneration;
    function valid(){if(owner!==playbackGeneration||account!==token||document.hidden||!publicSurface.client.visible(selection)||parent&&!publicSurface.client.visible(parent))throw Error('Playback was cancelled.');}
    return stopping.then(function(){valid();return publicSurface.client.plan(selection,'play');})
      .then(function(plan){
        valid();window.BluefinPublic.mediaURL(plan);
        playbackOpener=opener;publicPlaying=true;publicSelection=selection;publicQueue=queueItems;publicQueueIndex=Math.max(0,index);publicParent=parent;
        current={Id:selection.id,Name:selection.title,Type:selection.kind==='movie'||selection.kind==='episode'?'Movie':'Audio'};
        node('playingTitle').textContent=selection.title;node('now').hidden=false;document.body.classList.add('playing');
        node('previous').disabled=publicQueueIndex===0;node('next').disabled=publicQueueIndex+1>=publicQueue.length;node('upNext').disabled=publicQueue.length<2;
        return platform.playLibrary(plan);
      }).then(function(){
        valid();showPlaybackControls();node('pause').focus();
        message(selection.attribution+' · '+(selection.license.label||selection.license.name));
      }).catch(function(e){if(owner===playbackGeneration)return stop().then(function(){throw e;});throw e;})
      .finally(function(){busy=false;});
  }
  function publicPreferencesChanged(){
    if(publicSelection&&(!publicSurface.client.visible(publicSelection)||publicParent&&!publicSurface.client.visible(publicParent))||publicDirectory&&(!publicSurface.client.directoryAvailable()||publicDirectory.country!==publicSurface.client.preferences().directoryCountry))guard(stop);
  }
  function freeTV(rendering){
    if(busy&&!rendering)return Promise.reject(new Error('Wait for the current action.'));
    if(challenge)return cancelChallenge().then(freeTV);
    stopGuideClock();if(publicSurface)publicSurface.cancel();publicView=false;cancelCatalog();epoch++;viewName='freeTV';browseHistory=[];content.textContent='';
    content.appendChild(el('h1','Live TV'));
    content.appendChild(button(token?'Library channels and guide':'Connect a library',function(){return token?show('guide'):show('account');}));
    content.appendChild(el('p','Public channels play directly from the broadcaster. Programmes and audio languages follow its schedule.'));
    content.appendChild(button(freeTVEnabled?'Hide free channels':'Show free channels',function(){
      freeTVEnabled=!freeTVEnabled;try{localStorage.setItem('bluefin.freeTV.enabled',String(freeTVEnabled));}catch(_){}
      if(!freeTVEnabled&&publicSurface)publicSurface.client.cancel();
      return (publicPlaying&&!publicSelection&&!freeTVEnabled?stop():Promise.resolve()).then(function(){return freeTV(true);});
    }));
    var publicRows=[];
    if(freeTVEnabled)policy.apply({op:'publicLive'}).forEach(function(channel){
      var card=el('section',undefined,'shelf public-channel-detail');card.appendChild(el('h2',channel.name));card.appendChild(el('p',channel.description));
      if(window.BluefinPublic)publicRows.push(window.BluefinPublic.programmeRow(card,channel));
      card.appendChild(button('Watch '+channel.name,function(){return playPublicTV(channel.id);},true));
      card.appendChild(el('p',channel.credit));card.appendChild(el('p',channel.sourceUrl));card.appendChild(el('p',channel.licenseUrl));content.appendChild(card);
    });
    var directoryHost=el('section',undefined,'public-directory-section');content.appendChild(directoryHost);
    if(publicSurface&&publicRows.length)stopPublicGuide=window.BluefinPublic.watchProgrammeRows(publicRows,publicSurface.client);
    focusFirst(content);message('');return publicSurface?publicSurface.open('directory',directoryHost):Promise.resolve();
  }
  function playPublicDirectory(id){
    if(!freeTVEnabled||!publicSurface||!publicSurface.client.directoryAvailable())throw Error('This public directory is off.');
    if(!platform.canPlay('video')||typeof platform.playLibrary!=='function')throw Error('This TV cannot play this public HLS channel.');
    if(busy)return Promise.reject(Error('Wait for the current action.'));
    busy=true;var account=token,country=publicSurface.client.preferences().directoryCountry,owner,opener=document.activeElement;
    var stopping=stop();owner=playbackGeneration;
    function valid(){if(owner!==playbackGeneration||account!==token||document.hidden||!freeTVEnabled||!publicSurface.client.directoryAvailable()||country!==publicSurface.client.preferences().directoryCountry)throw Error('Playback was cancelled.');}
    return stopping.then(function(){valid();return publicSurface.client.directoryPlan(id);}).then(function(channel){
      valid();var plan=window.BluefinLiveDirectory.plan(channel);window.BluefinPublic.mediaURL(plan);
      publicDirectory={id:id,country:country};publicPlaying=true;playbackOpener=opener;current={Id:channel.id,Name:channel.name,Type:'TvChannel'};
      node('playingTitle').textContent=channel.name;node('now').hidden=false;document.body.classList.add('playing');
      return platform.playLibrary(plan).then(function(){valid();showPlaybackControls();node('pause').focus();message(channel.credit);});
    }).catch(function(error){if(owner===playbackGeneration)return stop().then(function(){throw error;});throw error;}).finally(function(){busy=false;});
  }
  function playPublicTV(id){
    if(!freeTVEnabled)throw new Error('Free TV is turned off on this device.');
    var channel=policy.apply({op:'publicLive',id:id});
    if(!platform.canPlay('video')||typeof platform.playPublic!=='function')throw new Error('This TV cannot play the broadcaster’s HLS stream.');
    if(busy)return Promise.reject(new Error('Wait for the current action.'));
    busy=true;var account=token,version,opener=document.activeElement;
    var stopping=stop();version=playbackGeneration;
    function currentRequest(){if(account!==token||version!==playbackGeneration||document.hidden||!freeTVEnabled)throw new Error('Playback was cancelled.');}
    return stopping.then(function(){
      currentRequest();playbackOpener=opener;publicPlaying=true;current={Id:channel.id,Name:channel.name,Type:'TvChannel'};
      node('playingTitle').textContent=channel.name;node('now').hidden=false;document.body.classList.add('playing');
      return platform.playPublic(channel.streamUrl);
    }).then(function(){currentRequest();showPlaybackControls();node('pause').focus();message(channel.credit);})
      .catch(function(error){if(version===playbackGeneration)return stop().then(function(){throw error;});throw error;})
      .finally(function(){busy=false;});
  }
  function play(item,start,selection){
    if(!leaseAvailable)throw Error('This library does not offer TV playback.');if(busy)return Promise.reject(Error('Wait for the current action.'));busy=true;
    const kind=item.Type==='Audio'?'audio':'video',opener=playbackOpener||document.activeElement,captured=accountClient.session;
    let own;
    return stop().then(function(){
      own=playbackGeneration;playbackOpener=opener;
      const body=policy.apply({op:'lease',item:item.Id,kind:kind,startTicks:start||0});
      if(selection){body.playback.audioStreamIndex=selection.audio;body.playback.subtitleStreamIndex=selection.subtitle;}
      return request('/Bluefin/TV/v1/leases','POST',body);
    }).then(async function(result){
      grantURL(result.releaseUrl,true);const path=grantURL(result.mediaUrl,false);
      if(captured!==accountClient.session||own!==playbackGeneration||document.hidden){await request(result.releaseUrl,'DELETE').catch(function(){});throw Error('Playback was cancelled.');}
      await accountClient.media(path,kind);lease=result;current=item;
      accountMedia ||= window.BluefinTVAccountMedia.create({engine:window.BluefinTVDeviceEngine.load,account:accountClient,element:node('video'),
        ended:function(){guard(stop);},failed:function(error){guard(stop);showError(error);}});
      node('playingTitle').textContent=item.Name||'Now playing';node('now').hidden=false;document.body.classList.add('playing');
      await accountMedia.play(path,kind,function(){return captured===accountClient.session&&own===playbackGeneration&&!document.hidden;});
      showPlaybackControls();node('pause').focus();message('Playing through your encrypted library connection.');return report('/Sessions/Playing');
    }).catch(function(error){return stop().then(function(){throw error;});}).finally(function(){busy=false;});
  }
  function report(path,keepalive){if(!lease||!current||!token)return Promise.resolve();var position=output().position();return request(path,'POST',{ItemId:current.Id,PlaySessionId:lease.playSessionId,PositionTicks:Math.round(position.position*10000000),IsPaused:!!position.paused,CanSeek:position.duration>0,PlayMethod:'Transcode'},keepalive).catch(function(){/* Reporting never elevates playback rights or retries account writes. */});}
  function stop(){playbackGeneration++;var peerRetirement=Promise.all([peerAudio?peerAudio.stop():Promise.resolve(),accountMedia?accountMedia.stop():Promise.resolve()]);peerPlaying=false;if(publicSurface)publicSurface.client.cancel();publicPlaying=false;publicSelection=null;publicQueue=[];publicQueueIndex=0;publicParent=null;publicDirectory=null;node('next').disabled=false;node('previous').disabled=false;node('upNext').disabled=true;resetPlaybackControls();var previous=lease;var stopped=report('/Sessions/Playing/Stopped',true);lease=null;current=null;platform.stop();document.getElementById('now').hidden=true;document.body.classList.remove('playing');document.getElementById('tracklist').textContent='';if(playbackOpener && document.body.contains(playbackOpener))playbackOpener.focus();playbackOpener=null;if(previous)message('Playback stopped.');if(previous){grantURL(previous.releaseUrl,true);return Promise.all([peerRetirement,stopped,request(previous.releaseUrl,'DELETE',undefined,true).catch(function(){})]);}return peerRetirement;}
  function handoffPublic(url,verify){
    var account=token;
    if(verify&&!verify())return Promise.reject(Object.assign(Error('This public selection changed.'),{name:'AbortError'}));
    var pending=stop(),own=playbackGeneration;
    return pending.then(function(){
      if(own!==playbackGeneration||account!==token||verify&&!verify())throw Object.assign(Error('This public selection changed.'),{name:'AbortError'});
      return platform.handoff(url);
    });
  }
  function step(action){if(publicSelection){var next=publicQueueIndex+(action==='previous'?-1:1);if(next<0||next>=publicQueue.length)return Promise.resolve();return playLibrary(publicQueue[next],publicQueue,publicParent);}if(publicPlaying)return Promise.resolve();queue=policy.apply({op:'queue',state:queue,action:action});var id=queue.queue[queue.cursor];if(!id)return stop();return request('/Items/'+id).then(function(item){return play(item);});}
  function seek(delta){if(peerPlaying){var owned=peerAudio.position();return peerAudio.seek(Math.max(0,owned.position+delta));}if(publicPlaying&&!publicSelection)return;var position=output().position();var target=policy.apply({op:'seek',position:Math.round(position.position*1000),delta:delta*1000,duration:Math.round(position.duration*1000)});if(lease&&current&&current.Type==='Audio')return play(current,target*10000);output().seek(target/1000);}
  function showPublicQueue(offset){
    if(!publicSelection)return;var host=node('tracklist'),items=publicQueue,parent=publicParent;host.textContent='';
    offset=offset===undefined?Math.max(0,publicQueueIndex-20):offset;var end=Math.min(items.length,offset+60);
    host.appendChild(el('h2','Playing Next'));
    if(offset>0)host.appendChild(button('Earlier chapters',function(){showPublicQueue(Math.max(0,offset-60));}));
    items.slice(offset,end).forEach(function(item,index){var b=button((offset+index===publicQueueIndex?'Playing: ':'')+item.title,function(){return playLibrary(item,items,parent);});host.appendChild(b);});
    if(end<items.length)host.appendChild(button('Later chapters',function(){showPublicQueue(end);}));
    host.appendChild(button('Back to player',closeTracks));showPlaybackControls();focusFirst(host);
  }
  function tracks(){var host=document.getElementById('tracklist');host.textContent='';var nativeTracks=output().tracks();nativeTracks.forEach(function(track){host.appendChild(button(track.type+' · '+track.label,function(){output().selectTrack(track);host.textContent='';document.getElementById('tracks').focus();}));});
    // The safe server output may have a single transcoded track. Original item
    // stream indexes re-negotiate a new grant instead of mutating its fixed URL.
    (current&&current.MediaStreams||[]).filter(function(s){return s.Type==='Audio'||s.Type==='Subtitle';}).slice(0,32).forEach(function(track){host.appendChild(button('Source '+track.Type+' · '+(track.DisplayTitle||track.Language||track.Index),function(){var item=current,position=output().position().position;return play(item,Math.round(position*10000000),{audio:track.Type==='Audio'?track.Index:null,subtitle:track.Type==='Subtitle'?track.Index:null});}));});
    if(!host.children.length)host.appendChild(el('p','No selectable tracks are exposed by this stream.'));
    host.appendChild(button('Back to player',closeTracks));
    focusFirst(host);
  }
  function closeTracks() {
    node('tracklist').textContent = '';
    node('tracks').focus();
    showPlaybackControls();
  }
  function remoteBack() {
    if(viewName==='connect')return show('home');
    if (lease || publicPlaying) {
      if (node('tracklist').children.length) return closeTracks();
      return stop();
    }
    if(publicSurface&&publicView){if(publicSurface.hasHistory())return publicSurface.back();return viewName==='home'?platform.exit():show('home');}
    if(viewName==='freeTV'||viewName==='connect'||viewName==='libraryAccount'||viewName==='account'&&!token)return show('home');
    if (token) return backToBrowse();
    if(challenge){challenge=null;node('deviceChallenge').hidden=true;return;}
    return platform.exit();
  }
  function focusFirst(host){var target=host.querySelector('button,input,select');if(target)target.focus();}
  function move(key){var nodes=Array.prototype.filter.call(document.querySelectorAll('button,input,select,summary,a[href]'),function(node){return !node.disabled&&node.getClientRects().length&&getComputedStyle(node).visibility!=='hidden';});var active=document.activeElement;if(nodes.indexOf(active)<0){var initial=nodes.find(function(node){var box=node.getBoundingClientRect();return box.bottom>0&&box.top<window.innerHeight&&box.right>0&&box.left<window.innerWidth;});if(initial)initial.focus();return;}var rect=active.getBoundingClientRect(),cx=rect.left+rect.width/2,cy=rect.top+rect.height/2;var best=null,score=Infinity;nodes.forEach(function(node){if(node===active)return;var box=node.getBoundingClientRect(),dx=box.left+box.width/2-cx,dy=box.top+box.height/2-cy;var along=key==='ArrowRight'?dx:key==='ArrowLeft'?-dx:key==='ArrowDown'?dy:-dy,across=key==='ArrowLeft'||key==='ArrowRight'?Math.abs(dy):Math.abs(dx);if(along>5&&along+across*3<score){score=along+across*3;best=node;}});if(best){best.focus();best.scrollIntoView({block:'nearest',inline:'nearest'});}}
  node('deviceConnect').onclick=function(){guard(function(){return show('connect').then(function(current){if(current&&viewName==='connect'&&!document.hidden)return ensureDeviceLinks().act('issue');});});};
  node('connect').onsubmit=connect;
  node('requestApproval').onclick=function(){guard(async function(){showApproval(await accountClient.requestAccess());});};
  node('resumeAccount').onclick=function(){guard(async function(){await acceptAccount(await accountClient.resume());});};
  node('discardAccount').onclick=function(){guard(async function(){await accountClient.discard();challenge=null;node('deviceChallenge').hidden=true;message('Saved connection retired.');});};
  document.querySelectorAll('[data-view]').forEach(function(node){node.onclick=function(){guard(function(){return show(node.dataset.view);});};});
  document.getElementById('pause').onclick=function(){guard(function(){return output().pause();});};document.getElementById('stop').onclick=function(){guard(stop);};document.getElementById('rewind').onclick=function(){guard(function(){seek(-10);});};document.getElementById('forward').onclick=function(){guard(function(){seek(30);});};document.getElementById('next').onclick=function(){guard(function(){return step('next');});};document.getElementById('previous').onclick=function(){guard(function(){return step('previous');});};document.getElementById('tracks').onclick=function(){guard(tracks);};node('upNext').onclick=function(){showPublicQueue();};
  async function signOut(){
    stopGuideClock();const cleanup=stop(),retirement=accountClient.logout();
    if(catalogController)catalogController.abort();epoch++;token='';user='';leaseAvailable=false;searchState=null;searchFacets=null;homeHistory=null;
    artURLs.forEach(function(url){URL.revokeObjectURL(url);});artURLs=[];queue={queue:[],cursor:0,positionTicks:0};queueRevision=null;
    const results=await Promise.allSettled([cleanup,retirement]);
    if(results[1].status==='rejected')throw results[1].reason;
    if(results[0].status==='rejected')throw results[0].reason;
    location.reload();
  }

  ['pointerdown', 'pointermove', 'touchstart', 'mousemove'].forEach(function(event) {
    node('now').addEventListener(event, showPlaybackControls, {passive: true});
  });
  document.addEventListener('keydown',function(event){
    if (lease || publicPlaying) {
      var wasHidden = !controlsVisible;
      showPlaybackControls();
      if (wasHidden && (event.key === 'Enter' || event.keyCode === 13)) {
        event.preventDefault();
        node('pause').focus();
        return;
      }
    }
    var key=(event.key&&event.key!=='Unidentified'?event.key:null)||({37:'ArrowLeft',38:'ArrowUp',39:'ArrowRight',40:'ArrowDown',13:'Enter',10009:'Back',461:'Back',415:'MediaPlay',19:'MediaPause',413:'MediaStop',412:'MediaRewind',417:'MediaFastForward',10232:'MediaTrackPrevious',10233:'MediaTrackNext',10252:'MediaPlayPause'}[event.keyCode]);if(/^Arrow/.test(key)){if(event.target.tagName==='SELECT')return;if(event.target.tagName==='INPUT'&&(key==='ArrowLeft'||key==='ArrowRight'))return;event.preventDefault();move(key);}else if(key==='Back'||key==='Escape'||key==='Backspace'&&event.target.tagName!=='INPUT'){event.preventDefault();guard(remoteBack);}else if(key==='MediaPlayPause'||key==='MediaPlay'||key==='MediaPause'){event.preventDefault();guard(function(){return output().pause(key==='MediaPlay'?false:key==='MediaPause'?true:undefined);});}else if(key==='MediaStop'){guard(stop);}else if(key==='MediaRewind'){seek(-10);}else if(key==='MediaFastForward'){seek(30);}else if(key==='MediaTrackNext'){guard(function(){return step('next');});}else if(key==='MediaTrackPrevious'){guard(function(){return step('previous');});}});
  document.addEventListener('visibilitychange',function(){if(document.hidden){if(deviceLinks)deviceLinks.suspend().catch(showError);if(publicSurface)publicSurface.cancel();resetPlaybackControls();guard(stop);guard(suspendAccount);token='';user='';requestControllers.forEach(function(c){c.abort();});}else if(!pageExited){accountLifecycle++;if(deviceLinks)deviceLinks.resume().catch(showError);guard(function(){return resumeAccount();});if(publicSurface&&publicView)guard(function(){return publicSurface.render();});if(token){if(guideClock)guideClock.update();message('Playback stopped while Bluefin was in the background. Select Play to resume.');}}});
  window.addEventListener('bluefin-mesh-retired',function(){token='';user='';leaseAvailable=false;guard(stop);guard(suspendAccount);message('The library connection closed. Resume its saved connection to continue.');});
  window.addEventListener('pagehide',function(){pageExited=true;if(deviceLinks)deviceLinks.destroy().catch(showError);if(publicSurface)publicSurface.cancel();stopGuideClock();if(challenge&&challenge.disposeQR)challenge.disposeQR();guard(stop);guard(suspendAccount);token='';});
  setInterval(function(){if(!lease&&!publicPlaying)return;var p=output().position();document.getElementById('clock').textContent=Math.floor(p.position/60)+':'+('0'+Math.floor(p.position%60)).slice(-2);if(Date.now()-lastReport>10000){lastReport=Date.now();guard(function(){return report('/Sessions/Playing/Progress');});}},1000);
  node('freeTV').onclick=function(){guard(function(){return show('freeTV');});};
  const startupLifecycle=accountLifecycle;
  policy.load().then(function(){
    node('freeTV').disabled=false;
    platform.init(function(){
      if(publicSelection&&publicQueueIndex+1<publicQueue.length)guard(function(){return step('next');});
      else if(!publicPlaying&&current&&current.Type==='Audio'&&queue.queue.length&&queue.cursor+1<queue.queue.length)guard(function(){return step('next');});
      else guard(stop);
    },function(e){guard(stop);showError(e);});
    if(window.BluefinPublic){
      var storage;try{storage=window.localStorage;}catch(_){}
      publicSurface=window.BluefinPublic.create({policy:policy,storage:storage,context:function(){return token;},notice:message,
        play:playLibrary,playDirectory:playPublicDirectory,freeTVEnabled:function(){return freeTVEnabled;},preferencesChanged:publicPreferencesChanged,routeChanged:function(){publicView=true;},
        home:function(){return show('home');},freeTV:function(){return show('freeTV');},
        sportsGuide:function(){return show(token?'librarySports':'guide');},
        handoff:handoffPublic});
      node('nav').hidden=false;node('utilities').hidden=false;message('');return show('home');
    }
    message('');node('accountCode').focus();
  }).then(async function(){try{await resumeAccount(startupLifecycle);}catch(error){if(accountForeground())message(error.message||'Resume Bluefin Connect to restore this library.');}}).catch(function(e){var submit=document.querySelector('button[type=submit]');if(submit)submit.disabled=true;showError(e);});
}());
