# Command line

Every page has the command bar (bottom). Typing anywhere goes to it, and every click selection is posted there as text and parsed like typed input. The parser is `crates/qlx-cli`; this file is generated from `crates/qlx-cli/data/cli.json`. In the panel: `F1` or `?` for help, `<command> ?` for one command, `/help` for the full page.

Words are case-insensitive. Run a line with Enter. `!` after a command skips its confirmation (`RECORD GROUP 1!`).

## Page jump

`TAB n` opens page *n* (number shown on the tab). `TAB` alone goes back to the last page. `PAGE name` opens by name, e.g. `PAGE SETTINGS SYSTEM FAILOVER`; a whole page name alone also works (`FAILOVER`, `GROUPS`; `TALENT` and `FX` need `PAGE`). `GO` is TAKE, not a page jump; `BACK` is the cue command.

| TAB | Page |
|---|---|
| 1 | **RUN**: 11 PLAYBACK, 12 STAGE |
| 2 | **EDIT**: 21 PROGRAMMER, 22 LOOKS, 23 STAGE, 24 TALENT, 25 GROUPS, 26 PALETTES, 27 FX |
| 3 | **SHOW**: 31 SHOW FILE, 32 CONFIG, 33 TRIGGERS, 34 TSL, 35 PATCH, 36 KIOSKS, 37 DECKS |
| 4 | **SYSTEM**: 41 SETUP, 42 OUTPUTS, 43 FAILOVER, 44 STORAGE, 45 PATHS |
| 5 | **USER**: 51 PREFERENCES |

Pages with no number (open by name): DIAGNOSTICS, ABOUT, LABS.

## Commands

### Select

```
CH n [THRU n]   or just n, n-n
CH n THRU THRU   or n TT   (n through the highest channel)
GROUP n | GROUP name
FIX id
u/a   (universe/address)
item + item - item
```

| Line | Does |
|---|---|
| `GROUP keys` | select the keys group |
| `101 THRU 110` | channels 101 to 110 |
| `1 TT` | channel 1 through the highest channel in the show |
| `+ FIX fill` | add the fill to the selection |
| `- 105` | take 105 out of the selection |
| `2/33` | whatever is patched at universe 2 address 33 |

THRU THRU, or TT, runs from the channel you named to the highest channel number recorded in the show. Numbers with no fixture are skipped. The selection stays until CLEAR or a new selection. A line that starts with + or - edits it. On a grid: click selects one, Ctrl+click toggles, Shift+click selects from the last click through this one. ONE, ADD and THRU do the same on a touch screen.

### Set levels and colour

```
[selection] AT level | FULL | OUT
[selection] AT [TIME t]   (no level: take it out of the layer)
level: 0-100 (absolute), +n/-n (percentage points), +n%/-n% (proportional), AT / n (scale to n% of each fixture’s current level)
[selection] param value   (CCT TINT HUE SAT RED GREEN BLUE WHITE AMBER LIME STROBE)
[selection] XY x y   (CIE 1931; each fixture makes the nearest it can)
... TIME t
```

| Line | Does |
|---|---|
| `GROUP keys AT 70` | keys to 70% |
| `1 TT AT 50!` | over 50 channels asks first; ! answers yes |
| `AT +10` | add 10 percentage points: 40% becomes 50% |
| `AT / 50` | scale each fixture to 50% of its own level (Eos AT /) |
| `CH 101 A /50` | channel 101 to half its current level (A keypad, slash glued) |
| `AT +10%` | raise each fixture by 10% of its own level: 40% becomes 44% |
| `AT -10%` | lower each fixture by 10% of its own level: 40% becomes 36% |
| `101 FULL` | channel 101 to full |
| `CCT 5600` | selection to 5600 K |
| `GROUP keys AT 80 CCT 3200 TIME 3` | level and colour in 3 seconds |
| `GROUP keys XY 0.3127 0.329` | D65 white as CIE xy |
| `GROUP keys AT` | take the keys out of the layer (Eos AT ENTER); the panel asks for Enter twice |
| `GROUP keys AT TIME 3` | the keys fade to what is underneath in 3 seconds, then leave the layer |

