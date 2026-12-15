# RFC 0001 · Open Source Skydive

**Status** · Proposed product direction for macOS and Windows. The [README](../README.md) records what works today. The [roadmap](../ROADMAP.md) owns delivery gates.

**North star.** Speak while the computer works. Watch the intended target, change direction mid-task and take over without waiting for the model. Guidance is part of the same interaction. The current [M1 scenario](../ROADMAP.md) requires spoken correction and a verified reversible operation in another application. A successful tutorial, static image, application launch or service API call alone cannot pass it.

A person asks “Show me where to change the format.” A pencil circles a button. When they open the menu, the mark moves to the right item. “Actually, square. Can you finish?” hands over the remaining reversible operation. The assistant shows the result and offers Undo.

The first audience is people learning unfamiliar desktop software while trying to finish a real task. A second audience is experienced operators who want to offload routine actions without surrendering control. Both should be able to move from guidance to execution in the same conversation.

The [Mac Assist preview](local-assist.md) is an intermediate step. It can act on a selected window with a small command vocabulary. Open-ended conversation, application handoff and a zero-setup installation remain goals.

## 1. The first minute

| Moment | What the user sees | What the app does |
|---|---|---|
| Open | One signed app and one invitation, “Try it here.” | Run an included practice task immediately. No account, keys, model choice, shell commands or global permissions. |
| First success | A colored stroke around a control, a short instruction and the next step after a click. | Match the control to an actual object. Read state as the user works. Auto-dismiss the stroke. |
| First real task | “Choose a window.” They can type or hold a key to talk. | Ask for capture only for screen-aware help. Ask for the microphone only for speech. Keep the active capture scope visible. |
| First delegation | “Let me do this step.” | Request control permissions when required, explain the effect, and limit delegation to the current task and app. Show each step and keep Stop visible. |
| Next visit | A small menu-bar or tray control. One shortcut opens the assistant. | Start idle with no recording. Honor explicitly saved preferences. Show the actual per-app capabilities. |

For a general offline assistant with immediate first use, offer **one complete installer per supported platform and language pack** from the main Download button. Include the tested runtime, voice detector, speech model, planner weights and onboarding sample. Expect a multi-gigabyte package for the complete local build. A 4-billion-parameter model at four bits per parameter alone represents roughly 2 GB before overhead. Measure download size, peak memory and startup on each supported machine. Provide a smaller optional installer that downloads and verifies the same assets in the background while the practice task runs.

Keep optional cloud models, custom endpoints, diagnostic logs and model choice under Advanced. No silent upload or automatic paid fallback on weak hardware. If the planner cannot fit, preserve scoped local commands and guided practice, and explain the limitation before a user relies on general assistance.

## 2. Make the visual language useful

