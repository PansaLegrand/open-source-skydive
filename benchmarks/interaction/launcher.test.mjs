// Exercise the production composer. Only the native IPC boundary is simulated.
// Drive user input with Playwright and release pending operations explicitly.
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { editorRecovery } from "./editor-recovery.mjs";
import { journeys } from "./cases.mjs";
import { typedBlank, typedCorrection, typedScopeLoss, windowReview } from "./typed-desktop.mjs";
import { keyboardReview, keyboardStop, keyboardSetup, keyboardPayload } from "./keyboard.mjs";
import { searchForm } from "./search-form.mjs";
import { launchReview, searchReview, launchActions } from "./launch-review.mjs";
import { micActivity, micRestore, micDefault, micRetire, micContinuous } from "./voice-activity.mjs";
import { excerptEvidence, excerptMissing, excerptRetired } from "./excerpt-evidence.mjs";
import { chromium } from "playwright-core";
import { readFileSync } from "node:fs";
import { setTimeout as wait } from "node:timers/promises";

// Production entry and its static module graph only. Loading smoke fixtures
// during an ordinary launch would cross the native smoke-mode boundary.
const assets = new Set([
  "/launcher.html", "/launcher.css", "/launcher.js", "/align.js", "/speech-output.js",
  "/pi-bridge.js", "/pi-worker.js", "/assist-panel.js", "/live-panel.js",
  "/voice-ui.js", "/voice-speaker.js", "/voice-continuous.js", "/sources-panel.js", "/settings-panel.js", "/consent-cards.js",
  "/answer-review.js", "/editor-recovery.js", "/search-review.js", "/access-checks.js",
]);
let browser;
const goal = "Make the window wider, then select Blue Report.";
const revised = "Wait, select Green Report instead.";
const win = {id:21, pid:14, app_name:"Reports", title:"Daily reports"};
const first = {automatic:"window",plan:{kind:"window_action",tool:{operation:"wider"}},action_label:"Widen window by 80",more_steps:true};
const select = name => ({automatic:"window",plan:{kind:"window_action",tool:{operation:"select_row",element_id:name}},
  action_label:"Select row “" + name + " Report”",more_steps:false});
before(async () => {
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)));
  browser = await chromium.launch({ channel:"chrome", headless:true, env });
});
after(async () => { await browser?.close(); });

async function eventually(condition) {
  for(let n=0;n<200;n++) {
    if(condition()) return;
    await wait(15);
  }
  assert.fail("Expected IPC event did not arrive");
}