EDIT types into the PROGRAMMER (reaches stage only while the space is off air). RUN types into MANUAL (live). Proportional intensity uses each fixture’s current level in that layer, before masters and FX; zero stays zero and results clamp to 0–100%. In Library, AT changes the programmer, not stored levels.

### Palettes

```
[selection] CP n | IP n | PRESET n (PR n)
[selection] PALETTE name
param CP n   (just that parameter)
```

| Line | Does |
|---|---|
| `GROUP keys CP 5` | colour palette 5 on the keys |
| `PALETTE key-day` | a named palette |
| `HUE CP 3` | only the hue from CP 3 |

CP = colour, IP = intensity, PRESET (PR) = all parameters. Looks keep the reference, so updating a palette updates every look that uses it.

### Record and update

```
RECORD LOOK name [STAGE] [REPLACE]
RECORD OVERLAY name | FX name [WAVE|CHASE|RANDOM] [param]
RECORD CP n | IP n | PR n | PALETTE name | GROUP n|name
UPDATE [object] [PALETTE | ONLY]
RECORD SAFE [REPLACE] | UPDATE SAFE
```

| Line | Does |
|---|---|
| `RECORD LOOK day` | the programmer into look DAY |
| `RECORD LOOK day STAGE` | what is on stage now, programmer included |
| `RECORD GROUP keys` | the selection as group KEYS |
| `RECORD GROUP 999 LABEL Test groups` | record and name it in one line (LABEL goes last) |
| `RECORD GROUP 1!` | replace group 1 without asking |
| `UPDATE` | the open look from the programmer |
| `UPDATE!` | over a palette: change the palette without asking |
| `RECORD FX pulse WAVE` | an intensity wave on the selection |
| `TAKE REC 5`, `TAKE REC intro` | play a recording; `RELEASE REC [name]` lets it go (`!!` cuts) |
| `RECORD SAFE` | the programmer as this space's work lights (WORK LIGHTS button) |
| `UPDATE SAFE` | add the programmer to the work lights |

Looks, overlays and FX recorded by name get an available number in their space. Record by number to pick one. Recording over something that exists asks REPLACE? first; UPDATE over palette values asks PALETTE or THIS LOOK ONLY. End the line with ! to skip the question and take the first answer (REPLACE, PALETTE), or tap an answer on the bar.

### Looks: take, back, release

```
TAKE [LOOK] name [TIME t]
BACK [ALL] [TIME t]
RELEASE [ALL]   (back to HOME)
```

| Line | Does |
|---|---|
| `TAKE LOOK day` | take look DAY by name |
| `TAKE LOOK 12` | take look 12 in the bar's space |
| `TAKE night TIME 5` | in 5 seconds |
| `BACK` | undo the last TAKE |
| `RELEASE` | release to HOME |

A TAKE clears MANUAL unless the space keeps it. TAKE, BACK and RELEASE end every running effect over the look's fade; `!!` (`TAKE 3!!`, `BACK!!`, `RELEASE!!`) cuts them.

### Overlays and hits

```
TAKE OVERLAY name
RELEASE OVERLAY name
OVERLAY name field...
```

| Line | Does |
|---|---|
| `TAKE OVERLAY bg-red` | bring an overlay in |
| `RELEASE OVERLAY bg-red` | take it out |
| `OVERLAY goal HIT 2 RETRIGGER STACK` | make GOAL a 2 s hit that stacks |

Overlay fields: PRIORITY n, LTP, HTP, IN t, OUT t, EXCLUSIVE [name], HIT [hold], RETRIGGER RESTART|IGNORE|STACK, LABEL text.

### Effects

`RECORD FX` makes a PULSE (WAVE), CHASE or RANDOM. COLOUR WAVE, COLOUR PUNCH, FIRE, FLICKER, LIGHTNING and TV are made on the BUS page; from the line they take the common fields only (SPREAD, ORDER, IN, OUT, PRIORITY, DURATION, EXCLUSIVE, speed, LABEL).

```
TAKE FX name
RELEASE FX
RELEASE FX name
STOP ALL FX
STOP FX
STOP FX name
STOP ALL FX!   (cut home space now)
STOP ALL FX!!  (cut every space now)
RATE FX name n | BPM n | PERIOD t | RESET   (n = Hz)
FX name field...
```