[OpenAI's announcement](https://openai.com/index/meet-skydive/) describes drawing and live text customization. [Freefall's renderer](https://github.com/walidboulanouar/freefall/blob/9bd78f8bbf79be04bea87b3d779798fecff16ac5/app/Sources/FreefallClient/UI/Overlay.swift#L114-L157) already draws circles, arrows, highlights, labels and text. Compete on whether the user can follow a real changing UI without losing their place.

| Situation | Response |
|---|---|
| One unambiguous control | One rough pencil oval, an arrow if needed and a short label near the control. Never intercept the click. |
| Two plausible controls | Label both 1 and 2. Accept “the second one,” a point or a click. |
| User is working correctly | Remove each mark as soon as its expected UI state appears. Let users complete several steps on their own. |
| The user takes another path | Recompute from the actual state. Skip completed steps. A dismissed menu invalidates its marks. |
| A control moved or disappeared | Follow the same live element if identity is reliable. Hide stale ink immediately when the app, scope or object changes. Re-resolve before acting. |
| The user asks for an explanation | Put the answer beside the object. Reserve spoken output for explicit requests, important questions or accessibility preferences. |
| A potentially consequential operation | Present the concrete destination, payload and effect in a trusted, focusable confirmation surface separate from the drawing layer. |

**Rendering contract.** A model may propose a primitive, an object reference and a short instruction. The local renderer owns exact geometry, color, typography, contrast, motion and lifetime. No generated UI code. Each reference includes scope, view revision and stable object identity. If only image coordinates are available, bind them to one observation and recheck the local crop before reuse.

Use a nonactivating, click-through panel per display and a small separate control surface for Stop and approvals. Convert physical pixels, logical points, display origins and per-monitor scaling at the OS boundary. Keep the assistant's own marks out of model observations. Test mixed DPI, scrolling, menus, dialogs, virtual desktops, full-screen apps, high contrast, large type, reduced motion and screen-reader announcements. If the compositor cannot place ink reliably, annotate a private preview instead.

## 3. Three user journeys

### Learn a feature

The user asks “Where do I change the canvas format?” Enter Guide and bind a mark to the Format control in the selected window. Show a single instruction. When the user opens the menu, remove the first mark and inspect the available options. If a second window opens, request a scope decision. If they already chose the correct option, skip directly to verifying or explaining the result. Never click in Guide.

### Correct an edit

The user says “Make it portrait … actually square.” Treat the partial request as a preview. If work has started, stop new dispatches and reconcile any already-issued effect. Retain the identity of the original canvas. Confirm the revised goal and obtain fresh evidence of its dimensions. If the user changes selection during the operation, show the conflict instead of applying the old request to a new object. Offer Undo only when the before and after states still match.

### Hand back control

The user says “Finish this step for me.” Grant only the remaining operation on the selected object. A spoken pause or physical intervention immediately freezes new work. If a send, overwrite, purchase or publication appears, show a separate approval with the destination and concrete effect. When the task finishes, return to idle. Do not leave an invisible listener running.

## 4. Interaction rules to test

- Use text by default for short feedback. Speech should be interruptible and explicitly adjustable. A silent session must support every basic action.
- Give every color a redundant label or shape. Verify readability over a busy photograph and a light document. Never make a screen reader announce every animation frame.
- Keep the next affordance within reach for keyboard and switch users. Escape must be discoverable. A visible Stop remains available when speech fails.
- Offer one action at a time when teaching. A sequence can be summarized on demand. Keep labels clear of the next tap target and important text.
- When the user draws on an object, retain the stroke only long enough to resolve the selection. A user drawing describes a possible subject. It never authorizes an irreversible action.
- In the practice build, ink color is the only opt-in durable preference. The sample editor uses a fixed command grammar. Inside real applications, new targets must be grounded through native observations.

## 5. Scope and comparisons

The [OpenAI announcement](https://openai.com/index/meet-skydive/) describes direct audio and continuous visual context. The [public Terra interface](https://developers.openai.com/api/docs/models/gpt-6.1-terra) offers a different input surface. This independent implementation makes no claim to reproduce internal inference behavior.

Learn from [Freefall](https://github.com/walidboulanouar/freefall), [Opensky](https://github.com/saadkamal/opensky) and [Localdive](https://github.com/EschatiaLabs/localdive). Preserve an unmodified reference version and compare matched tasks. Separate first action request, actual UI effect, verified completion and cost. Keep hardware, permissions and test inputs visible. A screenshot or GitHub star count does not establish task reliability.

The first release excludes unattended purchasing, arbitrary shell commands, broad always-on recording, automatic account access, remote desktop access without pairing, agent-controlled permission escalation and physical robotics. An advanced extension should never be required for a first success.

## 6. Product questions for the first external pilot

Recruit users who have never configured an AI agent. Observe whether they discover the pencil, distinguish learning from handing over control, notice a change in capture scope and find Stop unaided. Record where they ask for help. Test a clean installation, an unsupported machine, a blocked permission, an offline first use and a real edit with an interruption.

Ask reviewers to describe what changed, what was saved and what left their device. A discrepancy between the product's behavior and a user's understanding is a release issue. Prioritize fixes by wrong actions and lost trust before cosmetic polish.
