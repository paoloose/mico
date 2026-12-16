# Studio review plan

[Product decisions](friendly-mico.md) · [Graph contract](../adr/0002-patch-model.md)

Studio owns editing. Live Deck is an optional window for a call or performance.
Scenes are saved snapshots. Only **Go live** changes the current routing.

1. Save two scenes with different routes. Browse both from Live Deck while talking. The listener should hear no change until activation. Recall **Previous studio** to recover the last setup.
2. Drag a cable from the microphone to a second destination. The original connection should remain. Move one input to another source and check that only its cable moves.
3. Place a Meter on a playback tap. Check the effect of destination gain and mute. A tap measures the signal before the final limiter.
4. Drag a sound across collections. Check that its ghost and final position agree, and that Favorites only changes through the star.
5. Check Live Deck with a narrow window. A caller should be able to mute the correct destination and change a primary effect without navigating the canvas.

The next candidate is a scene comparison that highlights routing changes before going live. Prioritize new microphone destinations and app capture changes over cosmetic layout differences.
