# Studio and Live Deck, December 2026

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
   First observe whether the minimap and zoom controls
   already solve the problem.

Watch for three failure signals during hands-on review. Can the user find the
right speaker without tracing a cable? Does dropping a module on a diagonal
wire produce the same connection as the preview? Can they start a track at the
chorus while the Soundboard is set to start paused?

[Earlier workspace study](earlier-workspace-study.md) · [Current review plan](implementation.md)
