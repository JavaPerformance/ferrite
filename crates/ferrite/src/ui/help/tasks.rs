//! Short procedures used in the searchable Help window and by panel tooltips.
use crate::config::TabId;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) struct Task {
    pub title: &'static str,
    pub tags: &'static str,
    pub tip: &'static str,
    pub steps: &'static [&'static str],
}

macro_rules! tasks {
    ($($name:ident => ($title:literal, $tags:literal, $tip:literal, [$($step:literal),+ $(,)?])),+ $(,)?) => {
        $(pub(in crate::ui) const $name: Task = Task { title: $title, tags: $tags, tip: $tip, steps: &[$($step),+] };)+
        pub(in crate::ui) const ALL: &[Task] = &[$($name),+];
    };
}

tasks! {
    PROJECT => ("Build and run a game", "project start template assembly BASIC C make close project", "Build & Run loads the new build into the Spectrum.", [
        "Open Project and choose New… for a template, or Open… for an existing ferrite-game.toml.",
        "Choose Edit source, make an edit, then choose Build & Run.",
        "Read Build output for the result. Open the first error to return to its source line.",
        "When you finish, choose File → Close project. You can reopen the game from Recent projects."]),
    GAME_ASSETS => ("Use a sprite or song in your game", "project build assets import label music PT3 FCUES sprite ZXA screen binary include assets.h assets.bas", "Use in game connects an editable file to Build & Run.", [
        "Open a game project. In Tracker, Piano roll or the graphics Asset editor choose Use in game…. To choose an existing file, open Project → Game assets → Add asset….",
        "Choose a project filename and a game label, such as title_music. Save the song or sprite after each edit, then choose Build & Run.",
        "Assembly uses the label directly. C includes assets.h and BASIC includes assets.bas. Sending the tune to a player or drawing the sprite is part of your game.",
        "Project → Game assets shows the linked byte count after a build. Click a label to rename it or remove it from the build while keeping its file."]),
    ANTHOLOGY => ("Play and edit an anthology game", "anthology collection example source projects twenty games learn game kit bare assembly BASIC C", "Each game includes editable source and a ferrite-game.toml that opens directly in Studio.", [
        "Open the games/anthology folder in the source checkout or the installed example collection. Keep the shared support folders beside the game folders.",
        "Choose File → Open project… and select the ferrite-game.toml in a game’s folder. Choose Build & Run, then click the Spectrum picture to use the game’s keys.",
        "Choose Edit source to change a rule. Build & Run again to play your version. If the installed examples are read-only, copy the game collection to a writable folder first."]),
    WORKSPACE => ("Arrange the Studio and Spectrum", "layout monitor dock second display screen back default keyboard focus", "Drag the divider to give the tool or the Spectrum more room.", [
        "Open a tab from Tools → Music or Tools → Graphics. Drag its header to the left, right or bottom dock, or right-click the header and choose a dock.",
        "Choose View → Spectrum in separate window and move the window to your second display. Dock Spectrum brings it back.",
        "Ferrite remembers your arrangement. Choose View → Reset layout to restore the default docks."]),
    PLAY => ("Open and control a Spectrum game", "play keyboard keys joystick focus tape load emulator", "Click the Spectrum picture to send it your keyboard input.", [
        "Choose File → Open and select a tape, disk or snapshot, or choose a title in the Library.",
        "Open Help → This game's controls to see its keys. Select a joystick in Input when the game needs one.",
        "Click the picture to play. Click a tool to edit again. F1 switches between Play and Studio."]),
    LIBRARY => ("Find a game in the Library", "library catalogue local collections image covers search play", "Choose a title to see its machine, available files and Play button.", [
        "Open Library and choose the collection or local folder you want to browse.",
        "Search for a title or narrow the filters. Scroll the collection to see further matches.",
        "Select a title, check its machine and file, and choose Play. The game's instructions open separately when available."]),
    TRACKER => ("Insert or change a tracker note", "music tracker mouse pitch melody row instrument note off replace clear delete", "Click a note cell, then click the pitch on the little piano.", [
        "Choose Tools → Music → Tracker. Find the row and the note column under A, B or C.",
        "Click the note cell. Pick an octave and click a white or black key to insert or replace the pitch.",
        "Choose Clear to remove the event, or Note off to silence the channel at that row. Choose Pattern to hear it."]),
    ROLL => ("Draw notes and drums on the piano roll", "music percussion pitch vertical horizontal scroll mouse kick snare hat timeline", "Drag a note to move it and right-click to remove it.", [
        "Choose Piano roll and a channel. Click the grid to draw a note, or drag an existing note to its new row and pitch.",
        "Scroll up or down for pitches. Shift plus the wheel scrolls through time. Follow playback keeps the playing row visible.",
        "Under Sound choose Kick, Snare or Hi-hat. Click the note grid where the hit should fall. Play the pattern to hear it."]),
    PIANO => ("Audition a pitch on the keyboard", "music piano octave keys live tuning frequency", "The piano lets you hear the selected pitch before entering a note.", [
        "Choose Tools → Music → Piano. Dock the keyboard beside Tracker or Piano roll to keep both visible.",
        "Click a white or black key and watch the last-played note. Change octave to move the typing keyboard's range.",
        "Enter a note in Tracker or Piano roll when you want to keep it in the song."]),
    SCOPES => ("Watch a song play on the scopes", "music oscilloscope analyzer analyser spectrum waveform spectrogram registers sound playback", "Start playback to see the waveform and pitch content of the sound you are hearing.", [
        "Choose Song or Pattern and open Scopes. The A, B and C graphs show the AY channels.",
        "Use Spectrum for the current frequency balance and Spectrogram for its change over time.",
        "After stopping, use the frame control to inspect a moment in the captured performance."]),
    MACHINES => ("Compare two sound machines", "music AY 128K beeper 48K A/B audition mixer mute solo", "Compare a tune on the intended machine before exporting it.", [
        "Choose Tools → Music → Machines and select the target for A and B.",
        "Play your material on each target. Mute or solo channels to isolate the sound you are comparing.",
        "Open Scopes to inspect waveforms and registers. A stock 48K uses the beeper and a 128K includes the AY."]),
    SAMPLE => ("Shape an AY instrument", "music sample volume tone noise envelope instrument ticks loop", "A tracker sample is a sequence of AY settings, including volume, tone and noise.", [
        "In Samples select the instrument used by the note you want to change.",
        "Adjust its ticks and loop point, then audition it. Short noise bursts can provide percussion.",
        "Play a pattern using the instrument to hear the change in context."]),
    ORNAMENT => ("Create a pitch ornament", "music ornament arpeggio pitch offsets loop effect", "Pitch offsets let one channel play a repeating arpeggio.", [
        "Open Ornaments, select an ornament and edit its sequence of pitch offsets.",
        "Set the loop point and assign the ornament to a note in the tracker.",
        "Play the pattern and listen to the pitch movement against the other channels."]),
    BEEPER => ("Make a 48K beeper effect", "music sound effects noise 1 bit drums SFX pitch", "Use the beeper preview to hear the sound on the stock 48K target.", [
        "Open Beeper effects and select or create an effect.",
        "Adjust pitch, timing and noise, audition a short change, then compare it with the previous sound.",
        "Export the effect for your project and test it alongside the game."]),
    CUES => ("Share instruments across game music cues", "music cue bank title stage loop game over fcues shared instrument", "A cue bank lets several tunes use the same instruments.", [
        "Open Cues and choose Create bank from this song. Give the current cue a name and use Add cue for the next piece.",
        "Switch cues with the cue selector and audition each one after editing a shared instrument.",
        "Use in game… connects the editable bank to the game build. Save bank… also writes a standalone .fcues file."]),
    MUSIC_EXPORT => ("Save a tune and use it in a project", "music PT3 save reopen export player AY WAV tape MIDI", "Keep the editable song as well as any audio you render.", [
        "Use .pt3… to write the current song. For multiple cues with shared instruments, use Save bank… in Cues.",
        "Use Open… to reopen the saved file and play the same position to check the result.",
        "Use Export for player source, a playable tape or WAV audio, according to what the game or listener needs."]),
    COMPOSE => ("Audition a co-composer proposal", "music AI prompt algorithmic compose phrase regenerate discard apply", "Audition the draft before applying it to the tracker.", [
        "Choose Tools → Music → Co-composer. Describe the mood, rhythm or phrase in its prompt field.",
        "Select the generator and produce a draft. Audition the proposed phrase against the current song.",
        "Discard it to try another draft, or apply the one you want and inspect its notes in the tracker."]),
    CONVERT => ("Convert a picture to a Spectrum screen", "graphics converter PNG JPEG GIF SCR dithering 8×8 clash attributes", "Check the full-size Spectrum preview around cell boundaries before saving.", [
        "Choose Tools → Graphics → Image converter, then Open picture… and select the source image.",
        "Adjust the conversion while comparing the source and the Spectrum colours. On the classic ULA each 8×8 cell shares its ink and paper.",
        "Choose Send to the emulator for an in-machine check, or Save .scr… to keep the screen."]),
    SPRITES => ("Draw and export a masked sprite", "graphics paint transparent mask sprite frame export Kit", "Preview the mask over a contrasting background to spot opaque corners.", [
        "Choose Tools → Graphics → Sprites and choose the sprite you want to edit.",
        "Paint its visible pixels and edit its mask. Inspect the edges against the background.",
        "Choose Export and the format your project uses. Keep an editable asset for revisions."]),
    ANIM => ("Animate a sprite and retain its timing", "graphics Aseprite atlas JSON animation frame duration hold trim pivot hotspot tags PNG", "Unequal frame holds can give a walk a planted foot and a quick passing pose.", [
        "In Tools → Graphics → Asset editor, open a .zxa or .anim document. Choose Import… → Aseprite animation… and pick the atlas JSON with its companion PNG.",
        "Review the import before applying it. Inspect the frame order, holds and alignment while the animation plays.",
        "Save and reopen the asset. Export the version your game uses and check the animation at game size."]),
    TILES => ("Cut a reusable tile set", "graphics tiles cutter sheet atlas image duplicate map", "Set the cell size to match the source sheet before cutting tiles.", [
        "Choose Tools → Graphics → Tiles and load the source picture.",
        "Choose the tile dimensions and inspect the set, especially repeated tiles and cell boundaries.",
        "Export the tile data and map you need. Use the room editor for an editable game layout."]),
    ROOMS => ("Bring a Tiled room into the game", "graphics Tiled TMJ TSJ map import tileset objects entities exits rooms spawn play", "An editable map retains tiles and object positions, so test both after import.", [
        "In Tools → Graphics → Asset editor, open a .zxa or .anim document and choose Import… → Tiled room…. Keep its external tileset and image beside it at the paths recorded by Tiled.",
        "Review the preview and any unsupported features before applying. Inspect empty cells, the player start and exits.",
        "Save and reopen the asset, then use Play from here in the room editor to check the placement."]),
    FONT => ("Edit a Spectrum character font", "graphics UDG CHARS font glyph typeface character bitmap", "Test several neighbouring letters together to check their spacing.", [
        "Choose Tools → Graphics → Font. Start with a font file or import an image of the glyphs.",
        "Select a character, paint its 8×8 pixels and review the text preview.",
        "Export the font data and point the game at the exported table."]),
    CLASH => ("Inspect pixels and colour clash", "graphics pixel art palette ink paper flash bright clash attribute cell", "One bright flag and one ink/paper pair apply to a whole classic Spectrum cell.", [
        "Open the picture or sprite in the Graphics Editor, zoom in, and inspect its 8×8 attribute cells.",
        "Adjust ink and paper for the cell, then edit the pixels that choose between them.",
        "Check the result at actual size and compare adjacent animation frames for colour changes."]),
    GRAPHICS_EXPORT => ("Export a graphics asset", "graphics asset assembly binary masked preshifted sprite tiles font export", "The export options determine both memory use and the code needed to draw an asset.", [
        "Open the asset's Export control. Select the format expected by the drawing routine.",
        "Choose the label and inspect data order, mask and shift variants where available.",
        "Save the output, include it in your project, then Build & Run to check size, colours and placement."]),
    EDITOR => ("Edit game source and navigate an error", "editor assembler compiler BASIC C asm errors hover completion build", "Hover an underlined expression for its diagnostic.", [
        "Select a source file in Project → Files. The Editor opens it in a tab.",
        "Hover a Kit routine or symbol for context. Use its definition to inspect the implementation.",
        "Build the project and select an error in Build output to jump to the reported line."]),
    TEST => ("Reproduce a failing game test", "project tests debugger fixture run routine registers RAM budget assertion debug this test", "Inspect a test's expected registers, memory and timing alongside its failure.", [
        "Open Tests in the Project tab and run the suite. Expand the failing result.",
        "Choose Debug this test to stop at the routine entry with the fixture loaded.",
        "Step or continue from that state, and compare the result with the failed assertion."]),
    DEBUG => ("Trace a wrong pixel or colour", "debugger source who drew this pixel who coloured this cell bitmap attribute watchpoint time travel last writer", "A bitmap byte and its colour attribute can come from different instructions.", [
        "Run the program with rewind available, then pause when the wrong graphic is visible.",
        "Use the picture's context menu to investigate the pixel or its cell colour.",
        "Inspect the writer and its source when available. A write predating the retained history may have no result."]),
    MEMORY => ("Inspect memory and banks", "memory graphics RAM HEX address paging 128K ROM budget", "On the 128K, the address and selected bank together identify the bytes at 0xC000.", [
        "Pause at the point of interest and open Memory or Memory graphics.",
        "Navigate to the address and check the currently paged bank before interpreting bytes.",
        "Use Memory budget to inspect allocations and Time travel if you need the writer of a byte."]),
    PERF => ("Check a frame's time budget", "performance profiler frame budget timing T-states contention interrupt 50 fps", "Measure on the target model with the scene and input that trigger the slowdown.", [
        "Run the scene and open the performance tools. Inspect the frame timeline for the costly interval.",
        "Use the profiler and source information to locate the routine doing the work.",
        "Replay the same workload after the change and compare worst frames as well as typical ones."]),
    HISTORY => ("Find an earlier change in memory", "rewind time travel history replay who wrote byte last writes", "History can only search the frames the session retained.", [
        "Enable rewind and run through the behaviour you want to investigate.",
        "Pause and open Time travel. Set the byte address and select a write search.",
        "Inspect the result before taking over from the past, which creates a different execution path."]),
    TAPE => ("Load and inspect a tape", "tape TAP TZX real signal PLAY blocks fast loader pulse EAR", "For a custom loader, try the tape's real signal and allow time for it to run.", [
        "Open the tape and check the selected Spectrum model. Use the Tape panel to see its block list.",
        "Start the loader and use Tape → Play if the tape motor needs starting.",
        "Rewind to repeat the load. Selecting a different block changes where playback begins."]),
    DISK => ("Keep a Beta disk's track data", "beta 128 TR-DOS FDI UDI deleted sector image save TRD export disk eject modified", "Save UDI keeps the mounted track layout. Export TRD produces standard sector data.", [
        "Attach a Beta 128 with your TR-DOS ROM in Machine → Hardware. Insert the disk into the intended drive.",
        "Use Save UDI… for a working copy that preserves the mounted track data. Choose Export TRD… when you need standard 256-byte sectors.",
        "If a save fails, keep the disk mounted and retry. Save before ejecting if you want to keep the changes."]),
    HARDWARE => ("Set up a Spectrum peripheral", "hardware machine model DivMMC IF1 Interface 1 microdrive cartridge printer firmware SD card ROM", "Choose the intended machine first and supply any firmware the interface requires.", [
        "Open Machine → Hardware and select the interface. Check its media type and any ROM requirements.",
        "Attach or enable it, then insert the image into the intended drive or slot.",
        "Save modified media before detaching hardware, changing the machine or quitting."]),
    SETTINGS => ("Find a setting and recover the layout", "settings preferences default studio layout reset text size restore", "Use View → Reset layout if a dock or editor has been moved out of sight.", [
        "Open File → Settings and search for the behaviour you want to change.",
        "Check whether the setting applies to this game or to the defaults.",
        "Use View to adjust text size or reset the docks. Right-click a tab header to move it to another dock."]),
    OPERATOR => ("Operate Ferrite as an AI assistant", "agent operator guide host guest MCP tools provider CLI machine workflow", "The operator guide is available inside Studio and through the local MCP server.", [
        "Open Help → Documentation and choose Studio and Spectrum. Read the Ferrite AI operator guide for the differences between the host, the game project and the guest.",
        "In a tool-enabled Designer session, call project_info, then search read_manual for a subject or Kit symbol. Find specialist operations with find_tools. Use screenshot for the guest or attach the current Studio window for studio_view.",
        "Follow the project learning loop to build and play Candle Census, or the host learning loop to drive the Studio and verify the visible result."]),
    DESIGNER => ("Review an AI proposal", "AI designer Gemini CLI Google login Ollama LM Studio llama.cpp local model credentials provider CLI prompt proposal context screenshot patch apply review", "Read the proposed changes and their cost before applying them.", [
        "Open the project before starting the AI designer so the request has the right game context.",
        "Choose Brain. For Ollama, LM Studio or llama.cpp, start the local server and choose Find models, or type the tool-calling model ID. For Gemini CLI, sign in with Google in the gemini terminal app and select Gemini CLI in Brain. For a hosted API, expand API key.",
        "Ask which machine and source file the project uses. The Designer can read the manifest and Ferrite manual. Enable Model accepts images for a vision model.",
        "Inspect the proposal, accept or reject it, and build and run the result."]),
    PLAYTEST => ("Run a repeatable playtest", "playtest robot steered input game test replay report", "Repeat the same inputs on the same machine when comparing two builds.", [
        "Load the project or build and select the intended Spectrum model.",
        "Open Playtest and choose the scenario, controls and duration.",
        "Inspect the report and reproduce any failure at the frame where it first appears."]),
    LEARN => ("Learn the Spectrum step by step", "learn beginner tutorial lessons BASIC three ways Z80 debugger", "Each lesson in Help → Learn checks the result on the emulated machine.", [
        "Open Help → Learn (lessons) and choose a lesson.",
        "Try its steps on the Spectrum and use the lesson's check to see what remains.",
        "Open One line, three ways to compare how ROM BASIC and the compilers execute a small example."]),
    NET => ("Start a netplay session", "netplay host join network rollback remote two players", "Agree on the game, machine and controller assignment before playing.", [
        "Open the game locally and configure its controls.",
        "Open Tools → Netplay, choose whether to host or join and use the address supplied by the host.",
        "Watch the session status. The host controls loading and machine resets during connected play."]),
    CHEATS => ("Apply a game cheat", "cheat POK poke memory infinite lives trainer", "Check that the cheat belongs to the same game and edition.", [
        "Load the game and open Cheats. A matching .pok file beside the game can load automatically.",
        "Select the effect, entering a value if the trainer requests one.",
        "Check the result in the game. Use a prior snapshot or reload for an independent comparison."]),
    MESSAGES => ("Read a notification again", "messages history error warning toast build output diagnosis", "The Messages panel keeps the details after a notification disappears.", [
        "Open Messages and find the entry for the last operation.",
        "Read the detailed error and use its offered action where available.",
        "For a compiler error, open Build output to navigate to the source."]),
}
pub(in crate::ui) fn for_tab(tab: TabId) -> Task {
    use TabId::*;
    match tab {
        Project => PROJECT,
        Output | Assembler => EDITOR,
        Library | Instructions => LIBRARY,
        Controls | Keys => PLAY,
        Designer => DESIGNER,
        Debugger | Trace | Source => DEBUG,
        Memory | Graphics | MemBudget => MEMORY,
        Profiler | Budget | Stats => PERF,
        SoundChip => SCOPES,
        Tracker => TRACKER,
        PianoRoll => ROLL,
        Piano => PIANO,
        Machines => MACHINES,
        Scopes => SCOPES,
        Samples => SAMPLE,
        Ornaments => ORNAMENT,
        BeeperEffects => BEEPER,
        MusicExport => MUSIC_EXPORT,
        Cues => CUES,
        Composer => COMPOSE,
        SignalMonitors => SCOPES,
        ImageConverter => CONVERT,
        Sprites => SPRITES,
        AssetEditor => ANIM,
        Tiles => TILES,
        Font => FONT,
        Studio => ANIM,
        Export => GRAPHICS_EXPORT,
        SpriteImport => SPRITES,
        Music => TRACKER,
        Tape => TAPE,
        Cheats => CHEATS,
        Netplay => NET,
        Beta => DISK,
        Hardware | Divmmc | If1 | Printer => HARDWARE,
        Messages => MESSAGES,
        History => HISTORY,
        Learn | ThreeWays | About => LEARN,
        Settings => SETTINGS,
        Playtest => PLAYTEST,
        Unknown => WORKSPACE,
    }
}
