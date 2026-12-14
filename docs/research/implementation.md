# Mix implementation plan

[Product research](friendly-mico.md) · [Graph contract](../adr/0002-patch-model.md)

1. **Share the graph.** Derive Mix rows and destinations from the graph and daemon status. Bind level and mute to real nodes. Mark shared processing, sidechains and unknown state. Frame the corresponding node in Patch. Check multi-path and bypass cases.
2. **Make the shell usable during a call.** Open new profiles in Mix, restore the last workspace, group boards under Sounds, prioritize output mute and recording controls on narrow windows, confirm shutdown when in use. Check old desktop files, input-only and board-only setups and the compact layout.
3. **Guide setup in place.** Offer a bounded input check, a device-specific handoff, explicit listener status, signal activity, recovery and direct access to sounds. Avoid automatic capture, recording and playback.
4. **Separate rehearsal from sending.** Give pads an explicit local preview action. Keep preview out of the graph and call mix, guard missing outputs, prevent conflicts with takes and stop on playback or device changes. Verify separation offline.
5. **Evaluate.** Capture debug previews, exercise mock interactions and pure audio tests, compile-check all platforms, build a separate local package. Run the human tasks in the research before a release.

Keep the existing audio project format for these steps. Decide on first-class sends after observing ambiguous shared routes. A floating performance panel, pinned plugin parameters, arbitrary cue buses and migration to a new audio format remain experiments. Never synthesize a second set of saved mixer levels.

## Native evaluation build

The first four steps are implemented in the desktop app. New desktop profiles start on Mix. An existing desktop file without a saved view opens Patch. For a comparison on the same setup, switch views before closing the app. Keep the same graph and clip library across trials.

- **Setup** uses a six-second microphone hold. Changing devices or leaving Mix cancels the check. Other reasons for capture, including an active call, still apply. Signal detection uses recent samples. Listener status alone cannot tell whether the remote participant hears audio.
- **Control scope** follows the graph. A single source mute applies to all its routes. Output mute applies to the whole virtual microphone. Shared processing still needs a visit to Patch to change the wiring. Destination text describes connections, not a guarantee that an app is playing or passing audio.
- **Preview** is a dry audition of the first five seconds at the clip and local output levels. It skips board processing, enters the local limiter after the virtual output is written and has a single owner. It shares the recorder playback slot. Finish the take first. Changing local playback can stop a preview. Speakers, external loopbacks or another app capturing system audio can still carry local sounds into a call.
- **Compatibility** requires a daemon speaking IPC 2.7 or later in the same major version. Stop the older session outside a call before switching builds. This is a local trial using the usual profile. It does not migrate the audio graph.

Use the [usability tasks](friendly-mico.md#how-to-decide-before-rebuilding) for the remaining evaluation. In particular, ask the participant to predict what a pad and its preview will each do before clicking, then ask them to mute voice while keeping music running. Record confusion between local playback and the virtual mic, including on narrow windows. Mock tests and offline engine tests cannot establish how understandable the controls are in a live call.
