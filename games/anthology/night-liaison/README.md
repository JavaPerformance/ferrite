# Night Liaison

You have until dawn to route eight mail calls from a six-line telephone exchange. Two callers ring at once. Each gives a one-, two- or three-pulse code for its train. The number beside the handset also shows that code when playing silently.

Select the socket with **Q/A** and the train with **O/P**. An **=** connects at the socket that rang. An **X** swaps the connection within its pair, **A ↔ B**, **C ↔ D** or **E ↔ F**. Press **Space** when the requested engine is over its green platform. If an engine is elsewhere, wait for its next passage. Three wrong connections or expired calls close the exchange. **R** restarts and **M** toggles the beeper.

A bare 48K C project with its display and beeper driver in the adjacent `bare48` folder. Open `ferrite-game.toml` and choose **Build & Run**. The `callers` and `orders` tables in `main.c` determine the initial call sequence. The Project tests show how a crossed line chooses the other socket in its pair.
