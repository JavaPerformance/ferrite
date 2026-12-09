# Shingle Treaty

**128K · C and the Game Kit · turn-based.** Four boats are trying to reach the central quay. All four need a clear approach on two consecutive tides before a storm arrives in twelve tides. You have six reusable breakwaters.

Press **Space** to open the chart. Tap **O/P** and **Q/A** to move the coloured survey square. Press **Space** to build on the selected cell. Press it again to lift the stone and return it to stock. A successful action advances a tide. On the central line of anchors, Space waits for the next tide. An invalid placement costs nothing.

Each fairway runs from a sail to the central quay. Its gold shoal needs shelter. Put a wall immediately above or below the shoal. Leave the fairway itself clear. Reefs, boats and the quay cannot hold a wall. The wind naturally shelters a different bay each tide. The four lamps at right turn from red crosses to green sails as the corresponding routes open. Two consecutive full sets sign the accord. Space starts another negotiation after a win or a storm.

For a first turn, build at the starting cursor directly above the upper shoal. Watch what the tide changes as well as what the stone changes. To investigate the rule, open [main.c](main.c), inspect `route_open`, and try changing one bar position in `bars`. The same chart data drives the route check and the screen.
