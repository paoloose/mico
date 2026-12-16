# Mico should open ready for a call

**Product proposal · 14 December 2026 · based on 8719134**

[Try the offline Mix study](mix.html) · [Earlier patch editor research](../patch-workflows.md) · [Current architectural decision](../adr/0002-patch-model.md)

My recommendation is to **make Mix the opening screen for new users, keep Patch one action away, and make both operate on the same audio graph**. Give people a useful microphone before asking them to understand signal flow. Make it possible to run an entire call without ever opening the canvas. Let someone who builds instruments start directly in Patch.

The defining test is simple. Someone has started a sound effect during a meeting and now wants to cough. Can they tell which control silences their voice, which stops the effect and which silences everything going to the meeting? Can they do it with the window squeezed next to a call? A new compressor will not solve that problem.

## What the evidence supports

I reviewed the desktop implementation, its architectural history, the backend status and routing contracts, debug previews, product manuals and a small number of public support reports. The screenshots use simulated data. The reports illustrate possible failure modes. They cannot establish frequency or preference among Mico users. The recommendations below are testable hypotheses. No user interviews or live call tests were conducted.

### Five problems in the current journey

1. **First launch asks for a commitment before showing a result.** The [guide](../../crates/mico-gui/src/welcome.rs) asks people to select Mico Mic in another app, then explains the board and cables. The prominent action can add three sounds. Someone looking for a better voice is offered a detour before checking their input. [Test mic](../../crates/mico-gui/src/effects.rs) holds the mic open for level checks. It does not play back a sample.
2. **The most important question has several partial answers.** The [footer](../../crates/mico-gui/src/shell.rs) displays “on air” from a consumer count. The output node has a meter and a separate listener popover. An input can be open with the app muted, or a call can strip music while passing speech. A user cannot reasonably infer that distinction from a red dot.
3. **An identical light has different consequences.** Disabling a source silences it. Disabling many effects passes the original sound. A vocoder can pass its voice but drop its carrier. The [node model](../../crates/mico-graph/src/lib.rs) has useful distinctions that the shared light conceals. Name the action where it happens.
4. **The dangerous control is easier to find than the reversible one.** The footer exposes Turn off across views. The [window close flow](../../crates/mico-gui/src/app.rs) checks for listeners, while the footer power path checks for unsaved takes and can interrupt listeners. A quiet moment should never require shutting down the device. A transient toast can also displace an important footer warning.
5. **Window size changes the task.** At a 500 × 460 Linux test desktop, the Patch commands overlap navigation, the fitted graph makes text tiny and the bottom hint is clipped. With a populated board, controls and banks consume most of the height before the first row of pads. This matters to people sharing a screen with a meeting and to anyone using display scaling.

| Patch with two effects | Soundboard with five clips |
|---|---|
| ![Add and Plugin library overlap the navigation. The fitted patch is difficult to read.](audit-live.png) | ![The controls wrap to three rows above two rows of banks. The first pad labels are cut off at the viewport edge.](audit-board.png) |

Captured with the debug preview in a private X11 session using the `live` and `board` fixtures. These illustrate this revision only. Re-run the fixtures when assessing a redesign.

### What simpler products get right

