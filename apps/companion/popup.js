import {inspectPage} from "./inspect.js";
const api=globalThis.browser??globalThis.chrome;
const $=id=>document.getElementById(id);
async function snapshot(){
  const [tab]=await api.tabs.query({active:true,currentWindow:true});
  if(!tab?.id||tab.incognito)throw Error();
  const [frame]=await api.scripting.executeScript({target:{tabId:tab.id},func:inspectPage});
  if(!frame?.result||frame.frameId!==0)throw Error();
  return {tab:tab.id,window:tab.windowId,documentId:frame.documentId,...frame.result};
}
try {
  const original=await snapshot();
  $("preview").textContent=original.text;
  $("state").textContent=original.origin;
  $("send").disabled=false;
  $("send").onclick=async()=>{
    $("send").disabled=true;
    const code=$("code").value.trim();
    $("code").value="";
    const found=code.match(/^([1-9]\d{3,4})-([0-9a-f]{32})$/);
    if(!found||Number(found[1])>65535){$("state").textContent="Check the desktop code.";$("send").disabled=false;return;}
    try{
      const socket=new WebSocket("ws://127.0.0.1:"+found[1]+"/preview");
      let accepted=false;
      const timeout=setTimeout(()=>socket.close(),5000);
      socket.onopen=async()=>{
        try{
          const now=await snapshot();
          if(JSON.stringify(original)!==JSON.stringify(now))throw Error();
          socket.send(JSON.stringify({code:found[2],origin:now.origin,text:now.text}));
        }catch{socket.close();}
      };
      socket.onmessage=({data})=>{accepted=data==="accepted";socket.close();};
      socket.onclose=()=>{
        clearTimeout(timeout);
        $("preview").textContent="";
        $("state").textContent=accepted?"Review the excerpt in Skydive.":"Window changed or pairing failed. Reopen this panel.";
      };
    }catch{$("state").textContent="Could not reach the desktop app.";}
  };
}catch{$("state").textContent="No safe visible text. Open an ordinary page outside private browsing.";}