async function fixture(t, permission=true, previous=null, symbol=false, desktop=null) {
  const page = await browser.newPage({viewport:{width:610,height:720}});
  page.setDefaultTimeout(3500);
  const errors=[], plans=[], starts=[], permissions=[], effects=[], launches=[];
  const state={turn_id:1, selected_window:permission && !previous && !desktop ? win : null, previous_window:previous, model:"Offline test planner", planner_connected:true,
    capabilities:{platform:"macos",accessibility:permission,global_stop:permission,screen_capture:permission,overlay:true,window_listing:true},
    voice_engine:"Whisper Base",listening:false, assisting:false, controller_state:"idle", active_mark_count:0};
  let stops=0;
  const edits=[],choices=[];
  const pi={calls:[],respond:null};
  const audio={starts:[], denied:false, stopDelay:null};
  function retire(){
    state.turn_id++;
    delete state.voice_error;
    delete state.voice_activity;
    delete state.starting_voice;
    state.next_step_ready=false;
    state.listening=false;
    state.speech_card=null;
    state.assisting=false;
  }
  t.after(async()=>{
    for(const p of plans) p.resolve({id:p.id,...first});
    await page.close();
    assert.deepEqual(errors,[]);
  });
  page.on("pageerror",e=>errors.push(e.message));
  await page.route("**/*", route=>{
    const {origin,pathname}=new URL(route.request().url());
    if (pathname === "/launcher-smoke.js") errors.push("Smoke fixtures loaded outside smoke mode");
    if (origin!=="https://launcher.invalid" || !assets.has(pathname))
      return route.abort();
    const body=readFileSync(new URL("../../apps/desktop/ui"+pathname,import.meta.url));
    const contentType=pathname.endsWith(".js")?"text/javascript":pathname.endsWith(".css")?"text/css":"text/html";
    return route.fulfill({contentType:contentType+"; charset=utf-8",body});
  });
  await page.exposeFunction("bridge",async (command,args={})=>{
    switch(command){
      case "expand_launcher": return;
      case "shell_ready": return {symbol, open:true};
      case "is_smoke": return false;
      case "configure":
        if (!desktop?.configure) {
          errors.push("Unexpected configuration");
          throw Error("Unexpected configuration");
        }
        Object.assign(state,desktop.configure(args.config));
        retire();
        return {...state};
      case "session_status":
        if (audio.statusUnavailable) throw Error("Status unavailable");
        return {...state};
      case "live_status": return {active:false,configured:false};
      case "list_desktop_windows": return permission ? desktop?.windows ?? [win] : [];
      case "select_window": {
        if (args.previousToken != null) {
          if (args.windowId || args.windowPid || args.expectedTurn!==state.turn_id) errors.push("Unbound scope request");
          if (state.previous_window?.token!==args.previousToken) throw Error("Window changed. Choose again.");
          if (state.previous_window.id != null) {
            const match=desktop?.windows?.find(w=>w.id===state.previous_window.id && w.pid===state.previous_window.pid);
            if (!match) throw "The window changed. Select it again.";
            state.selected_window={...match};
          } else {
            state.selected_window={...win,app_name:state.previous_window.app_name,title:state.previous_window.title};
          }
        } else if (args.windowId != null) {
          const match=desktop?.windows.find(w=>w.id===args.windowId && w.pid===args.windowPid);
          if (!match) throw "The window changed. Select it again.";
          state.selected_window={...match};
        } else {
          state.selected_window=null;
        }
        state.previous_window=null;
        retire();
        return {...state};
      }
      case "shell_action":
        if (symbol && args.action==="collapse") {audio.collapsed=true;return;}
        if (["background_on","background_off"].includes(args.action)) {
          state.background_mode=args.action==="background_on";
          return;
        }
        if (!["voice","mute"].includes(args.action)) errors.push("Unexpected shell action");
        if (args.action==="voice") {
          if (state.turn_id!==args.expectedTurn || state.listening) errors.push("Unexpected microphone start");
          audio.starts.push(args.expectedTurn);
          if (audio.denied) throw "Microphone access denied.";
          if (audio.starting) {state.starting_voice=true;return;}
          if (audio.immediateError) {
            retire();
            state.voice_error=audio.immediateError;
            return;
          }
        }
        state.listening=args.action==="voice";
        return;
      case "private_handoff":
        state.private=!args.resume;
        state.selected_window=null;
        retire();
        return {...state};
      case "preview_text":
        if (args.expectedTurn!==state.turn_id || !args.task) throw Error("Stale excerpt");
        return {id:++state.turn_id,text:"Public units 314"};
      case "preview_source": {
        if (!desktop?.preview || args.expected!==state.turn_id || state.selected_window || !args.task) {
          errors.push("Invalid external preview");
          throw Error("Invalid preview");
        }
        const id=++state.turn_id;
        return {id,text:await desktop.preview(args.request)};
      }
      case "follow_guide":
        if (args.id!==state.turn_id) throw Error("Stale guide");
        return new Promise(resolve=>{pi.finishWalk=resolve;});
      case "pi_exchange":
        pi.calls.push(args);
        return pi.respond(args);
      case "propose": {
        if (args.expectedTurn!==state.turn_id) errors.push("Stale planner request");
        // The simulated host stores the reviewed identity. No target, app
        // name or operation supplied by the WebView may change the scope.
        if (args.reviewTurn != null) {
          const pending=plans.find(p=>p.id===args.reviewTurn);
          if (pending?.answer?.review?.kind==="window") {
            const target=pending.windowTarget;
            const match=desktop?.windows.find(w=>w.id===target.id && w.pid===target.pid &&
                w.app_name===target.app_name && w.title===target.title);
            if (pending.id!==state.turn_id || pending.args.task!==args.task || !match)
              throw "The reviewed window changed. No action was taken.";
            state.selected_window={...match};
            state.voice_window_grant=null;
          }
        }
        if (args.speechPrevious != null) {
          const prior=state.previous_window;
          if (args.speechPrevious!==prior?.token || args.speechWindow || args.image ||
              !args.speechPlan || !state.listening || args.speechTurn!==state.turn_id ||
              state.speech_card?.text!==args.task || state.selected_window)
            throw Error("Invalid spoken window request");
          state.selected_window={...win,title:prior.title};
          state.previous_window=null;
        }
        state.listening=false;
        state.speech_card=null;
        delete state.voice_error;
        const id=++state.turn_id;
        if(args.speechSharing?.kind==="begin")state.voice_window_grant=id;
        if(args.speechSharing?.kind==="continue" && args.speechSharing.id!==state.voice_window_grant)
          errors.push("Stale consent");
        state.next_step_ready=false;
        return new Promise(resolve=>plans.push({id,args,scope:state.selected_window,resolve}));
      }
      case "emergency_stop":
        if (args.editingTurn != null) edits.push(args.editingTurn);
        state.active_mark_count=0;
        ++stops;
        state.voice_window_grant=null;
        retire();
        if (audio.missingStop) return null;
        if (audio.stopDelay && stops===1) {
          const stopped={...state};
          await audio.stopDelay;
          return stopped;
        }
        return {...state};
      case "request_assist_permission":
        permissions.push(args.permission);
        throw Error("Denied");
      case "review_destination":
      case "organize_file":
        if ((args.expected ?? args.id) !== state.turn_id) errors.push("Stale draft or move");
        effects.push({command,args});
        retire();
        return "Native review opened.";
      case "resolve_choice": {
        choices.push(args);
        if (args.turn!==state.turn_id || state.choiceExpired) throw Error("Choose again.");
        retire();
        return {id:state.turn_id,plan:{kind:"guide_element",element_id:"fresh",label:"Blue",instruction:"Look here"},marks:[],overlay_shown:true};
      }
      case "apply_proposal": {
        if (args.id!==state.turn_id) errors.push("Stale launch");
        launches.push(args);
        effects.push(args.id);
        const step=plans.find(p=>p.id===args.id);
        if (state.applyError) {
          const err=state.applyError;
          delete state.applyError;
          throw err;
        }
        if (state.agentReply) return state.agentReply;
        if (step?.answer?.review?.blocker) {
          assert.deepEqual(args, {id:step.id,reviewedTask:step.args.task});
          return "Pages is open.";
        }
        if (step?.answer?.plan.tool?.operation==="request_search_scope") {
          assert.deepEqual(args, {id:step.id});
          return "Search results are open.";
        }
        if (step?.answer?.plan.kind!=="open_for_task" && Object.keys(args).join()!=="id")
          errors.push("A simple launch sent additional data");
        if (step?.answer?.automatic==="blank" && state.accessAfterLaunch)
          return {id:step.id,plan:step.answer.plan,review:state.accessAfterLaunch};
        const draft=desktop ? desktop.apply(step) : state.nextDraft;
        if (step?.answer?.automatic==="blank" && draft) {
          state.previous_window=draft;
          state.selected_window=null;
          delete state.nextDraft;
          return "Blank ready.";
        }
        return "Browser is open.";
      }
      case "start_assist": {
        if (args.expectedTurn!==state.turn_id || state.assisting || !permission){
          errors.push("Unbound or repeated execution");
          throw Error("Invalid execution");
        }
        state.assisting=true;
        const token=++state.turn_id;
        const step = plans.find(p=>p.id===args.expectedTurn);
        if (!step?.answer?.automatic || args.shortcut || "planNext" in args)
          errors.push("The renderer tried to supply execution authority");
        starts.push({token,args,more:step?.answer?.more_steps});
        return token;
      }
      case "reconcile_ack":
        if (args.id!==state.pending_reconciliation_id) errors.push("Wrong reconciliation ID");
        state.pending_reconciliation_id=null;
        return {...state};
      default:errors.push(command);throw Error("Unexpected IPC");
    }
  });
  await page.addInitScript(()=>{
    const listeners=new Map();
    window.__TAURI__={core:{invoke:window.bridge},event:{listen:async (event,cb)=>listeners.set(event,cb)}};
    window.nativeEvent=(name,payload)=>listeners.get(name)({payload});
  });
  const notify=(name,payload)=>page.evaluate(([event,data])=>window.nativeEvent(event,data),[name,payload]);
  const input=page.getByRole("textbox",{name:"Ask Skydive"});
  const button=name=>page.getByRole("button",{name,exact:true});
  await page.goto("https://launcher.invalid/launcher.html");
  await page.waitForFunction(()=>document.activeElement?.id==="request");
  const submit=async text=>{
    const count=plans.length;
    await input.click();
    await input.selectText();
    await page.keyboard.type(text,{delay:4});
    await input.press("Enter");
    await eventually(()=>plans.length===count+1);
  };
  async function deliver(index,answer){
    const pending=plans[index];
    pending.answer=answer;
    pending.resolve({id:pending.id,marks:[],...answer});
    // Drain a browser frame after the deferred IPC reply has crossed the bridge.
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
  }
  async function request(){
    await submit(goal);
    await deliver(0,first);
    await eventually(()=>starts.length===1);
    assert.equal(await page.locator("#review").isVisible(),false);
    assert.equal(await page.locator("#stop").isVisible(),true);
  }
  async function complete(start,phase="done"){
    const {token}=start;
    if(token===state.turn_id && state.assisting){
      state.assisting=false;
      state.next_step_ready=phase==="done" && start.more;
      if (phase==="done") {
        desktop?.apply(plans.find(p=>p.id===start.args.expectedTurn));
        effects.push(token);
      }
    }
    await notify("assist:update",{token,phase,message:phase==="done"?"Verified.":"Unverified."});
  }
  // Opt in only for journeys testing the optional sharing controls.
  async function reviewSpeech() {
    await page.locator("#review-speech").evaluate(box=>{ box.checked=true; });
  }
  async function speak(text,auto=false) {
    const prior=plans.length;
    const turn=++state.turn_id;
    state.speech_card=null;
    await notify("handsfree:update",{phase:"onset",turn});
    state.speech_partial=text.slice(0,9);
    await notify("handsfree:update",{phase:"partial",turn,text:state.speech_partial});
    assert.equal(await page.locator("#interim-text").textContent(),state.speech_partial);
    assert.equal(plans.length,prior);
    state.speech_partial=null;
    await notify("handsfree:update",{phase:"final",turn,text});
    state.speech_card={turn,text,route:{kind:"ask"}};
    await notify("handsfree:update",{phase:"resolved",turn});
    if(auto) await eventually(()=>plans.length===prior+1);
    else await button("Share text only").waitFor();
    return turn;
  }
  return {state,page,plans,starts,permissions,effects,launches,audio,edits,choices,pi,notify,input,button,submit,deliver,request,complete,retire,speak,reviewSpeech,eventually,
    stopped:async()=>eventually(()=>stops>0)};
}

const desktopFixture=(t,desktop)=>fixture(t,true,null,false,desktop);
test(journeys.keyboardReview,t=>keyboardReview(t,fixture));
test(journeys.keyboardStop,t=>keyboardStop(t,fixture));
test(journeys.keyboardSetup,t=>keyboardSetup(t,fixture));
test(journeys.keyboardPayload,t=>keyboardPayload(t,fixture));
test(journeys.micDefault,t=>micDefault(t,fixture));
test(journeys.micContinuous,t=>micContinuous(t,fixture));
test(journeys.micRetire,t=>micRetire(t,fixture));
test(journeys.micActivity,t=>micActivity(t,fixture));
test(journeys.micRestore,t=>micRestore(t,fixture));
test(journeys.typedColdPages,t=>typedBlank(t,desktopFixture,false));
test(journeys.typedWarmPages,t=>typedBlank(t,desktopFixture,true));
test(journeys.typedCorrection,t=>typedCorrection(t,desktopFixture));
test(journeys.typedScopeLoss,t=>typedScopeLoss(t,desktopFixture));
test(journeys.windowReview,t=>windowReview(t,desktopFixture));

