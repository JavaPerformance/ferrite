# The Lost Postmark

Three letters have lost their addresses. Each has a starting station and six clues on a 16-stop railway map. For each clue, go the indicated number of stations north, east, south or west **from the previous stop**. The pictorial stamp on the clue helps confirm your destination. The highlighted station's name appears below the board.

Choose a station with **Q/A/O/P**, then press **Space** to pencil it in. **U** removes the last stop if you change your mind. Once six stops are entered, press **Space** once more to spend your last ticket and test the route. One wrong stop spends the ticket. Deliver all three letters to win. **R** restarts the route book and **M** toggles the stamp sound.

A 48K C project using the Game Kit's screen, text, input and frame routines. Open `ferrite-game.toml` and choose **Build & Run**. In `main.c`, each row of `chain` contains the start and the six stops of one letter. Try writing a new walk with horizontal or vertical legs. The directions and stamp hints follow the new walk.
