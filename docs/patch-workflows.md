# Patch editing ideas for Mico

For first launch, everyday controls and the wider product architecture, see [Making Mico easier to use](research/friendly-mico.md).

The design constraint is a live call. A musician can stop a patch to troubleshoot it. Someone speaking in a meeting needs to know what the other person hears while the mic keeps working. The first three ideas below address that uncertainty. These are proposals.

## What transfers from other editors

| Editor | Decision worth borrowing | What to change for Mico |
|---|---|---|
| [Bespoke Synth](https://www.bespokesynth.com/docs/index.html) | Cable gestures can open the module picker in context. Controls accept expressions and can create modulation directly. The minimap supports saved views. | Put the common action beside the thing being edited. Keep shortcuts as accelerators and surface the action in the menu too. Prefer named destinations such as Mico Mic and Headphones over numbered landmarks. |
| [VCV Rack](https://vcvrack.com/manual/MenuBar) | Cable visibility and tooltips are adjustable. [Module presets](https://vcvrack.com/manual/Presets) give people usable starting points and examples of what a module can do. | A single global opacity can hide an important mic route. Dim unrelated cables temporarily and preserve mute, clip and recording indicators. Keep a small preset library local to each processor. |
| [Bitwig Grid](https://www.bitwig.com/userguide/latest/welcome_to_the_grid/) | Compatible modules can be swapped in place. The inspector shows signals at ports and the help view reflects live values. | Make the inspection result understandable without reading a scope. Lead with whether audio arrives, leaves and reaches the call. Preserve the original chain until a replacement is ready. |

## Recommended order

### 1. Trace what reaches the call

Select **Trace to Mico Mic** on any source, or **Show sources** on the output. Highlight the route end to end, including fan-out and muted edges. Put an explanation at the first break, such as “Muted at Gain” or “Only connected to Headphones”. Clicking the explanation frames that node. Escape restores the prior view.

Use graph reachability and the existing port meters. Distinguish a connected but silent port from missing meter data. Never infer “muted” from a quiet microphone alone. Test a split, a bypassed effect, a muted branch, an offline app and a headphones-only patch. No graph write or audio change is needed. This is the best first project because it helps both first-time setup and live troubleshooting.

### 2. Compare a change privately

Offer **Compare** on an effect. Record one short phrase on demand at its input and replay it through a temporary copy for headphones only. A and B compare the saved settings with tentative edits at similar loudness. Indicate the original gain difference so the listener can judge compression. Apply commits the settings together. Cancel discards the phrase and temporary instance.

A quick bypass on the live graph would expose experiments to callers. Gate this feature on an available headphone destination and a processor whose state can be copied. Check that playback never feeds a call branch and that the live settings survive cancellation, a failed plugin and removal of the headphone device. Begin with Voice Tweaker and the compressor.

### 3. Swap an effect without rebuilding its patch

Offer **Replace** in the node menu. Filter candidates by channel layout, sidechains and note ports. Preview preserved cables and flag incompatible modulation before committing. Keep the node position, size, custom label, cable gains and bypass state. Only transfer parameters with a known semantic match and compatible units.

Start with a single audio input and output. Load and validate the replacement before switching, then crossfade with latency compensation. A failed load leaves the original running. Undo should restore the original settings in one action. Check the failure path before extending this to instruments or multiple inputs.

### 4. Save a reusable voice chain

Turn a selected group into a local preset with a name, internal connections, relative layout and parameter values. Mark its external ports. Leave mic device names, app identities, recordings and soundboard files out by default. Use the clipboard snapshot as the starting point. Show missing plugins before insertion, and never fetch them automatically. A first preset could pair noise reduction with compression for calls.

### 5. Make modulation discoverable

Right-click a parameter and choose **Animate with LFO**. Show a bounded range on the bar, a live marker and a link back to the source. Starting the gesture should preserve the current value until the user widens the range. Reuse the existing LFO, follower and parameter ownership rules. Start with delay and pitch. Keep output volume out of automatic suggestions.

### 6. Navigate a large patch by purpose

Add **Jump to mic**, **Jump to call** and **Jump to recording** to the existing view controls. Save the previous camera position for a one-step return. If users need more, add named views such as “Music” and “Voice”, stored in desktop.toml. Navigation must never move a module or change a cable.