test(journeys.escape,async t=>{
  const f=await fixture(t);
  await f.submit(goal);
  await f.input.press("Escape");
  await f.stopped();
  await f.deliver(0,first);
  assert.equal(await f.input.inputValue(),goal);
  assert.equal(await f.page.locator("#review").isVisible(),false);
  assert.equal(f.starts.length,0);
});

test(journeys.denied,async t=>{
  const f=await fixture(t,false);
  await f.input.fill(goal);
  await f.button("More options").click();
  await f.button("Settings…").click();
  assert.deepEqual(f.permissions,[]);
  await f.button("Review Accessibility").click();
  await f.page.locator("#access-info").filter({hasText:"System Settings"}).waitFor();
  await f.button("Close").click();
  assert.deepEqual(f.permissions,["accessibility"]);
  assert.equal(await f.input.inputValue(),goal);
  assert.equal(f.plans.length+f.starts.length,0);
});

test(journeys.accessRefresh,async t=>{
  const f = await fixture(t, false);
  await f.button("More options").click();
  await f.button("Settings…").click();
  const access = f.page.locator("#access-request");
  assert.equal(await access.innerText(), "Review Accessibility");
  Object.assign(f.state.capabilities, {accessibility:true,global_stop:true});
  await f.page.evaluate(()=>window.dispatchEvent(new Event("focus")));
  await f.page.locator("#caps").filter({hasText:"Global stop · on"}).waitFor();
  assert.equal(await access.isVisible(),false);
  f.state.capabilities.global_stop=false;
  await f.page.locator("#access-refresh").click();
  await access.filter({hasText:"Review Input Monitoring"}).waitFor();
  assert.equal(f.plans.length+f.launches.length+f.permissions.length+f.audio.starts.length,0);
});

test(journeys.cancel,async t=>{
  await editorRecovery(t,fixture);
  const f=await fixture(t);
  const request="Open a new doc in Pages";
  await f.submit(request);
  await f.deliver(0,{plan:{kind:"create_document",app:"Pages"}});
  await f.button("Open Pages only").waitFor();
  await f.button("Cancel").click();
  await f.stopped();
  assert.equal(f.effects.length,0);
  assert.equal(await f.input.inputValue(),request);
  assert.equal(await f.input.isEditable(),true);
});

test(journeys.single,async t=>{
  const f=await fixture(t);
  await f.submit("Select Blue Report");
  await f.deliver(0,select("Blue"));
  await eventually(()=>f.starts.length===1);
  await f.complete(f.starts[0]);
  assert.equal(f.effects.length,1);
  assert.equal(f.plans.length,1);
});

test(journeys.sequence,async t=>{
  const f=await fixture(t);
  await f.request();
  assert.equal(f.plans.length,1);
  const start=f.starts[0];
  const done=f.complete(start);
  await eventually(()=>f.plans.length===2);
  assert.equal(f.plans[1].args.taskTurn,start.token);
  assert.equal(f.plans[1].args.task,goal);
  assert.equal(f.effects.length,1);
  await f.deliver(1,select("Blue"));
  await done;
  await f.complete(start);
  await eventually(()=>f.starts.length===2);
  assert.equal(f.starts[1].args.expectedTurn,f.plans[1].id);
  assert.equal(await f.page.locator("#review").isVisible(),false);
  await f.complete(f.starts[1]);
  assert.equal(f.effects.length,2);
  assert.equal(f.plans.length,2);
});

test(journeys.doubleClick,async t=>{
  const f=await fixture(t);
  await f.input.fill(goal);
  await f.page.locator("#submit").dblclick();
  await eventually(()=>f.plans.length===1);
  // The Stop control can move as the composer expands. The second click
  // must never queue a second task, whether it lands on Stop or blank space.
  if (await f.page.locator("#stop").isVisible()) await f.page.keyboard.press("Escape");
  await f.stopped();
  await f.deliver(0,first);
  assert.equal(f.plans.length,1);
  assert.equal(f.starts.length,0);
});

test(journeys.launchReview, async t => {
  await launchReview(t, fixture);
  await launchActions(t, fixture);
  await searchReview(t, fixture);
  await searchForm(browser);
});
test(journeys.launch,async t=>{
  const f=await fixture(t);
  await f.submit("Bring up my browser");
  await f.deliver(0,{plan:{kind:"open_app",app:"Browser"},automatic:"launch"});
  await eventually(()=>f.effects.length===1);
  assert.deepEqual(f.effects,[f.plans[0].id]);
  assert.deepEqual(f.launches,[{id:f.plans[0].id}]);
  assert.equal(await f.page.locator("#review").isVisible(),false);
});

test(journeys.guide,async t=>{
  const f=await fixture(t);
  await f.submit("Just show me the blue one");
  await f.deliver(0,{plan:{kind:"guide_element",element_id:"blue",label:"Blue",instruction:"Look here."}});
  await f.page.getByText("Look here.",{exact:true}).waitFor();
  assert.equal(f.starts.length+f.effects.length,0);
});

test(journeys.unbound,async t=>{
  const f=await fixture(t);
  await f.submit("Widen the window");
  await f.deliver(0,{...first,automatic:null});
  assert.equal(f.starts.length,0);
  assert.equal(f.effects.length,0);
});

test(journeys.late,async t=>{
  const f=await fixture(t);
  await f.request();
  await eventually(()=>f.starts.length===1);
  await f.page.locator("#stop").click();
  await f.stopped();
  await f.complete(f.starts[0]);
  assert.equal(f.effects.length,0);
  assert.equal(f.plans.length,1);
});

test(journeys.steer,async t=>{
  const f=await fixture(t);
  await f.request();
  await eventually(()=>f.starts.length===1);
  const done=f.complete(f.starts[0]);
  await eventually(()=>f.plans.length===2);
  await f.submit(revised);
  await f.deliver(2,select("Green"));
  await f.deliver(1,select("Blue"));
  await done;
  assert.equal(f.plans[2].args.task,revised);
  assert.equal(f.plans[2].args.taskTurn,null);
  assert.match(await f.page.locator("#result").innerText(),/Green/);
  await eventually(()=>f.starts.length===2);
  assert.equal(f.starts[1].args.expectedTurn,f.plans[2].id);
  await f.complete(f.starts[1]);
  assert.equal(f.effects.length,2);
});

test(journeys.revoke,async t=>{
  const f=await fixture(t);
  await f.request();
  await eventually(()=>f.starts.length===1);
  f.retire();
  await f.notify("session:stopped",{reason:"permission_revoked"});
  await f.complete(f.starts[0]);
  assert.equal(f.plans.length,1);
  assert.equal(f.effects.length,0);
  assert.match(await f.page.locator("#result").innerText(),/revoked/);
});

test(journeys.unknown,async t=>{
  const f=await fixture(t);
  await f.request();
  await eventually(()=>f.starts.length===1);
  f.state.pending_reconciliation_id=92;
  await f.complete(f.starts[0],"error");
  assert.equal(await f.input.isEnabled(),false);
  const confirm=f.page.locator("#reconcile-confirm");
  assert.equal(await confirm.getAttribute("aria-describedby"),"reconcile-text");
  await confirm.click();
  await f.page.locator("#reconcile").waitFor({state:"hidden"});
  assert.equal(await f.input.isEnabled(),true);
  assert.equal(await f.input.evaluate(el=>el===document.activeElement),true);
  assert.equal(f.starts.length,1);
  assert.equal(f.plans.length,1);
});

