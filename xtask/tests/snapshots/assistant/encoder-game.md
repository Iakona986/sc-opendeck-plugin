The Game dial: the session's state (STATE: in game, paused, loading, menus, game mode), its frame rate over time (PERF), where the frame time goes and video memory (LOAD), and the link to the server (NET: ping, server frame rate, loss, data rates).

**Requires**

A deck with dials. Works without the game: it shows the link as offline. PERF, LOAD and NET need the game's debug statistics (server.game.telemetry.debug.displayinfo=1).

**Interaction**

Push: next tab. Tap a tab: pick it. On PERF and NET, turn for a 10 s, 60 s or 5 min window and tap to reset the trace. On PERF, hold the push to put the frame time first.