| Line | Does |
|---|---|
| `TAKE FX pulse` | start PULSE |
| `RATE FX pulse BPM 90` | run it at 90 BPM |
| `RELEASE FX` | stop every effect in the space (uses each FX OUT time) |
| `STOP ALL FX!` | cut every FX in this studio now |
| `STOP ALL FX!!` | cut FX in every studio now |
| `FX pulse SHAPE SQUARE SPREAD 50` | change its shape and spread |

RELEASE FX / STOP FX / STOP ALL FX stop effects in the home space (OUT fade). ! cuts that space immediately (no fade). !! cuts every space. The panel STOP ALL FX button cuts the board’s space. EFFECT/EFFECTS are accepted as FX. FX fields: WAVE CHASE RANDOM, PARAM p, SHAPE SINE|TRIANGLE|SQUARE|RAMP|SAW, LOW n, HIGH n, SIZE n, RATE n, BPM n, PERIOD t, SPREAD n, ORDER, DIRECTION, FADE n, SMOOTH n, SEED n, IN t, OUT t, PRIORITY n, DURATION t, LOOP, EXCLUSIVE, STEPS ..., LABEL text.

### Pages: TAB n, PAGE name

```
TAB n   (n = the number shown on the tab)
TAB   (nothing after: the last page)
PAGE name   |   PAGE [SETTINGS] [SHOW | SYSTEM | USER] name
name   (a whole page name alone: FAILOVER, GROUPS; TALENT and FX need PAGE)
```

| Line | Does |
|---|---|
| `TAB 43` | SETTINGS > SYSTEM > FAILOVER |
| `TAB 4` | SETTINGS > SYSTEM, the last tab used there |
| `TAB` | back to the page before this one |
| `PAGE FAIL` | FAILOVER (a start of the name is enough) |
| `PAGE SETTINGS SYSTEM SETUP` | the full path |
| `GROUPS` | EDIT > GROUPS |
| `SACN` | DIAGNOSTICS > sACN (`PAGE DIAGNOSTICS LOG`, `PAGE LOG`: the trigger log) |

Numbers: 1 RUN (11 PLAYBACK, 12 STAGE), 2 EDIT (21 PROGRAMMER, 22 LOOKS, 23 STAGE, 24 TALENT, 25 GROUPS, 26 PALETTES, 27 FX), 3 SHOW (31-37: SHOW FILE, CONFIG, TRIGGERS, TSL, PATCH, KIOSKS, DECKS), 4 SYSTEM (41 SETUP, 42 OUTPUTS, 43 FAILOVER, 44 STORAGE, 45 PATHS), 5 USER (51 PREFERENCES). While TAB or PAGE is on the line, each page it could mean is a chip with its number: Tab or Up / Down highlight one, Enter puts it on the line, Enter again jumps. A start of a name that fits more than one page lists them when Enter is pressed too: pick with TAB n. A page name in the mode you are in wins. A page jump keeps the selection and the open look. BACK is the cue command; the last page is TAB alone.

### SAFE, GM, blackout, on air

```
SAFE [ALL] [OFF]   (PANIC = SAFE)
GM [ALL] level [TIME t]
BLACKOUT [ALL] [OFF]
ONAIR [ALL] [OFF]
```

| Line | Does |
|---|---|
| `SAFE` | the work look on this space |
| `SAFE ALL OFF` | SAFE off everywhere |
| `GM 80 TIME 2` | grand master to 80% in 2 s |
| `ONAIR` | mark the space on air |

SAFE stops every effect and closes strobe. Levels and colour come from the work look only where it has values: set them with RECORD SAFE, or in Setup > Config. While a space is on air the PROGRAMMER stays off stage.

### Clear, delete, copy, move, label

```
CLEAR [PROGRAMMER | MANUAL] [ALL]
RESTORE PROGRAMMER [ALL] | DISCARD PROGRAMMER [ALL]   (parked at start)
RESET STATE   (Setup PIN; asks first)
TEST FAILOVER [seconds]   (paired; Setup PIN; asks first; not while ON AIR)
DELETE object
COPY object TO name | n [REPLACE]
MOVE object TO n [REPLACE]
LABEL object text
GROUP n LABEL text
LABEL text   (the selected group, or the open look)
DELETE CHANNEL ref   (from the open look or overlay, not patch)
LOOK or OVERLAY ref CHANNEL id AT level | REMOVE
```