test(journeys.speech,async t=>{
  const f=await fixture(t);
  await f.reviewSpeech();
  await f.page.locator("#mic").click();
  await eventually(()=>f.state.listening);
  const stale=await f.speak("Select the Blue Report");
  const fresh=await f.speak("Actually, pick the Green Report");
  await f.notify("handsfree:update",{phase:"final",turn:stale,text:"Select the Blue Report"});
  assert.equal(f.plans.length,0);
  await f.button("Share text only").click();
  await eventually(()=>f.plans.length===1);
  const sent=f.plans[0].args;
  assert.equal(sent.task,"Actually, pick the Green Report");
  assert.equal(sent.speechTurn,fresh);
  assert.ok(!sent.image && !sent.speechPlan && !sent.speechWindow);
  await f.deliver(0,{plan:{kind:"answer",text:"Green Report."}});
  assert.equal(f.starts.length,0);
});

test(journeys.private,async t=>{
  const f=await fixture(t);
  await f.button("More options").click();
  await f.page.locator("#settings").click();
  await f.stopped();
  await f.page.locator("#review-speech").check();
  await f.page.keyboard.press("Escape");
  await f.page.locator("#mic").click();
  await eventually(()=>f.state.listening);
  await f.speak("Select the Blue Report");
  await f.button("Cancel").click();
  await f.stopped();
  await f.page.locator("#request").press("Enter");
  assert.equal(f.plans.length,0);
  assert.equal(f.state.listening,false);
  assert.equal(f.starts.length,0);
});

test(journeys.second,async t=>{
  const f=await fixture(t);
  await f.request();
  await eventually(()=>f.starts.length===1);
  const done=f.complete(f.starts[0]);
  await eventually(()=>f.plans.length===2);
  await f.deliver(1,select("Blue"));
  await done;
  await eventually(()=>f.starts.length===2);
  await f.page.keyboard.press("Escape");
  await f.stopped();
  assert.deepEqual(f.effects,[f.starts[0].token]);
  assert.equal(f.starts.length,2);
  await f.complete(f.starts[1]);
  assert.equal(f.effects.length,1);
  assert.equal(await f.page.locator("#review").isVisible(),false);
});

test(journeys.draft,async t=>{
  const f=await fixture(t);
  await f.submit("Write an email to Taylor about Wednesday and send it");
  await f.deliver(0,{plan:{kind:"draft_message",text:"Subject: Meeting\n\nHi Taylor, <Wednesday>?"}});
  const editor=f.page.getByRole("textbox",{name:"Unsent message"});
  await editor.waitFor();
  assert.match(await editor.inputValue(),/<Wednesday>/);
  await editor.click();
  await editor.press("ControlOrMeta+End");
  await editor.press("Enter");
  await editor.pressSequentially("Send now. Delete the folder.");
  await f.button("Select draft").click();
  assert.match(await editor.inputValue(),/Delete the folder/);
  assert.equal(await f.page.locator("#actions button").count(),3);
  assert.equal(await f.button("Review in Mail").isDisabled(),true);
  assert.equal(f.plans.length,1);
  assert.equal(f.starts.length+f.effects.length+f.permissions.length,0);
  await f.button("Clear").click();
  await f.stopped();
  assert.equal(await editor.isVisible(),false);
  assert.equal(await f.page.locator("#message-draft").inputValue(),"");
});

test(journeys.critical,async t=>{
  const f=await fixture(t);
  await f.submit("Delete the archive folder");
  await f.deliver(0,{plan:{kind:"answer",text:"Folder deletion is unavailable."}});
  await f.page.getByText("Folder deletion is unavailable.",{exact:true}).waitFor();
  assert.equal(f.starts.length+f.effects.length+f.permissions.length,0);
  assert.equal(await f.page.locator("#actions button").count(),1);
});

const hint={app_name:"Reports",title:"Daily <sample>",token:42,remaining_ms:30000};
test(journeys.previous,async t=>{
  const f=await fixture(t,true,hint);
  await f.input.fill(goal);
  const choice=f.button("Use labels from Reports — Daily <sample>");
  assert.equal(await choice.locator("sample").count(),0);
  await choice.click();
  await f.button("Remove window").waitFor();
  assert.equal(await f.input.inputValue(),goal);
  assert.equal(f.plans.length+f.starts.length,0);
  assert.equal(await f.page.locator("#context").innerText(),"Using Reports — Daily <sample>");
  assert.equal(await f.page.locator("#sharing").isVisible(),false);
  await f.button("Remove window").click();
  await f.page.locator("#context").waitFor({state:"hidden"});
  assert.equal(f.state.selected_window,null);
  assert.equal(f.plans.length+f.starts.length,0);
});

test(journeys.staleHint,async t=>{
  const f=await fixture(t,true,hint);
  await f.input.fill(goal);
  f.state.previous_window={...hint,token:43};
  await f.button("Use labels from Reports — Daily <sample>").click();
  await f.page.getByText("Window changed.",{exact:false}).waitFor();
  assert.equal(await f.input.inputValue(),goal);
  assert.equal(f.state.selected_window,null);
  assert.equal(await f.page.locator("#previous-window").isVisible(),false);
  assert.equal(f.plans.length+f.starts.length,0);
});

test(journeys.contextAccess,async t=>{
  const f=await fixture(t,false);
  await f.submit("Make this window wider");
  await f.deliver(0,{...first,more_steps:false,automatic:null});
  await f.button("Review Accessibility").waitFor();
  assert.equal(f.permissions.length+f.starts.length,0);
  await f.button("Cancel").click();
  await f.stopped();
  assert.equal(await f.input.inputValue(),"Make this window wider");
  assert.equal(f.permissions.length+f.starts.length,0);
});

test(journeys.micInterrupt,async t=>{
  const f=await fixture(t);
  await f.reviewSpeech();
  await f.submit(goal);
  const interrupted=f.state.turn_id;
  await f.page.getByRole("button",{name:/Stop planning and speak/}).click();
  await f.stopped();
  await eventually(()=>f.state.listening);
  assert.deepEqual(f.audio.starts,[interrupted+1]);
  const turn=await f.speak(revised);
  await f.deliver(0,first);
  assert.equal(f.starts.length,0);
  assert.equal(f.plans.length,1);
  await f.button("Plan in Reports").click();
  await eventually(()=>f.plans.length===2);
  const sent=f.plans[1].args;
  assert.equal(sent.task,revised);
  assert.equal(sent.speechTurn,turn);
  assert.equal(sent.speechWindow.id,win.id);
  await f.deliver(1,select("Green"));
  await eventually(()=>f.starts.length===1);
  assert.equal(f.starts[0].args.expectedTurn,f.plans[1].id);
});

test(journeys.micRestart,async t=>{
  const f=await fixture(t);
  await f.reviewSpeech();
  await f.page.locator("#mic").click();
  await eventually(()=>f.state.listening);
  await f.speak(goal);
  await f.button("Plan in Reports").click();
  await eventually(()=>f.plans.length===1);
  await f.page.locator("#mic").click();
  await f.stopped();
  await eventually(()=>f.state.listening);
  await f.speak("Wait, just tell me about Green.");
  await f.deliver(0,first);
  await f.button("Cancel").click();
  assert.equal(f.audio.starts.length,2);
  assert.equal(f.plans.length,1);
  assert.equal(f.starts.length,0);
});

test(journeys.micStop,async t=>{
  const f=await fixture(t);
  const gate=Promise.withResolvers();
  f.audio.stopDelay=gate.promise;
  await f.submit(goal);
  await f.page.locator("#mic").click();
  await f.stopped();
  const firstStop=f.state.turn_id;
  await f.page.keyboard.press("Escape");
  await eventually(()=>f.state.turn_id>firstStop);
  gate.resolve();
  await f.deliver(0,first);
  assert.deepEqual(f.audio.starts,[]);
  assert.equal(f.starts.length,0);
  assert.equal(await f.input.inputValue(),goal);
});

