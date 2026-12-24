# Kiosk pages

A kiosk is a locked-down playback page for one space, for a wall panel or a tablet: `/kiosk/<id>?key=<key>`. It shows only the looks, overlays and effects its list names, as big buttons, and nothing else: no navigation, no editing, no context menu, text selection off. It never fires while the space is ON AIR (the buttons lock and the page shows ON AIR · LOCKED; the server refuses a press too).

## Set up

1. The KIOSKS page under SHOW (CLI `TAB 36`): add a kiosk, choose its space and items, optional release button, title, logo, colours, tile size.
2. NEW KEY (Setup PIN) shows the link once. A new key kills the old link; REVOKE locks the kiosk out. Keys are kept as hashes beside the show (`<show>.access.json`), never in the show file, which can be downloaded.
3. Open the link on the device.

## EXTENDED mode

For a tablet or phone that has to pick channels and drive them, not just fire looks. **Off by default**: a kiosk is plain until EXTENDED is ticked in SETUP > KIOSKS (show file: `"extended": true` on the kiosk). Existing kiosks stay locked down.

**What it may touch (allow-list).** Only the groups (`groups`), channels (`fixtures`) and palettes (`palettes`) ticked on that kiosk, all in the kiosk's space. A group reaches its members, nested groups included. The server checks every request against the list; anything else answers NOT ON THIS KIOSK. The list never widens by itself: adding a channel to a group in the show does reach the kiosk through that group, so list channels singly when that matters.

**What the screen shows.** GROUPS and CHANNELS tiles (tap to select, several at once, check mark when selected), then CONTROL: INTENSITY and COLOUR sliders, each with a big − / + (5 points) for KVM and touch, PALETTES buttons and RELEASE. MAN on a tile means that group or channel is held on MANUAL. The INTENSITY slider starts at the selection's current level; moving it shows ▲ UP (blue) or ▼ DOWN (amber) against that level.

**Where the changes land.** The MANUAL layer, through the engine's normal `set` and `clear` (the same ones the command line uses), logged as `KIOSK <name>`. A look taken in the space releases MANUAL as the space is set to (`manual on take`). RELEASE clears the selected channels (or everything this kiosk may touch when none is selected) over 1 s; it never clears channels outside the allow-list. The kiosk shares the MANUAL layer with the operator, so a kiosk set on a channel the operator already holds replaces that value.

**COLOUR and WHITE.** Two sliders. COLOUR 0 to 100 is a position round the colour wheel (hue = value x 3.6 degrees, full saturation) on fixtures that have hue (RGB and other emitter fixtures); if nothing selected has hue the server answers NO COLOUR IN SELECTION. WHITE sets colour temperature on fixtures that have CCT, and follows a per-kiosk switch in SETUP > KIOSKS (`"whiteMode"` in the show file): **KELVIN** (default) is 2700 to 6500 K in steps of 100; **WARM-COOL** is 0 (2700 K) to 100 (6500 K), mixed in mireds. Out-of-range values are refused (WHITE 2700 TO 6500 K / WHITE 0 TO 100). Tints and fixed looks come from PALETTES, applied as a reference to the show's palette like `CP n` on the command line.

**Safety.** Same as a plain kiosk: needs the kiosk key, locked when the space is ON AIR (the server refuses too), refused through the normal path when the engine is a follower (it forwards to the leader like any other control), and no editing, patch or other spaces. The kiosk is a locked surface with no command line, by design; the operator console still sees every kiosk change in the command log.

## Full screen and keeping it that way

| Device | How |
| --- | --- |
| Windows or Linux PC | Edge: `msedge --kiosk "http://qlx:8080/kiosk/desk?key=..." --edge-kiosk-type=fullscreen`; Chrome: `chrome --kiosk "<url>"`. Put it in the Startup folder. |
| iPad | Safari > Share > Add to Home Screen (the page installs as its own app and opens the kiosk, key included in its start address); Settings > Accessibility > Guided Access to lock it in. |
| Android tablet | Chrome > Install app, then Screen pinning. |
| Wall display with a PC | Windows Assigned Access (kiosk) with the Edge command above. |

The page asks the browser to keep the screen awake. When the controller does not answer it shows NO LINK TO THE LIGHTING CONTROLLER · RETRYING and locks the buttons until it does. A revoked link answers "THIS KIOSK IS NOT SET UP: ASK FOR A NEW LINK".

On a failover pair, point kiosks at the pair's shared address, or open both copies' links (the key is per copy's access file, so make the key on the copy the kiosk uses).

## Tested

`look::server_tests::kiosk_keys_state_fire_and_lockouts`: no key closed, wrong key 403, state, fire, toggle overlays, items not on the list refused, release only when enabled, ON AIR refusal, new key kills the old link, revoke, names starting with `_`. `look::server_tests::kiosk_extended_mode_allow_list_manual_layer_and_lockouts`: off by default, state, intensity/colour/palette onto MANUAL, allow-list refusals (other group, channel, palette, nested group), ranges, empty selection, release, wrong key, ON AIR. The page itself (kiosk.html) has no automated test; the extended panel was exercised once in headless Chromium.

## KIOSK mode (app window)

Corner button KIOSK (bottom right of every panel page, not hover-only) puts the window full screen with no frame. While on, the button reads EXIT KIOSK and is large. Ctrl+Alt+K toggles; F11 too in the desktop app. Not on phones.

`QLX.exe --kiosk` (or `QLX_KIOSK=1`) starts full screen. Nothing is kept: the next start is a normal window unless started with the flag again. In a browser the button uses the browser's full screen (needs a click; Escape leaves). Window only: the panel keeps its pages, PIN and ON AIR rules.

Not built: a launch flag that opens a kiosk link (`/kiosk/<id>?key=`) in the app window. Use the browser commands above.