| Line | Does |
|---|---|
| `CLEAR` | clear the layer you are typing into, this space |
| `CLEAR MANUAL` | drop MANUAL |
| `CLEAR PROGRAMMER ALL` | empty the programmer in every space |
| `RESTORE PROGRAMMER ALL` | parked programmer back on, every space |
| `DISCARD PROGRAMMER ALL` | drop the parked programmer |
| `RESET STATE` | all spaces to home; old state copied to <show>.state-history |
| `TEST FAILOVER 10` | the other copy leads for 10 s with real output, then hands back |
| `COPY LOOK day TO day2` | copy a look |
| `C CP200 TO 210` | copy CP 200 to CP 210 |
| `MV CP200 TO 205` | renumber CP 200 as CP 205 |
| `MOVE G5 TO 6 REPLACE` | renumber, overwriting group 6 |
| `LABEL LOOK day Day interview` | rename it |
| `GROUP 999 LABEL Test groups` | name group 999 |
| `G999 L Test groups` | the same, Eos keypad style (L = LABEL) |

LOOK, OVERLAY and FX accept a name or number; numbers are scoped to one kind and space. Quote a name with spaces. The LABEL text is the rest of the line, as typed. MOVE keeps the item ID; a taken number needs REPLACE.

### Place on the STAGE plan (EDIT)

```
[selection] PLACE x y   (one fixture, x y 0-100 % of the plan)
[selection] PLACE OFF   (off the plan)
```

| Line | Does |
|---|---|
| `CH 101 PLACE 40 60` | put channel 101 at 40 % across, 60 % down |
| `CH 101 THRU 110 PLACE OFF` | take 101-110 off the plan |
| `CH 5 PLACE 50 50` | channel 5 to the middle of the plan |

Same edit as STAGE > PLACE. 0 0 is the top left; the camera side is at the bottom. EDIT only.

### Talent positions (EDIT > TALENT > POSITIONS)

```
POSITION name [KEY group] [FILL group] [BACK group] [SIDE group]   (NONE clears one)
LABEL POSITION name newname
DELETE POSITION name
IMPORT POSITIONS FROM show [SPACE name] [REPLACE]
```

| Line | Does |
|---|---|
| `POSITION Desk A KEY keys FILL fill` | a new seat, or change one |
| `POSITION Desk A BACK NONE` | no back light on it |
| `IMPORT POSITIONS FROM studio-b` | positions from a show of the shows folder |

Import matches roles to groups by name; a role with no match is left empty. Console files (Eos, grandMA) hold no talent positions.

### Undo and redo

```
UNDO   (Z, Ctrl+Z)
REDO   (Y, Ctrl+Y, Ctrl+Shift+Z)
```

| Line | Does |
|---|---|
| `UNDO` | undo the last show edit |
| `Z` | the same |
| `REDO` | put it back |

Show edits only: RECORD, UPDATE, DELETE, COPY, MOVE, LABEL, preset cells, patch, groups, palettes. Playback, SAFE and GM are not undone; BACK undoes a TAKE. 50 steps. Opening another show clears the history. A Setup edit needs the PIN to undo.

### Look fields

```
LOOK name TIME t | DELAY t | TAG word... | ARCHIVE | UNARCHIVE | LABEL text
t: 3, 3/5 (up/down), 3/, /5
LOOK name AS OVERLAY   OVERLAY name AS LOOK
```

| Line | Does |
|---|---|
| `LOOK day TIME 3/5` | 3 s up, 5 s down |
| `LOOK day TAG news am` | tag it |
| `LOOK day ARCHIVE` | off PLAYBACK buttons |
| `LOOK day LABEL Day interview` | rename it (LABEL goes last) |
| `LOOK couch AS OVERLAY` | same id, name and levels, now an overlay |
| `OVERLAY couch AS LOOK` | back again |