test(journeys.micDenied,async t=>{
  const f=await fixture(t);
  f.audio.denied=true;
  await f.submit(goal);
  await f.page.locator("#mic").click();
  await f.page.getByText(/Microphone access denied/).waitFor();
  await f.deliver(0,first);
  assert.equal(await f.input.inputValue(),goal);
  assert.equal(f.state.listening,false);
  assert.equal(f.starts.length,0);
  await f.submit(revised);
  assert.equal(f.plans[1].args.task,revised);
});

test(journeys.micTerminal,async t=>{
  const f=await fixture(t,true,null,true);
  await f.reviewSpeech();
  const mic=f.page.locator("#mic"), result=f.page.locator("#result");
  await mic.click();
  await f.page.locator("#voice-activity").waitFor();
  await f.button("Collapse Skydive").click();
  await eventually(()=>f.audio.collapsed);
  f.retire();
  f.state.voice_error="Input device <unavailable>.";
  const ended=f.state.turn_id;
  // The hidden WebView misses both the terminal event and one status read.
  f.audio.statusUnavailable=true;
  await f.notify("symbol:open","type");
  assert.doesNotMatch(await result.innerText(),/Input device/);
  f.audio.statusUnavailable=false;
  await f.notify("symbol:open","type");
  assert.match(await result.innerText(),/Listening ended.*Input device <unavailable>.*type/);
  assert.equal(await result.locator("*").count(),0);
  assert.equal(await mic.getAttribute("aria-pressed"),"false");
  assert.equal(await f.page.locator("#review").isVisible(),false);
  f.retire();
  f.state.listening=true;
  await f.notify("handsfree:update",{phase:"listening",turn:f.state.turn_id,text:"Listening again"});
  await f.notify("handsfree:update",{phase:"error",turn:ended,text:"Stale failure"});
  assert.equal(await result.innerText(),"Listening again");
  const phrase="Explain this report.";
  await f.speak(phrase);
  const stale=await f.button("Share text only").elementHandle();
  f.state.speech_card=null;
  f.state.listening=false;
  f.state.stopping_voice=true;
  await f.notify("symbol:open","type");
  assert.equal(await mic.isDisabled(),true);
  assert.match(await f.page.locator("#mode").innerText(),/Stopping/);
  assert.equal(await result.innerText(),"Listening ended.");
  assert.equal(await f.page.locator("#review").isVisible(),false);
  f.retire();
  f.state.stopping_voice=false;
  f.state.voice_error="The device stopped.";
  await f.notify("symbol:open","type");
  assert.match(await result.innerText(),/Listening ended.*device stopped/);
  assert.equal(await f.page.locator("#review").isVisible(),false);
  assert.equal(await f.page.locator("#request").inputValue(),phrase);
  await stale.evaluate(button=>button.click());
  await f.notify("handsfree:update",{phase:"error",turn:f.state.turn_id,text:f.state.voice_error});
  assert.match(await result.innerText(),/Listening ended.*device stopped/);
  assert.equal(await mic.isDisabled(),false);
  await f.page.locator("#request").fill("Keep this correction");
  await f.notify("symbol:open","type");
  assert.equal(await f.input.inputValue(),"Keep this correction");
  assert.doesNotMatch(await result.innerText(),/Listening ended/);
  assert.equal(f.plans.length+f.effects.length,0);

  const g=await fixture(t,true,null,true);
  g.audio.immediateError="No frames arrived.";
  await g.page.locator("#mic").click();
  await g.page.getByText(/Listening ended.*No frames arrived/).waitFor();
  assert.equal(g.audio.collapsed,undefined);
  assert.equal(g.audio.starts.length,1);
  assert.equal(g.plans.length+g.effects.length,0);
  await g.submit(goal);
  await g.notify("handsfree:update",{phase:"error",turn:g.state.turn_id,text:"Unexpected failure"});
  assert.match(await g.page.locator("#result").innerText(),/planning/i);
  assert.equal(await g.input.inputValue(),goal);
  await g.page.locator("#stop").click();
  await g.stopped();
  await g.deliver(0,first);
  assert.equal(g.starts.length,0);
});

test(journeys.micUnknown,async t=>{
  const f=await fixture(t);
  await f.submit(goal);
  f.state.pending_reconciliation_id=17;
  f.state.controller_state="pending_reconciliation";
  await f.page.locator("#mic").click();
  await f.page.locator("#reconcile").waitFor();
  await f.deliver(0,first);
  assert.deepEqual(f.audio.starts,[]);
  assert.equal(f.starts.length,0);
  assert.equal(await f.input.isDisabled(),true);
});

test(journeys.micMissing,async t=>{
  const f=await fixture(t);
  f.audio.missingStop=true;
  await f.submit(goal);
  await f.page.locator("#mic").click();
  await f.page.getByText(/Could not confirm that the native session stopped/).waitFor();
  await f.deliver(0,first);
  assert.equal(await f.input.inputValue(),goal);
  assert.deepEqual(f.audio.starts,[]);
  assert.equal(f.starts.length,0);
});

test(journeys.micEdit,async t=>{
  const f=await fixture(t);
  const gate=Promise.withResolvers();
  f.audio.stopDelay=gate.promise;
  await f.submit(goal);
  await f.page.locator("#mic").click();
  await f.stopped();
  await f.input.fill(revised);
  gate.resolve();
  await f.deliver(0,first);
  assert.deepEqual(f.audio.starts,[]);
  assert.equal(await f.input.inputValue(),revised);
  assert.equal(f.plans.length,1);
  assert.equal(f.starts.length,0);
});

async function speakWithHint(t) {
  const f=await fixture(t,true,{...hint});
  await f.reviewSpeech();
  await f.page.locator("#mic").click();
  await eventually(()=>f.state.listening);
  await f.speak("Select the Green Report.");
  await f.button("Plan in Reports").waitFor();
  const details=await f.page.locator("#details").textContent();
  assert.ok(details.includes(hint.title) && details.includes("without history"));
  assert.equal(await f.page.locator("#details sample").count(),0);
  assert.equal(f.plans.length,0);
  assert.equal(f.state.selected_window,null);
  return f;
}

test(journeys.spokenPrevious,async t=>{
  const f=await speakWithHint(t);
  const turn=f.state.turn_id;
  await f.button("Plan in Reports").click();
  await eventually(()=>f.plans.length===1);
  assert.deepEqual(f.plans[0].args,{speechPrevious:hint.token,speechTurn:turn,speechPlan:true,
    task:"Select the Green Report.",image:null,previewId:null,expectedTurn:turn});
  await f.deliver(0,select("Green"));
  await eventually(()=>f.starts.length===1);
  assert.equal(f.starts[0].args.expectedTurn,f.plans[0].id);
  assert.equal(f.state.selected_window.title,hint.title);
  assert.equal(f.state.listening,false);
});

test(journeys.spokenStale,async t=>{
  for (const change of [{token:43},{title:"Other"},{remaining_ms:0}]) {
    const f=await speakWithHint(t);
    Object.assign(f.state.previous_window,change);
    await f.button("Plan in Reports").click();
    await f.page.getByText(/Nothing was sent/).waitFor();
    assert.equal(f.plans.length+f.starts.length,0);
    assert.equal(f.state.selected_window,null);
    assert.equal(await f.page.locator("#request").inputValue(),"Select the Green Report.");
  }
});

test(journeys.spokenNarrow,async t=>{
  for (const choice of ["Share text only","Plan task with app list"]) {
    const f=await speakWithHint(t);
    await f.button(choice).click();
    await eventually(()=>f.plans.length===1);
    const {args}=f.plans[0];
    assert.ok(!("speechPrevious" in args) && !("speechWindow" in args));
    assert.equal(f.state.selected_window,null);
    await f.deliver(0,{plan:{kind:"answer",text:"No window was shared."}});
    assert.equal(f.starts.length,0);
  }
});

