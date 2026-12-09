# Making music on the 48K beeper

The ordinary 48K machine has a single speaker controlled through the ULA. The program changes the output bit at carefully spaced times. The 128K AY chip, by contrast, continues producing its programmed tones between register writes. This is why playing a beeper arrangement changes the scheduling problem for a game.

## Choose the sound's place in the game

A title that stands still can give a jingle a comparatively large share of the CPU. A scrolling or heavily animated scene must budget the same CPU for input, plotting and music. Set a maximum time for audio during a busy frame and listen to the result at that budget. Short cues on a pickup, collision or completed level can remain recognisable where continuous accompaniment would break the display schedule.

A 48K with an external AY interface is a third target. Detect the interface when you intend to use one and retain the bare beeper path for players who have only the stock machine. Test with the expansion both present and absent. A host with stereo speakers gives no information about the hardware fitted to the Spectrum.

## Convert an AY arrangement

Begin with a melody that survives on its own. Add the bass and then percussion, comparing at each step with the AY song. The converter has to select from sounding AY voices. Dense chords, overlapping arpeggios and short envelope attacks can compete for the same beeper time. Leaving a rest for an important drum can make an arrangement easier to recognise than simply increasing the drum level.

Open the 48K beeper options alongside the transport. Start with an ordinary AY preview, then play the beeper version from the same position or use the whole-song 48K preview. Listen to the timing of a transition as well as to its pitch. Keep the AY module as the editable musical source and save the converted game data as a separate output.

## Compare on a running scene

Run the same input twice, first with the scene silent and then with sound. Count updates and watch the most expensive frames. If the busy scene runs out of time, first try less percussion or a shorter cue. Retain important gameplay signals, such as a collision or a successful pickup. A musical embellishment that is lost on a crowded frame should not postpone the player's next control update.

The Kit register reference includes the beeper engine, sliced playback and AY detection calls. Check which module the game includes, what it does to interrupts, and what execution time it requires. An exported WAV helps compare arrangements offline. The final frame-budget check belongs to the game binary running on its target.