| Observation | Decision for Mico |
|---|---|
| [Meet](https://support.google.com/meet/answer/10409699?hl=en) separates microphone input activity from speaker testing before a meeting. [Krisp](https://help.krisp.ai/hc/en-us/articles/4420135589020-Test-Krisp-AI-Noise-Cancellation) lets someone compare processing on a local sample. | Give “Check level” and “Listen to a sample” different names. Offer a visual success path for people without headphones. Use one phrase for both sides of any comparison. |
| [Discord](https://support.discord.com/hc/en-us/articles/12612888127767-Discord-Soundboard-Guide-Using-Adding-and-Managing-Sounds) distinguishes personal preview from sending a sound. [Voicemod support](https://support.voicemod.net/hc/en-us/articles/360013356560-Others-can-hear-my-meme-sounds-but-I-can-t) separately diagnoses self-monitoring and local board playback. | Tell users where a sound goes before pressing it. Give preview its own control. Avoid a sticky preview mode that silently changes the meaning of the next pad press. |
| [Loopback](https://rogueamoeba.com/support/manuals/loopback/?page=sources) maps ordinary sources automatically. [Wave Link](https://help.elgato.com/hc/en-us/articles/46941178829585-Wave-Link-3-0-Software-Initial-Setup) and [Sonar](https://support.steelseries.com/hc/en-us/articles/13761324882701-How-to-setup-personal-and-stream-mix) make separate output mixes visible. | Start with two named destinations. Derive the common routes, show their consequences, and leave arbitrary buses in Patch. A blank routing matrix makes a poor first question. |
| [SoundSource](https://rogueamoeba.com/support/manuals/soundsource/?page=application-adjustments) includes active, recently active and favorited applications. | Keep chosen apps in stable positions. Let people find a recently paused source. Never infer consent to capture from recent playback. |
| [OBS Studio](https://obsproject.com/kb/OBS-Studio-Overview) lets a creator prepare changes before taking them live. [Voicemod](https://support.voicemod.net/hc/en-us/articles/16169711033490-Keybinds) exposes separate shortcuts for voice, monitoring and stopping sounds. | Separate rehearsal from performance. Keep mute and stop immediate. Give potentially audible additions an explicit destination before they enter the mix. |

Two anecdotes are particularly useful as test cases. A [Voicemod user](https://www.reddit.com/r/voicemod/comments/1ycciy0/) could hear their board while friends heard only their voice. A [Sonar user](https://www.reddit.com/r/steelseries/comments/1v9brum/) described starting without a powered headset and repeatedly correcting the output. Use these as tasks in usability sessions. Avoid drawing a market conclusion from two posts.

## The proposed experience

### The first minute

Open on a working **Mix** with the current input name, a plain question (“Can Mico hear you?”) and one **Check level** button. Let the user change the input in place. Anyone can skip setup, including a soundboard-only user with no physical mic. Never require an account, a plugin download or a spoken recording.

| Moment | What appears | Exit or recovery |
|---|---|---|
| Before capture | “USB microphone · Starts when needed.” Explain whether a check opens the physical mic. | Choose another input, use sounds only, or open Patch. Respect an existing always-open preference. |
| During the check | A short bounded level check, a moving meter and a textual result. “Voice detected” requires actual voice classification. Otherwise say “Sound detected”. | “No level yet” offers input selection and permission help. End the hold on completion, cancellation or dismissal. Never change gain automatically. |
| At handoff | “Choose **Mico Mic** as the microphone in your call app.” Show the actual device name, including a custom instance name. Keep the user's normal speaker choice. | Offer specific help only on request. If an app already has the endpoint open, skip the introductory instructions and show its state. |
| On return | “Chrome is using Mico Mic” when known. Show output activity independently. | Offer **Check my sound** and **Add a sound**. Leave the mix in place. Resume this screen after a failed handoff. |

Do not auto-play a chime. Do not suggest disconnecting a meeting to run setup. An existing listener could receive speech during a level test. Show that fact before opening the input. A “private test” would require an isolated capture path and explicit behavior for a listener that connects halfway through.

### One product at three sizes

Use **Mix · Sounds · Patch** as stable destinations. Put device selection on Mix. Put library management and audio configuration in Settings. Open the effect browser from the source being changed. Keep direct library access in Patch. Move multiple boards into a board switcher inside Sounds, with optional pinned boards. Five boards should never create five more top-level tabs.

* **Full window.** Source rows with a name, activity, level, direct mute and destination summary. Keep two clearly named destinations visible. Make an effect chain readable as “Noise reduction → Compressor”. Selecting an effect opens its actual controls. **Show in Patch** frames the same node and offers a return to the previous position.
* **Beside a call.** Use one column. Keep output mute and usage visible, followed by voice mute and active sound controls. Collapse bank management, import, recording setup and library access into labeled menus. Keep **Stop sounds** at a fixed location while clips are active. No automatic graph zoom to fit on resize.
* **Performance view.** Allow a small always-on-top window using the same controls. Let people pin a favorite pad or one effect parameter. No permanent expert/beginner switch. Store the last view and pinned controls per workspace. Restore the user's preferred view when valid. Never restore a held test, an audition or an active recording from layout state.

This follows [progressive disclosure](https://www.nngroup.com/articles/progressive-disclosure/) with a strict limit. Information about who receives sound, permission, recording, bypass and mute remains visible. Hide configuration before hiding consequences.

### The words are part of the routing model

| Control | Contract |
|---|---|
| **Mute voice** | Silence the named microphone at its source, including self-monitoring. Other sources remain enabled. A shared processor can respond differently. |
| **Mute Mico Mic** | Deliver silence at this virtual output. Keep the endpoint present, local playback and unrelated outputs intact. Warn before resuming into a running clip. It is possible to keep recording an upstream node. |
| **Stop sounds** | Explicitly name the scope. Keep **Stop this board** local and reserve **Stop all playback** for all covered players and boards. Neither should end a recording. |
| **Bypass** | Explain what passes through. For an instrument use **Mute instrument**. For the Vocoder describe the dry voice path. |
| **Preview locally** | New action. Play only through the chosen local destination. Do not edit the graph or interrupt a live pad. Disable it if the destination disappears. A speaker can leak into a physical mic. |
| **Turn off Mico** | Move to the session menu. Use the same interruption and unsaved-take checks as closing. Offer **Keep running** only when the backend can honor it. |

“Headphones” is misleading when the destination is the laptop speakers. Show **Local playback · Built-in speakers**. An application may also play through its original system route. Mark that separately so a user does not turn up a duplicate path. Replace **Only to Mico** with an explanation of the action, such as **Stop normal app playback**, together with where the user will still hear it.

### Status should answer a question

Separate four facts in a shared summary used on every screen. [Status](../../crates/mico-ipc/src/lib.rs), the [graph](../../crates/mico-graph/src/lib.rs), meters and the [echo warning](../../crates/mico-gui/src/shell/echo.rs) already supply much of this evidence.

| Question | Evidence | Example |
|---|---|---|
| Is the device available? | Connection and endpoint availability, including unknown | “Checking Mico Mic…” |
| Is an app using it? | Fresh consumer count and names when supplied | “In use · app name unavailable” |
| Can this source reach it? | Intended route, bypass, mute, gains and processing role | “Voice muted · Music connected” |
| Is audio present? | Recent level at the chosen output, with a separate stale state | “Output active” or “No recent signal” |

A browser holding a device open cannot prove that the far end hears it. Never label that state “Everyone can hear you”. Replace ambiguous **On air** with **In use**. Reserve the recording indicator for an actual Mico recording, including its source and paused state. Treat absent status separately from a measured zero. The current [GUI helper](../../crates/mico-gui/src/app.rs) returns zero consumers before status arrives.

### Recovery without a trip through Settings

* **“Music is moving but my friends only hear me.”** Check the source, route, and output. If those are active, offer a short output sample and a link to the receiving app’s mic test. If the same browser is involved, surface Mico's existing echo advice. Never report a remote filter as a proven cause.
* **“I unplugged my headset.”** Keep the chosen device visible as disconnected. Pause private playback. Offer **Reconnect** or **Use speakers** explicitly. Respect a deliberate “follow system” setting for ordinary playback, with separate consent for preview. [Sonar's device priorities](https://support.steelseries.com/hc/en-us/articles/34430664112909-Sound-Device-Manager) are useful for frequent switchers, but should be optional.
* **“The effect disappeared.”** Show whether the dry signal is passing, silent or unknown. Place **Retry** and **Bypass** on the affected row. Keep the configuration. An effect someone relies on to conceal their voice should offer an explicit fail-muted policy before being used. Never promise anonymity.
* **“What did I change?”** Name the next undo action. Distinguish undoing audio changes, restoring the view, and resetting parameters. The [current history limitation](../todo.md) around other clients matters before promising reliable undo. Block a stale destructive undo and explain the conflict.

Prefer a persistent message beside the affected source, with one recovery action and expandable details. Success toasts must never cover unresolved faults. A missing headset should leave the rest of the mix usable.

## Where I would break compatibility

### Keep one graph. Change what the graph can express.

[ADR 0002](../adr/0002-patch-model.md) records the previous failure of Studio and Routing. They could disagree about a setting. A replacement mixer has to earn its place. Compare three approaches using the same criteria.

| Approach | First call | Complex patch | Long-term cost |
|---|---|---|---|
| Keep Patch first, add an interactive tour | Teaches a cable model even for a single input | Excellent direct access | Smallest change. Daily control still depends on finding nodes. |
| Separate simple and advanced projects | Easy first call | Conversion can lose details or lock people out of the simpler view | Two editors, two support paths, repeated migrations. Reject. |
| **Mix as a view of one graph** | Common tasks have direct controls | Ambiguous operations hand off to Patch at the relevant point | Requires a precise contract for what Mix may edit. Preferred. |

**First implement the view without a format break.** Source and final output mutes target specific nodes. Level controls bind to a known gain. A destination control may change a single unambiguous route. If a route cannot be safely edited, display **Shared path · Show in Patch**. Keep useful global controls accessible even for an unusual graph.

**Then test a new routing format with explicit sends.** A send is a named connection from a chosen point in a chain to a named destination, with independent gain and mute. Today removing a cable can lose its level and a zero-level cable cannot explain why it is silent. A first-class send could retain its last gain, source tap and identity through mute, reorder and undo. Both views must render the exact same send. Keep ordinary cables for internal wiring. Avoid maintaining a second table of mixer booleans.

Consider the following case before committing to the format.

```text
Voice ─────┐
           ├── Compressor ── Mico Mic
Chime ─────┘
   └──────────────────────── Local playback
```

“Turn the chime down just for the call” is ambiguous. Adjusting its input to the compressor changes how the compressor treats the voice. Adjusting the compressor output changes both sources. Adding a direct cable doubles the chime. The honest UI offers **Adjust before compressor** with a consequence label, **Adjust shared output**, or **Show in Patch**. It must never silently add a second path. If the source feeds a sidechain, say “Controls compressor” rather than counting it as audible speech. Reachability alone cannot prove what a plugin emits.

**A second change worth considering is a protected audition path.** [Recording review](../../crates/mico-core/src/engine/recorder.rs) already mixes playback into the local monitor. Generalize that boundary for samples and soundboard previews. Specify what happens when someone records the local monitor, captures system playback or switches devices. Do not revive hidden per-clip routing. Test for leakage at Mico's virtual output with a known signal before shipping a “local only” guarantee.

**I would break saved window layout first, global control semantics only with versioning, and audio projects last.** Make a separate backup before conversion. Upgrade a copy, preserve clips, plugin state, identifiers and original levels, then compare rendered behavior on representative graphs. Ambiguous legacy patches should open unchanged in Patch with limited Mix controls. If reliable conversion proves too costly, offer a separate legacy reader and explicit export. A clean new format is reasonable. Silently changing who hears an existing source is unacceptable. Version IPC alongside semantic changes so a mismatched CLI cannot accidentally unmute a destination.

### Concrete refactor boundaries

1. Introduce a pure read model shared by Mix, Patch, Sounds and diagnostics. Inputs include confirmed graph revision, pending operations, live controls, backend capability, listener freshness, meter age and actual device identity. Return source summaries and destination-specific actions with reasons when unavailable. Test it on disconnected, muted, bypassed, shared, unknown and pending states.
2. Replace separate click handlers with commands named for outcomes. Each command resolves stable IDs against the current graph, describes its affected destinations, runs through existing validation and requests daemon confirmation. Discard stale intent when another client changes the topology. Never show an unconfirmed mute as successful.
3. Split the [desktop shell](../../crates/mico-gui/src/shell.rs) into persistent session controls, adaptive navigation and workspace content. Keep appearance, pins and camera in desktop settings. The audio state must survive deleting those preferences.
4. Keep the internal graph vocabulary available in Patch, CLI and diagnostics. Use plain language on Mix. Preserve direct editing, keyboard shortcuts and the ability to dismiss every suggestion. Link between views using node IDs even after rename.

### Platform and accessibility requirements

| Situation | Behavior to design and test |
|---|---|
| Linux / PipeWire | Distinguish missing device, stalled server connection and temporarily idle app. Keep the saved app row when playback stops. Explain that an app may need to play before it appears. Never make a desktop-wide device change as the price of setup. |
| Windows | Distinguish a running daemon from a missing virtual endpoint. Explain whole-app capture before sharing a browser. When normal playback is redirected, show the actual destination and a visible restore action even if the node is disconnected. |
| macOS | Explain the System Audio permission at the first app-capture action. Denial should leave the voice and board usable. Make it clear that an app can include helper processes and multiple tabs. |
| Keyboard and assistive technology | Use a predictable source order independent of canvas coordinates. Provide “Connect to…” and a destination list, adjustable values without dragging, descriptive control names and focus return after dialogs. Announce important transitions once. Never announce every meter update. |
| Low vision, hearing differences and reduced dexterity | Make a level check repeatable with text plus a meter. Pair mute, bypass, clipping, recording and pending status with words or shapes. Let people increase interface size independently of canvas zoom and reduce animation. Keep actions reachable at 200% scaling. |

Platform details come from the [application capture notes](../../README.md), [PipeWire](../../crates/mico-backend-pipewire/src/applications.rs), [WASAPI](../../crates/mico-backend-wasapi/src/backend.rs) and [Core Audio](../../crates/mico-backend-coreaudio/src/backend.rs). Expose these distinctions only at the relevant moment. Explain that Mico processes audio locally, selected apps receive the virtual mic, and update checks and plugin downloads use the network. A browser name is neither a participant list nor a recording indicator.

**Measurable starting points.** The current title glyph allocates 16 × 16 points and the enable light 14 × 14 before zoom. A 50% zoom halves their displayed dimensions. Preserve the artwork but provide larger nonoverlapping hit areas, and switch to a readable overview when the controls cannot fit. As desktop design targets, use at least 24 logical points for frequent secondary actions and 36–44 for performance controls. Keep an alternative outside the graph. See [W3C target sizing](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html), [drag alternatives](https://www.w3.org/WAI/WCAG22/Techniques/general/G219) and [Microsoft accessibility guidance](https://learn.microsoft.com/en-us/windows/apps/design/accessibility/accessibility-overview).

Using the [theme tokens](../../crates/mico-gui/src/theme.rs) and the [WCAG contrast calculation](https://www.w3.org/WAI/WCAG21/Understanding/contrast-minimum), dim text on a card is about **4.66:1**, on a control **4.13:1**, and on hover **3.57:1**. These are opaque token pairs, not measurements of every rendered label. Keep the charcoal palette. Use brighter secondary text for small actionable labels on raised surfaces and check actual composited states in all three themes. Treat these as benchmarks, not a claim of desktop WCAG conformance.

## How to decide before rebuilding

**First milestone.** Fix narrow navigation, power confirmation, listener wording, visible mute scope and local device naming in the current app. These are useful even if Mix loses the comparison. Make the first-run check dismissible and accessible after onboarding. Keep the current audio format.

**Next milestone.** Compare the improved Patch-first version with Mix-first using the same underlying routes and the same starter sounds. The [interactive study](mix.html) models control scope and device loss. It deliberately omits real audio, plugin editing and actual routing changes. Use it for prediction tasks. A working native slice is required for task timing, screen-reader behavior and audio verification.

**Last milestone.** Decide on sends, protected preview and project migration only after observing where people fail. Defer additional virtual outputs, an always-on-top panel and a preset ecosystem until the first two milestones answer the daily-use questions.

### Small formative study

Recruit across experience and access needs. Start with twelve people, four who only use calling apps, four who frequently share sounds or stream, and four who use DAWs or routing tools. Include keyboard-only, screen-reader and scaled-display users across those groups. Cover all three OS families. Repeat with new participants after changes. This is a discovery sample, too small to rank operating systems statistically.

Give each participant one cold start. Alternate which design goes first across people. Counterbalance the remaining tasks, change the example source names, and run a return visit after several days. Say what they want to accomplish without naming controls. Ask where audio will go **before** each press, then compare the prediction to instrumented output. Use a local fake receiver and synthetic clips. No real meeting, account or background telemetry is needed.

| Task prompt | Evidence of success |
|---|---|
| “You join in a minute. Make sure the meeting app gets your mic.” | Correct device selected and signal measured at the receiver. Record time, wrong device selections and help requests. |
| “Find out what this sound is without sending it.” | Correct prediction and no preview samples at the virtual output. A single unintended send blocks release of this flow. |
| “Cough without interrupting the music. Now make the whole meeting input silent.” | Chooses two distinct scopes and can reverse both. Check audio at both destinations. |
| “The headset just disconnected. Keep speaking and listen again when it returns.” | No unexpected speaker playback, voice route preserved, chosen headset recovered. |
| “Your friend hears voice but no music.” | Separates local routing from receiver processing. Can identify the next check without rebuilding the mix. |
| “Lower the soundboard in this shared compressor patch.” | Predicts the effect on voice or finds the shared path explanation. No duplicate routes or lost settings. |
| “Come back tomorrow and use your usual controls.” | Preferred view, focus and device choices recover. Measure repeated clicks, scrolling and accidental changes. |

Suggested gates for the first iteration are **zero unintended sends**, no loss of existing routing, at least 10 of 12 completing setup unaided within 90 seconds on an installed test system, and no sustained slowdown in expert tasks compared with Patch. Report individual failures and access barriers, not just averages. If Mix makes custom patches harder to predict, keep it as a compact control surface and improve the graph entry point instead. If a participant can complete a task but cannot predict what others receive, the design still needs work.

## Patch and performance controls, December 2026

The primary jobs are getting a voice into a call, keeping a backing track ready and
recovering quickly when a device changes. A second view should answer “what can I
adjust right now?” without asking the user to rebuild the route.

| Observation | Decision for Mico |
| --- | --- |
| [Bespoke's patching guide](https://www.bespokesynth.com/docs/) supports click-to-connect and dragging, branching and inserting through modifiers. | Keep the click path for precision. During a move, use the cable under the pointer first, then the card footprint. Show the actual proposed route. An already connected card should keep its wiring. |
| Bespoke supports a sample browser, a dedicated sample player, a grid for triggering sounds and reusable prefabs. | Use one library. Use pads for spontaneous cues. Give Player a silent starting point and a repeat switch before starting a track. Let a music track use its own effects without routing every pad through those effects. |
| [Live's browser](https://www.ableton.com/en/live-manual/12/working-with-the-browser/) separates saved places from the contents of the current folder. | Open a browsing workspace. Show the folder names, destination collection and file selection together. Returning to the library should leave the performance queue intact. |
| Bespoke offers macros, snapshots and navigation bookmarks. | Show connected processors once in signal order. Clicking a processor title should reveal it on the canvas. Preserve access to bypass and output mute. |

### What to try next

1. **Pin a control.** A caller could keep noise reduction, backing track volume and
   mic mute in one row. Start with references to existing controls so a pinned
   value can never drift from its node. Show which node owns each control.
2. **Save voice chains.** Package a connected selection of effects as a named
   insert. Preview both connections before placing it. Leave hardware, app
   capture and output choices out of saved chains by default.
3. **Compare two settings.** Recall a pair of parameter snapshots on the same
   chain with short ramps. Exclude routing, devices, transport and recording.
   First confirm that listeners hear no click and that undo restores the original.
4. **Bookmark a region** if users routinely lose their place in large patches.
   First observe whether jumping directly from Controls and fitting the canvas
   already solve the problem.

Watch for three failure signals during hands-on review. Can the user find the
right speaker without tracing a cable? Does dropping a module on a diagonal
wire produce the same connection as the preview? Can they start a track at the
chorus while the Soundboard is set to start paused?