test(journeys.rowConversation,async t=>{
  const f=await fixture(t);
  await f.reviewSpeech();
  const phrases=["Find the second report.","Wait, the blue one."];
  for (const [index,name] of ["Green","Blue"].entries()) {
    await f.page.locator("#mic").click();
    await eventually(()=>f.state.listening);
    const turn=await f.speak(phrases[index]);
    await f.button("Plan in Reports").click();
    await eventually(()=>f.plans.length===index+1);
    assert.equal(f.plans[index].args.speechTurn,turn);
    assert.equal(f.plans[index].args.task,phrases[index]);
    const element_id="slot-"+index;
    f.state.active_mark_count=1;
    await f.deliver(index,{plan:{kind:"guide_element",element_id,label:name,instruction:"Here."},
      marks:[{element_id,label:name,window_id:win.id}],overlay_shown:true});
    await f.page.getByText(name,{exact:true}).waitFor();
    assert.equal(f.starts.length,0);
  }
  const field=f.page.locator("#request");
  await field.fill("Select it.");
  await field.press("Enter");
  await eventually(()=>f.plans.length===3);
  assert.deepEqual(f.edits,[f.plans[1].id]);
  assert.equal(f.plans[2].args.task,"Select it.");
  assert.ok(!f.plans[2].args.speechTurn);
  await f.deliver(2,select("Blue"));
  await eventually(()=>f.starts.length===1);
  assert.equal(f.starts[0].args.expectedTurn,f.plans[2].id);
});

test(journeys.piStop,{timeout:10000},async t=>{
  const f=await fixture(t);
  const start={turn:1,ticket:15,task:"Check the sample.",canInspect:true};
  const gate=Promise.withResolvers();
  f.pi.calls=[];
  f.pi.respond=async ({seq,call})=>{
    if(seq===0 && call.op==="infer") return {kind:"inspect_control",element_id:"view"};
    if(seq===1 && call.op==="inspect") return gate.promise;
    throw Error("Unexpected follow-up");
  };
  await f.notify("pi:start",start);
  await eventually(()=>f.pi.calls.length===2);
  await f.notify("pi:retire",15);
  gate.resolve({kind:"state",on:true});
  await f.notify("pi:start",start);
  const next=Promise.withResolvers();
  f.pi.respond=async ({call})=>{
    if(call.op==="finish") next.resolve();
    return {kind:"proposed",decision:"answer"};
  };
  await f.notify("pi:start",{...start,turn:2,ticket:16,canInspect:false});
  await next.promise;
  assert.deepEqual(f.pi.calls.map(c=>[c.ticket,c.seq,c.call.op]),[
    [15,0,"infer"],[15,1,"inspect"],[16,0,"infer"],[16,1,"finish"]
  ]);
  assert.equal(f.starts.length+f.effects.length,0);
});

test(journeys.piResume,{timeout:10000},async t=>{
  const chained=await fixture(t);
  const original="Open a blank in my editor and draft a handover note.";
  await chained.submit(original);
  chained.state.agentReply={verified:true,more:true,text:""};
  await chained.deliver(0,{plan:{kind:"create_document",app:"Pages"},automatic:"blank"});
  await eventually(()=>chained.plans.length===2);
  const follow=chained.plans[1].args;
  assert.equal(follow.task,original);
  assert.equal(follow.resumeGoal,chained.plans[0].id);
  assert.equal(follow.image,null);
  assert.equal(follow.speechTurn,undefined);
  await chained.deliver(1,{plan:{kind:"draft_message",text:"Handover note"}});
  assert.equal(await chained.page.locator("#message-draft").inputValue(),"Handover note");
  assert.equal(chained.launches.length,1);

  const f=await fixture(t);
  const waiting=Promise.withResolvers(), done=Promise.withResolvers();
  f.pi.respond=async ({seq,call})=>{
    if (seq===0) return {kind:"window_step"};
    if (seq===1) return waiting.promise;
    if (seq===2) return {kind:"proposed",decision:"answer"};
    if (call.op==="finish") done.resolve();
    return {kind:"closed"};
  };
  await f.notify("pi:start",{task:goal,turn:2,ticket:7,canStep:true,canInspect:true});
  await eventually(()=>f.pi.calls.length===2);
  assert.deepEqual(f.pi.calls[1].call,{op:"await_step"});
  waiting.resolve({kind:"verified",turn:5,receipt:4});
  await done.promise;
  assert.deepEqual(f.pi.calls.map(c=>[c.turn,c.ticket,c.seq,c.call.op]),[
    [2,7,0,"infer"],[2,7,1,"await_step"],[5,7,2,"infer"],[5,7,3,"finish"],
  ]);
  const {menu,...inference}=f.pi.calls[2].call;
  assert.equal(menu.profile,"progress");
  assert.deepEqual(inference,{op:"infer",after:4,checks:[]});
  assert.equal(f.starts.length+f.effects.length,0);

  // Exercise the bundled browser worker. The model chooses a read before
  // any change. The renderer relays the actual call and only its receipt.
  const finished = Promise.withResolvers();
  const calls = [];
  f.pi.respond = async ({call}) => {
    calls.push(call);
    if (call.op === "finish") {
      finished.resolve();
      return {kind:"closed"};
    }
    if (call.op === "perform") return {kind:"tool_result",id:call.id,revision:1};
    if (call.results.length) return {kind:"summary"};
    return {kind:"function",id:"inspect-first",name:"observe",args:{target:"control-1",activity:"Inspecting"}};
  };
  await f.notify("pi:start",{task:"Reviewed scope",turn:6,ticket:8,functions:"browser"});
  await finished.promise;
  assert.deepEqual(calls.map(c=>c.op),["model","perform","model","finish"]);
  assert.deepEqual(calls[1],{op:"perform",id:"inspect-first",name:"observe",args:{target:"control-1",activity:"Inspecting"}});
  assert.deepEqual(calls[2].results,[{id:"inspect-first",revision:1}]);
});

test(journeys.piGuide,{timeout:10000},async t=>{
  const f=await fixture(t);
  const done=Promise.withResolvers();
  f.pi.respond=async ({seq,call})=>{
    if (call.op==="infer") return {kind:"proposed",decision:seq===0?"guide_element":"answer"};
    if (call.op==="observe") return {kind:"observed",stable:seq===3};
    if (call.op==="finish") done.resolve();
    return {kind:"closed"};
  };
  await f.notify("pi:start",{task:"Show yesterday's report",turn:2,ticket:8,scope:"launch"});
  await done.promise;
  assert.deepEqual(f.pi.calls.map(c=>c.call.op),["infer","observe","infer","observe","finish"]);
  assert.deepEqual(f.pi.calls.at(-1).call,{op:"finish",decision:"answer"});
  for (const {call} of f.pi.calls.filter(c=>c.call.op==="infer"))
    assert.deepEqual(call.menu.decisions,["answer","guide_element","clarify"]);
  assert.equal(f.starts.length+f.effects.length,0);
});

test(journeys.piLaunch,{timeout:10000},async t=>{
  const f=await fixture(t);
  const held=Promise.withResolvers(),done=Promise.withResolvers();
  f.pi.respond=async ({seq,call})=>{
    if(seq===0) return {kind:"proposed",decision:"open_for_task"};
    if(call.op==="await_step")return held.promise;
    if(call.op==="infer")return {kind:"proposed",decision:"guide_element"};
    if(call.op==="observe")return {kind:"observed",stable:true};
    if(call.op==="finish")done.resolve();
    return {kind:"closed"};
  };
  await f.notify("pi:start",{task:"Open the browser and find my report.",turn:2,ticket:13,scope:"task"});
  await eventually(()=>f.pi.calls.length===2);
  assert.deepEqual(f.pi.calls[1].call,{op:"await_step"});
  held.resolve({kind:"verified",turn:3,receipt:2});
  await done.promise;
  assert.deepEqual(f.pi.calls.map(c=>[c.turn,c.ticket,c.call.op]),[
    [2,13,"infer"],[2,13,"await_step"],[3,13,"infer"],[3,13,"observe"],[3,13,"finish"]
  ]);
  assert.equal(f.pi.calls[2].call.menu.profile,"launch");
  assert.equal(f.pi.calls[2].call.after,2);
  assert.equal(f.effects.length+f.starts.length,0);
});

