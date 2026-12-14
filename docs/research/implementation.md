# Mix implementation plan

[Product research](friendly-mico.md) · [Graph contract](../adr/0002-patch-model.md)

1. **Share the graph.** Derive Mix rows and destinations from the graph and daemon status. Bind level and mute to real nodes. Mark shared processing, sidechains and unknown state. Frame the corresponding node in Patch. Check multi-path and bypass cases.
2. **Make the shell usable during a call.** Open new profiles in Mix, restore the last workspace, group boards under Sounds, prioritize output mute and recording controls on narrow windows, confirm shutdown when in use. Check old desktop files, input-only and board-only setups and the compact layout.
3. **Guide setup in place.** Offer a bounded input check, a device-specific handoff, explicit listener status, signal activity, recovery and direct access to sounds. Avoid automatic capture, recording and playback.
4. **Separate rehearsal from sending.** Give pads an explicit local preview action. Keep preview out of the graph and call mix, guard missing outputs, prevent conflicts with takes and stop on playback or device changes. Verify separation offline.
5. **Evaluate.** Capture debug previews, exercise mock interactions and pure audio tests, compile-check all platforms, build a separate local package. Run the human tasks in the research before a release.

Keep the existing audio project format for these steps. Decide on first-class sends after observing ambiguous shared routes. A floating performance panel, pinned plugin parameters, arbitrary cue buses and migration to a new audio format remain experiments. Never synthesize a second set of saved mixer levels.
