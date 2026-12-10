# Ferrite BASIC user guide

Build a harbour tide gauge in three steps. First display a reading, then count safe crossings, then draw the water level in pixels. Each step makes a small program you can run on its own. You need a writable folder and the zxc compiler supplied with Ferrite.

## Put a tide gauge on the Spectrum

A harbour master needs to know when the water is high enough to open a gate. You can write the display in a few lines of BASIC. Then you can feed it a series of readings and check the number of safe crossings. You’ll use Ferrite BASIC, our independent implementation of the Boriel ZX BASIC dialect created by José Manuel Rodríguez de la Rosa (“Boriel”). Type the program on your computer and Ferrite will compile it to Z80 machine code for the Spectrum. [Boriel BASIC language reference](https://zxbasic.readthedocs.io/en/latest/)

Create a writable folder named `tide-gauge`. Save the following as `main.bas`. You can type the program without line numbers.

```basic
DIM level AS UByte = 6
BORDER 1
CLS
PRINT AT 0, 0; "TIDE GAUGE"
PRINT AT 2, 0; "Water level "; level
IF level >= 5 THEN
    PRINT AT 4, 0; "Gate open"
ELSE
    PRINT AT 4, 0; "Gate closed"
END IF
```

From that folder run `zxc run main.bas`. The terminal shows the emulated screen, the border value and the run result. Look for `Gate open`. Change 6 to 4 and repeat. Then try 5. If exactly five opens the gate you have checked the boundary in the requirement. To load the program normally, run `zxc main.bas` and open the resulting `main.tap` in Ferrite. Use the packaged `zxc` by its full path if your shell cannot find it.

In `PRINT AT row, column`, the first coordinate moves down the screen. The semicolon between the string and the value continues on the same line. `UByte` is an unsigned eight-bit number. The gauge needs levels from zero to nine, so this declaration also makes a useful promise to the next person reading the code.

## Run a whole tide through the gate

Replace the program with this version. `gateOpen` answers one question about a reading. `recordPass` changes the caller's counter. Separating those two jobs makes it possible to ask about the tide without accidentally recording a crossing.

```basic
FUNCTION gateOpen(level AS UByte) AS UByte
    IF level >= 5 THEN RETURN 1
    RETURN 0
END FUNCTION

SUB recordPass(BYREF count AS UInteger)
    count = count + 1
END SUB

DIM tide(0 TO 5) AS UByte => {2, 5, 7, 4, 5, 1}
DIM i AS UByte
DIM passes AS UInteger = 0
CLS
PRINT "HARBOUR LOG"
FOR i = 0 TO 5
    IF gateOpen(tide(i)) THEN
        recordPass(passes)
        PRINT i; " OPEN"
    END IF
NEXT i
PRINT "Passes "; passes
```

The open readings are at indices 1, 2 and 4. The last line should read `Passes 3`. The array declaration names both ends explicitly, and BASIC includes both ends of a `FOR` range. If you change the last bound to six without adding another reading, you have created an access outside the declared range. Store a larger running total in a `UInteger`; an eight-bit crossing count reaches 255 quickly.

Try removing `BYREF` from the declaration of `recordPass`. With this scalar parameter passed by value, the printed indices stay correct while the total stays zero. Put `BYREF` back. You now have a small working example for the common symptom “the SUB runs but my score never changes.”

## Draw the gauge in pixels

Save this separate program as `gauge.bas`. It draws a straight-sided gauge, a water line and a marker for a reading of six. A standard text dump cannot convey their shapes. Build a tape with `zxc gauge.bas` and open `gauge.tap`.

```basic
DIM level AS UByte = 6
DIM surface AS Integer
surface = 40 + level * 8
PAPER 0
INK 7
CLS
PLOT 48, 136
DRAW 0, -96
DRAW 32, 0
DRAW 0, 96
PLOT INK 5; 49, surface
DRAW INK 5; 30, 0
PRINT AT 1, 1; "TIDE "; level
```

`PLOT` selects an absolute pixel position. Each `DRAW` takes a change from the previous position. BASIC's graphics origin is at the bottom left, so the first negative displacement draws down. Change the level to 8. The water line should rise by 16 pixels while the outline stays put. The row numbering of `PRINT AT` runs in the opposite direction. Keep these two coordinate systems separate when you put a title above a picture.

## Keep the build repeatable

For Studio development place the following `ferrite-game.toml` beside the source files. Open the manifest in the Project tab and choose **Build & Run**. The command-line equivalent is `zxc build .`.

```toml
name = "tidegauge"
title = "Harbour Tide Gauge"
model = "48k"
source = "main.bas"
formats = ["tap"]

[basic]
array_base = 0
string_base = 0
explicit = true
strict = true
fallback = "none"
```

This builds the harbour log. Change `source` to `"gauge.bas"` to build the picture instead. Both builds write `build/tidegauge.tap`. The associated `.fdbg` belongs to that particular build. Explicit declarations help catch a misspelt score variable. Strict typing makes a declaration state what it stores. Setting the fallback to `none` here makes the workshop independent of a separate Boriel compiler installation.

Open `main.bas` in the Editor and break on the addition inside `recordPass`. Inspect the counter on successive stops and step back to the caller. You should see it progress from zero to three. For longer games, keep a fixed-input version of each rule like this log so you can reproduce a fault without having to play through to it.

## Bring an existing BASIC program across

Start with a short, complete section that produces a visible result. Preserve the original program and its sample input. A tokenized Spectrum tape needs to be listed or exported to text before it can be used as a `.bas` source file. Give the source to `zxc check --compat main.bas` and read where each message points. Some features accepted by Ferrite are extensions when sharing code with Boriel.

If your listing assumes that the first character of a string is one, try `zxc run --sinclair main.bas` and check a known slice. If the problem is confined to a library's indices, explicit array bounds or the appropriate base option can preserve the rest of your project. Check the top and bottom of any graphics display separately. Sinclair mode also changes the available pixel height and drawing behaviour.

Add one dependency at a time. Keep the first screen, score and border from a known input as checkpoints. For a Kit game, start with the BASIC Kit demo and its generated `kit.bas` declarations. Its `moveShip` routine is a working example of a typed sprite record passed by reference.

## Diagnose a BASIC game

| Observation | What to try |
| --- | --- |
| `zxc run` times out | Check for a loop waiting for a real key or a program that runs forever. Use a fixed list of events for a terminal test and use the emulator window for play. |
| The second half of a sentence moves to the next row | Inspect the separators and the number of columns already printed. Semicolon continues, and the display wraps after column 31. |
| A table is shifted by one entry | Write the lower and upper bounds explicitly. Check `array_base` and `string_base` separately. |
| A negative movement appears as a large positive value | Use a signed `Byte` or `Integer` for the change and inspect an intermediate value before storing the final coordinate. |
| A project compiles in the Studio but a loose file cannot find a Kit include | Build the project directory. The manifest selects the modules and generates the headers used by that game. |