ARCHIVED: off PLAYBACK look buttons, deck auto fill and dials. Still runs by command, deck key, Companion, RossTalk, closures and triggers. AS: triggers, deck keys and kiosk items follow it (TAKE <-> IN). Not while up or in. A trigger that takes the overlay OUT blocks AS LOOK. Fields of the other type are kept for the move back. A look plays absolute; an overlay moves only what it holds.

### Spaces and layers

```
SPACE name   (switch the bar)
SPACE name line   (one line in another space)
PROGRAMMER line | MANUAL line
```

| Line | Does |
|---|---|
| `SPACE interview` | the bar now types into INTERVIEW |
| `SPACE greenscreen TAKE LOOK standard` | take a look in GREEN SCREEN without switching |
| `MANUAL GROUP 1 AT 50` | straight into MANUAL from EDIT |

A channel number finds that fixture in any space. The space menu is the home for TAKE, RELEASE, SAFE and a new look, and it is not shown on Patch. SPACE name still switches it, or aims one line.

## Short forms

| Typed | Same as |
|---|---|
| @, A | AT |
| T | THRU |
| TT | THRU THRU |
| F, FL | FULL |
| O | OUT |
| AF, AFL | AT FULL |
| AO | AT OUT |
| EXCEPT | - |
| = | + |
| Cn (glued), CHAN, CHANNEL | CH |
| G, GR | GROUP |
| FIXTURE | FIX |
| LK, Q | LOOK |
| OV | OVERLAY |
| PRESET | PALETTE |
| R, REC | RECORD |
| U, UPD | UPDATE |
| DEL | DELETE |
| C, CPY | COPY |
| MV | MOVE |
| L | LABEL |
| CLR | CLEAR |
| Z | UNDO |
| Y | REDO |
| GO, TK | TAKE |
| BK | BACK |
| REL | RELEASE |
| BO | BLACKOUT |
| PANIC | SAFE |
| REP | REPLACE |
| INT | INTENSITY |
| COLOR | COLOUR |
| 101T110A80 | glued keypad string |
| ?  | HELP |

## Keys

| Key | Does |
|---|---|
| F1 or ? | help (this panel) |
| command ?  or  command HELP | help for that command |
| Up / Down | move the highlight in the suggestion list when it is open; otherwise command history (last 100 lines) |
| Tab / Shift+Tab | move the highlight down / up the suggestion list; on an empty line types TAB (then a page number, Enter) |
| Enter on a highlighted suggestion | put it on the line without running it; Enter again runs the line |
| Escape | clear the line, then close help |
| Shift+Backspace | clear the command line (same as Escape / CLEAR) |
| Click / Ctrl+click / Shift+click | select one, toggle one, select the range |
| ONE / ADD / THRU | the same three, for a touch screen |
| Ctrl+Alt+F | FULL SCREEN playback on / off (Escape leaves) |
| Ctrl+Alt+= / Ctrl+Alt+- | SIZE larger / smaller: SMALL, NORMAL, LARGE (CONTROL ROOM) (panel only, this browser) |
| Ctrl+Alt+0 | SIZE back to DEFAULT (NORMAL in the desktop app, SMALL in a browser) |
| Enter | run the line (an invalid line does not send) |
| Enter on an empty line | recall the last line |
| Any letter or number | typing from anywhere goes to the command line |
| Ctrl+Z | UNDO the last show edit (Eos: Undo) |
| Ctrl+Y or Ctrl+Shift+Z | REDO |
| Delete | DELETE the palette, group or look open on the page (asks first) |
| Ctrl+S | SAVE |
| Ctrl+Shift+S | SAVE AS |
| `SAVE`, `SAVE AS`, `EXPORT`, `OPEN SHOW`, `IMPORT` | the same as the SHOW FILE buttons (panel-side; EXPORT, OPEN SHOW and IMPORT need the Setup PIN). Not in the parser, HELP or autocomplete yet. |

## Lines from other boxes

RossTalk `CMD <line>` and OSC `/qlx/cmd` run a line in RUN. Each sender type has one bar: its space and selection stay from line to line, so name both (`SPACE interview GROUP keys AT 50`). A line that fails is in the trigger log. See [OSC.md](OSC.md).
