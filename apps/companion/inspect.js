// Serialized as a fixed function by the browser scripting API. No page-provided
// selector, command, secret or arbitrary JavaScript crosses the boundary.
export function inspectPage(){
  if(window.top!==window || !["http:","https:"].includes(location.protocol) ||
     document.visibilityState!=="visible" ||
     document.querySelector('input[type=password], [autocomplete^="cc-"], [autocomplete="one-time-code"], iframe') ||
     /payment|checkout|banking|password|verify.identity|two.factor|登入|密码|验证码|支付/i.test(document.title+" "+location.pathname))
    return null;
  const roots=document.querySelectorAll("main,article,[role=main]");
  const root=roots.length===1?roots[0]:document.body;
  const lines=[];
  for(const el of root.querySelectorAll("h1,h2,h3,p,li,td,th,figcaption")){
    if (el.closest("form,nav,aside,dialog,textarea,[contenteditable],[aria-hidden=true]") ||
        el.querySelector("input,textarea,select,[contenteditable],p,li")) continue;
    const r=el.getBoundingClientRect();
    if (r.bottom<=0 || r.top>=innerHeight || r.left>=innerWidth || r.right<=0 || !r.width || !r.height)continue;
    const style=getComputedStyle(el);
    if (style.visibility!=="visible" || style.opacity==="0") continue;
    const text=el.innerText?.trim();
    if (text) lines.push(text);
    if (lines.length>=80 || lines.join("\n").length>=2400)break;
  }
  const text=Array.from(lines.join("\n")).slice(0,2400).join("");
  if(!text || /card number|security code|verification code|one.time code|验证码|信用卡/i.test(text))return null;
  return {origin:location.origin,document:performance.timeOrigin,text};
}