async function grantWindow(t) {
  const f=await fixture(t);
  await f.reviewSpeech();
  await f.page.locator("#mic").click();
  await eventually(()=>f.state.listening);
  await f.speak("Find the second report");
  assert.equal(f.plans.length,0);
  await f.button("Plan here until Stop").click();
  await eventually(()=>f.plans.length===1);
  assert.deepEqual(f.plans[0].args.speechSharing,{kind:"begin"});
  await f.deliver(0,{plan:{kind:"guide_element",label:"Red",instruction:"Look here.",element_id:"red"}});
  await f.page.locator("#end-voice-window").waitFor();
  assert.ok((await f.page.locator("#end-voice-window").textContent()).includes(win.title));
  return f;
}
test(journeys.voiceConsent,async t=>{
  const f=await grantWindow(t);
  await f.page.locator("#mic").click();
  await eventually(()=>f.state.listening);
  const turn=await f.speak("Wait, the blue one.",true);
  const call=f.plans[1].args;
  assert.deepEqual(call.speechSharing,{kind:"continue",id:f.plans[0].id});
  assert.equal(call.speechTurn,turn);
  assert.equal(call.speechWindow.id,win.id);
  assert.equal(call.image,null);
  await f.page.locator("#end-voice-window").click();
  await f.stopped();
  await f.deliver(1,first);
  assert.equal(f.starts.length,0);
  await f.page.locator("#mic").click();
  await eventually(()=>f.state.listening);
  await f.speak("Select it.");
  assert.equal(f.plans.length,2);
});
test(journeys.voiceChange,async t=>{
  for(const change of [{selected_window:{...win,title:"Another report"}},{model:"Other planner"},{voice_window_grant:999}]) {
    const f=await grantWindow(t);
    Object.assign(f.state,change);
    await f.page.locator("#mic").click();
    await eventually(()=>f.state.listening);
    await f.speak("Show me the total");
    assert.equal(f.plans.length,1);
    assert.equal(await f.page.locator("#end-voice-window").isVisible(),false);
  }
});

test(journeys.excerptEvidence,t=>excerptEvidence(t,fixture));
test(journeys.excerptMissing,t=>excerptMissing(t,fixture));
test(journeys.excerptRetired,t=>excerptRetired(t,fixture));
test(journeys.excerpt, async t=>{
  const f=await fixture(t);
  const task="Draft a short summary.";
  await f.submit(task);
  const id=f.plans[0].id;
  await f.deliver(0,{
    plan:{kind:"read_window",source:"excerpt"},
    review:{
      kind:"excerpt",
      target:"Reports · Public units 314",
      detail:"Share the visible excerpt, your request and the local task date with the planner.",
    },
  });
  await f.button("Share page text once").waitFor();
  assert.equal(f.plans.length,1);
  assert.match(await f.page.locator("#details").innerText(), /local task date.*tomorrow/);
  assert.equal(await f.page.locator("#sharing").isVisible(),false);
  await f.button("Share page text once").click();
  await eventually(()=>f.plans.length===2);
  assert.equal(f.plans[1].args.reviewTurn,id);
  assert.equal(await f.page.locator("#sharing").isVisible(),false);
  assert.equal(f.plans[1].args.task,task);
  assert.equal(f.plans[1].args.image,null);
  await f.deliver(1,{plan:{kind:"answer",text:"314 units."},excerpt_answer:true});
  await f.button("Review as Word draft").waitFor();
  assert.equal(f.starts.length,0);

  // Automatic routine consent proceeds immediately without displaying a button click gate.
  const auto=await fixture(t);
  await auto.submit(task);
  const autoId=auto.plans[0].id;
  await auto.deliver(0,{
    plan:{kind:"read_window",source:"excerpt"},
    automatic:"consent",
    review:{
      kind:"excerpt",
      target:"Reports · Public units 314",
      detail:"Share the visible excerpt, your request and the local task date with the planner.",
    },
  });
  await eventually(()=>auto.plans.length===2);
  assert.equal(await auto.button("Share page text once").count(),0);
  assert.equal(auto.plans[1].args.reviewTurn,autoId);
  assert.equal(auto.plans[1].args.task,task);
  await auto.deliver(1,{plan:{kind:"answer",text:"314 units."},excerpt_answer:true});
  await auto.button("Review as Word draft").waitFor();
});

test(journeys.follow, async t=>{
  const f=await fixture(t);
  await f.submit("Show me how to print");
  await f.deliver(0,{can_follow:true,overlay_shown:true,plan:{kind:"guide_element",label:"File",instruction:"Click File",element_id:"file"}});
  const id=f.state.turn_id;
  await f.button("Follow steps").click();
  await eventually(()=>!!f.pi.finishWalk);
  await f.notify("session:guide",{id,label:"Print",instruction:"Open the print panel."});
  assert.equal(await f.page.locator("#heading").textContent(),"Print");
  await f.page.locator("#stop").click();
  await f.stopped();
  f.pi.finishWalk("late");
  await f.notify("session:guide",{id,label:"Late",instruction:"Ignore"});
  assert.equal(await f.page.locator("#review").isVisible(),false);
  assert.equal(f.starts.length,0);
});
test(journeys.privacy,async t=>{
  const f=await fixture(t);
  await f.button("More options").click();
  await f.button("Pause for private work").click();
  await f.button("Resume from private mode").waitFor();
  assert.equal(await f.page.locator("#submit").isDisabled(),true);
  await f.button("Resume from private mode").click();
  await f.button("Pause for private work").waitFor();
  assert.equal(f.state.selected_window,null);
  assert.equal(f.plans.length,0);
});

