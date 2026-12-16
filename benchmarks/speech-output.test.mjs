import {test} from "node:test";
import assert from "node:assert/strict";
import {localSpeaker} from "../apps/desktop/ui/speech-output.js";
function fixture(voices, monitor=async()=>true) {
  const said=[], status=[];
  let cancelled=0;
  const speaker=localSpeaker({getVoices:()=>voices,speak:v=>said.push(v),cancel:()=>cancelled++},
    class {constructor(text){this.text=text;}}, monitor, text=>status.push(text));
  return {speaker,said,status,cancelled:()=>cancelled};
}
test("speech output excludes network voices and cancels playback by turn",async()=>{
  const cloud={lang:"fr-FR",default:true,localService:false};
  assert.equal(await fixture([cloud]).speaker.speak(1,"secret",false,"fr"),false);
  const f=fixture([cloud,{lang:"fr-CA",localService:true}]);
  assert(await f.speaker.speak(2,"Bonjour",true,"fr"));
  assert.equal(f.said[0].voice.lang,"fr-CA");
  f.speaker.cancel(1);
  assert.equal(f.cancelled(),0);
  f.speaker.cancel(2);
  assert.equal(f.cancelled(),1);
  assert.equal(f.status.at(-1),"");
});
test("late microphone permission cannot restart an interrupted reply",async()=>{
  let ready;
  const f=fixture([{lang:"en",localService:true}],(_,on)=>on?new Promise(r=>ready=r):Promise.resolve());
  const done=f.speaker.speak(1,"old",true,"en");
  f.speaker.cancel();
  ready(true);
  assert.equal(await done,false);
  assert.equal(f.said.length,0);
});
