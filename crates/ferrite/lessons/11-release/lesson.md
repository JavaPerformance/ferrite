+++
title   = "Releasing your game"
summary = "Name it, sign it, and make the files to share: tape, disk, and a README."
order   = 11
open    = "ferrite-game.toml"
+++
# Releasing your game

A game is finished when other people can load it. The **Release** button
(the Project tab, or the command palette: *Release*) builds every
format at once into a dated folder, `release/<date>/`: a tape with a
fast loader, a plain tape, a WAV file to play into a real Spectrum, disk
images and a README. Then it loads each one on the machines your game
runs on, as a player would, and reports what it saw.

Before releasing, tell the world what the game is and who made it. That
is in `ferrite-game.toml`, the project's manifest (open now):

**Your turn.**

1. Set `title` to your game's name (what the loading screen and the
   README say) and `author` to your name.
2. Check `models`: this game runs on `["48k", "128k"]`.
3. Press **Release** and read the report: every check should say ok.

Then Check here. That is the end of the series: you have made, tested,
measured, debugged and released a Spectrum program. The templates (Help
> Start page > Make a game) are good starting points for the next one.
