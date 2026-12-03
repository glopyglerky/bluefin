import React, {useEffect, useState} from 'react';
import {Image} from 'react-native';
import {Session} from './session.mjs';

export function AccountArtwork({client,item,backdrop=false}:{client:Session|null,item:any,backdrop?:boolean}) {
  const [source,setSource]=useState<{uri:string}|undefined>();
  useEffect(()=>{
    let current=true;setSource(undefined);
    void client?.artworkSource(item,backdrop).then(value=>{if(current)setSource(value);}).catch(()=>{});
    return()=>{current=false;};
  },[client,item.Id,backdrop]);
  return source?<Image source={source} resizeMode="cover" style={{position:'absolute',width:'100%',height:'100%'}}/>:null;
}