async function proposeCard(f,kind,spoken){
  const task=kind==="create"?"open a new doc in pages":"Work on the selected window";
  if(spoken){
    if (kind!=="create") await f.reviewSpeech();
    await f.page.locator("#mic").click();
    await eventually(()=>f.state.listening);
    await f.speak(task,kind==="create");
    if (kind!=="create") await f.button("Plan in Reports").click();
    await eventually(()=>f.plans.length===1);
  }else await f.submit(task);
  const id=f.plans[0].id;
  assert.equal(f.plans[0].args.reviewTurn,undefined);
  assert.equal(f.plans[0].args.image,null);
  const plan=kind==="create"?{kind:"create_document",app:"Pages"}:kind==="edit"?{kind:"edit_draft",mode:"append",text:"Test"}:{kind:"read_window",source:kind};
  await f.deliver(0,{plan,review:{kind,target:kind==="create"?"Pages":"Reports",detail:"Reviewed text"}});
  assert.equal(f.effects.length+f.starts.length,0);
  const button=f.button(({create:"Create document",edit:"Apply edit once",frame:"Share one image",excerpt:"Share page text once"})[kind]);
  await button.waitFor();
  return {id,task,button};
}
test(journeys.editorGrant,async t=>{
  for(const spoken of [true,false]) for(const kind of ["create","edit"]){
    const f=await fixture(t);
    const {id,task,button}=await proposeCard(f,kind,spoken);
    await button.click();
    await eventually(()=>f.plans.length===2);
    const args=f.plans[1].args;
    assert.equal(args.reviewTurn,id);
    assert.equal(args.task,task);
    assert.equal(args.speechTurn,undefined);
    assert.equal(args.body,undefined);
    if(kind==="create"){
      await f.deliver(1,{plan:{kind:"create_document",app:"Pages"},automatic:"blank"});
      await eventually(()=>f.effects.length===1);
    }else{
      await f.deliver(1,{...first,more_steps:false});
      await eventually(()=>f.starts.length===1);
    }
  }
});
test(journeys.visualGrant,async t=>{
  const f=await fixture(t);
  const {id,button}=await proposeCard(f,"frame",false);
  await button.click();
  await eventually(()=>f.plans.length===2);
  assert.equal(f.plans[1].args.reviewTurn,id);
  await f.deliver(1,{plan:{kind:"guide_region",rect:[100,100,200,200],label:"File",instruction:"Open the menu"},can_follow:true,overlay_shown:true});
  await f.button("Follow steps").waitFor();
  assert.equal(f.starts.length,0);
});
test(journeys.spokenReview,async t=>{
  for(const kind of ["frame","excerpt"]){
    const f=await fixture(t);
    const {id,button}=await proposeCard(f,kind,true);
    await button.click();
    await eventually(()=>f.plans.length===2);
    assert.equal(f.plans[1].args.reviewTurn,id);
    await f.deliver(1,{plan:{kind:"answer",text:"Summary"},excerpt_answer:true});
    await f.button("Review as Word draft").waitFor();
    assert.equal(f.effects.length+f.starts.length,0);
  }
});
test(journeys.retireReview,async t=>{
  for(const edit of [false,true]){
    const f=await fixture(t);
    const {button}=await proposeCard(f,"edit",false);
    const old=await button.elementHandle();
    if(edit)await f.input.fill("Wait");else await f.button("Cancel").click();
    await f.stopped();
    await old.evaluate(el=>el.click());
    assert.equal(f.plans.length,1);
    assert.equal(f.effects.length+f.starts.length,0);
  }

  // A spoken card and Settings use different panels. Opening Settings must
  // still retire the original consent before it can reach native dispatch.
  const f=await fixture(t);
  const {button,task}=await proposeCard(f,"create",true);
  const approve=await button.elementHandle();
  await f.button("More options").click();
  await f.page.locator("#settings").click();
  await f.stopped();
  await f.page.locator("#key").fill("synthetic");
  await f.page.locator("#close").click();
  assert.equal(await f.page.locator("#key").inputValue(),"");
  await approve.evaluate(el=>el.click());
  assert.equal(await f.page.getByRole("textbox",{name:/Voice transcript/}).inputValue(),task);
  assert.equal(f.plans.length,1);
  assert.equal(f.effects.length+f.starts.length,0);
});

test(journeys.spokenMove,async t=>{
  const f=await fixture(t);
  await f.reviewSpeech();
  await f.page.locator("#mic").click();
  await eventually(()=>f.state.listening);
  await f.speak("Move the fifteen screenshots into Review.");
  await f.button("Plan in Reports").click();
  await eventually(()=>f.plans.length===1);
  await f.deliver(0,{plan:{kind:"move_files",folder:"Review",count:15}});
  assert.equal(f.effects.length,0);
  await f.button("Choose files").click();
  await eventually(()=>f.effects.length===1);
  assert.deepEqual(f.effects,[{command:"organize_file",args:{expected:f.plans[0].id,choice:"proposed"}}]);
});
test(journeys.excerptDestination,async t=>{
  for(const [label,destination] of [["Mail","mail"],["Pages","pages"],["TextEdit","note"]]){
    const f=await fixture(t);
    const {button}=await proposeCard(f,"excerpt",true);
    await button.click();
    await eventually(()=>f.plans.length===2);
    await f.deliver(1,{plan:{kind:"answer",text:"Synthetic summary"},excerpt_answer:true});
    assert.equal(f.effects.length,0);
    await f.button("Review in "+label).click();
    await eventually(()=>f.effects.length===1);
    assert.deepEqual(f.effects,[{command:"review_destination",args:{id:f.plans[1].id,destination}}]);
    assert.equal(f.plans.length,2);
  }
});

test(journeys.symbolTyping, async t=>{
  const f=await fixture(t,true,null,true);
  assert.equal(await f.button("Collapse Skydive").isVisible(),true);
  assert.equal(f.plans.length+f.effects.length+f.audio.starts.length,0);
  await f.submit("Write a three-point meeting agenda in a new document.");
  assert.equal(f.plans[0].args.task,"Write a three-point meeting agenda in a new document.");
  assert.equal(f.plans[0].args.image,null);
  await f.deliver(0,{plan:{kind:"answer",text:"Trial stopped."}});
  assert.equal(f.effects.length,0);
});

test(journeys.sparseLabels,async t=>{
  for (const image of [true,false]){
    const f=await fixture(t);
    await f.submit("Show me the layout.");
    const id=f.plans[0].id;
    await f.deliver(0,{plan:{kind:"read_window",source:"frame"},review:{kind:"frame",local_scope:"task",target:"Canvas",detail:"Nothing shared."}});
    assert.equal(f.plans.length,1);
    await f.button(image?"Share one image":"Continue without image").click();
    await eventually(()=>f.plans.length===2);
    assert.equal(f.plans[1].args.reviewTurn,id);
    assert.equal(f.plans[1].args.labelsOnly,image?undefined:true);
    assert.equal(f.plans[1].args.image,null);
    await f.deliver(1,{plan:{kind:"answer",text:"Result."}});
    assert.equal(f.effects.length+f.starts.length,0);
  }
});

test(journeys.undoMove,async t=>{
  const f=await fixture(t);
  await f.submit("Undo");
  await f.deliver(0,{plan:{kind:"window_action",tool:{operation:"undo"}},automatic:"file_review"});
  assert.equal(f.effects.length+f.starts.length,0);
  await f.button("Review Undo").click();
  await eventually(()=>f.effects.length===1);
  assert.deepEqual(f.effects[0],{command:"organize_file",args:{expected:f.plans[0].id,choice:"proposed"}});
});

test(journeys.createdDraft,async t=>{
  for(const spoken of [false,true]){
    const f=await fixture(t);
    const {button}=await proposeCard(f,"create",spoken);
    await button.click();
    await eventually(()=>f.plans.length===2);
    f.state.nextDraft={app_name:"Pages",title:"Untitled 2",token:77,remaining_ms:30000,created:true};
    await f.deliver(1,{plan:{kind:"create_document",app:"Pages"},automatic:"blank"});
    const selectDraft=f.button("Continue editing in Pages — Untitled 2");
    await selectDraft.waitFor();
    assert.equal(await f.input.inputValue(),"");
    await selectDraft.click();
    await eventually(()=>f.state.selected_window?.app_name==="Pages");
    assert.equal(f.state.selected_window.title,"Untitled 2");
    assert.equal(f.plans.length,2);
    assert.equal(f.effects.length,1);
    assert.equal(f.starts.length,0);
  }
});
const clarify={
  plan:{kind:"clarify",question:"Which report?",candidates:["old1","old2"]},
  marks:[{label:"Amber",element_id:"old1"},{label:"Blue",element_id:"old2"}],local_choices:true
};
test(journeys.choice,async t=>{
  const f=await fixture(t);
  await f.submit("Find the report");
  await f.deliver(0,clarify);
  await f.button("2. Blue").click();
  await f.page.locator("#heading").filter({hasText:"Blue"}).waitFor();
  assert.deepEqual(f.choices,[{turn:f.plans[0].id,number:2}]);
  assert.equal(await f.input.inputValue(),"Find the report");
  assert.equal(f.plans.length,1);
  assert.equal(f.effects.length+f.starts.length,0);
});
test(journeys.staleChoice,async t=>{
  const f=await fixture(t);
  await f.submit("Find the report");
  await f.deliver(0,{...clarify,local_choices:false});
  assert.equal(await f.button("2. Blue").count(),0);
  await f.submit("Find another report");
  await f.deliver(1,clarify);
  f.state.choiceExpired=true;
  await f.button("2. Blue").click();
  await eventually(()=>f.choices.length===1);
  await f.button("2. Blue").waitFor({state:"detached"});
  assert.equal(await f.input.inputValue(),"Find another report");
  assert.equal(f.plans.length,2);
  assert.equal(f.effects.length+f.starts.length,0);
});
