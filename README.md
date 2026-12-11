# Highfleet QOL

Simple mod with various QOL features.
It is intended to be used with the [Highfleet Modloader](https://github.com/logdot/Highfleet-Modloader).

QOL requires a Highfleet Modloader build with the shared Patchy service.
Use the QOL build that matches your Steam executable (1.151 or 1.163).
On unsupported versions or externally patched executables, QOL warns and still attempts to initialize.

## Building from source

Initialize the `highfleet-rs` submodule before building with Cargo.
For a fresh clone, use `git clone --recurse-submodules https://github.com/logdot/highfleet-qol.git`.
For an existing checkout, use `git submodule update --init --recursive`.
Cargo uses the local submodule through a path dependency, and the submodule pins the shared library revision.

## Installation

To install, download the mod from [releases](https://github.com/logdot/highfleet-qol/releases/latest).
The zip has two folders, one each for the 1.151 and 1.163 versions of the game.
Open the respective folder for your version.
There should be a `Modloader` folder inside.
Move the `Modloader` folder (not it's contents) into the root of your highfleet installation.

Your Highfleet folder should look like this:

<img width="609" height="457" alt="Screenshot 2025-10-14 at 7 10 37 PM" src="https://github.com/user-attachments/assets/7dea0627-7021-4f3b-b369-ada27aea8c98" />

When the mod first runs, it generates a default config file in `Modloader/config/qol.json`.
This is what the file looks like by default:

```json
{
  "enable_anti_wobble": false,
  "enable_unblocked_guns": false,
  "enable_reduced_shake": false,
  "enable_flare_crash_fix": true,
  "enable_antitilt_fps_fix": true,
  "enable_blackout_fps_fix": true,
  "enable_g_force_blackout": true,
  "enable_intro": false,
  "enemy_laser_warning": true,
  "enemy_sound_warning": true,
  "show_kaz_overlay": true,
  "enable_arcade_zoom": true,
  "max_zoom_level": 5,

  "min_zoom_level": 3,
  "zoom_levels": [
    14.0,
    7.0,
    1.0,
    0.7,
    0.5,
    0.3
  ]
}
```

The list of toggles is:
1. Anti Wobble: Custom GUI elements in the battle screen will no longer shake.
2. Unblocked Guns: Hull and other components no longer block weapons. Only does anything in 1.151 since this is the default behaviour in 1.163.
3. Reduced Shake: Greatly reduces the amount of screen shake in the battle screen, e.g. when firing weapons or using thrusters.
4. Flare Crash Fix: Prevents the 1.163 missile-fuze crash when a flare's linked object is no longer available. Enabled by default and not required on 1.151.
5. Arcade Zoom: Unlocks zooming in and out in the battle screen.
     * Max Zoom: The maximum zoom level.
     * Min Zoom: The minimum zoom level (must be at least 0). This will be the default zoom when entering a battle.
     * Zoom levels: List of each zoom value. You can define as many zoom levels as you want. The first value is zoom level 0.
6. Elevation Rules (Steam 1.163 only): Set `"elevation_rules": "classic"` to restore the 1.151 rules.
   These cover free-standing parts, engines and the wider KAZ intercept cone.
   For the full 1.151 KAZ, also edit `MDL_KAZ` in `OL.seria`.
   Set `m_mdl_sectors_type=3`, `m_mdl_sectors_threshold=0.5` and `m_mdl_sectors_shift=1`.
   The default `"vanilla"` and `"modern"` leave the 1.163 rules unchanged.
7. Intro: On Steam 1.163, set `"enable_intro": true` in `qol.json` to restore the native startup logos.
   After the first second, a fresh key press or mouse click skips them.
   Remove the standalone hf_intro DLL before enabling this option.
8. Pre-Fire Warnings (Steam 1.163 only): Set `"enemy_laser_warning": false` to hide gun pre-fire warning lines for both sides, including friendly and allied ships.
   Set `"enemy_sound_warning": false` to mute the enemy pre-fire sound warning.
   Both default to `true` and work independently.
9. Anti-Tilt FPS Fix: Raising `CORE_FRAMERATE` in `Config.ini` makes the engines level a ship faster than the game intends.
   QOL keeps the levelling the same at any frame rate, and nothing changes at 50 fps.
   Compatible with `hf_wish_tilt`; set `"enable_antitilt_fps_fix": false` if another mod should apply the scaling instead.
10. Blackout FPS Fix: At a raised `CORE_FRAMERATE` the G-force blackout fills faster than the game intends, because the game adds its whole gain once per frame.
    QOL keeps the fill speed the same at any frame rate, and nothing changes at 50 fps.
    Set `"enable_blackout_fps_fix": false` to leave the game's own behaviour untouched.
11. G-Force Blackout: Set `"enable_g_force_blackout": false` to remove the blackout effect entirely.
    The screen no longer darkens when the ship is thrown around, and its breathing sounds stay silent.
12. Part Menus (Steam 1.163 only): Add entries to `part_menus` to create shop bars with their own parts, stock and resource.
    See [Part menus](#part-menus).
13. KAZ Overlay: Set `"show_kaz_overlay": false` to stop the game drawing the yellow-green defence arcs around ships in combat.
    Each arc covers the directions a loaded weapon protects; on 1.163 it also grows thicker with the rounds left for them, so a Palash (KAZ) band shrinks as it spends charges.
    Only that overlay is removed; every other combat marker, including the pre-fire warnings, stays.
    Defaults to `true`, which is the game's own behaviour.
14. Standstill (Steam 1.163 only): `standstill` holds the player's ship still with its own engines while its toggle key is on.
    `W/A/S/D` remain additive, so the ship nudges while a key is held and stops when it is released.
    Disabled by default.
    See [Standstill](#standstill-1163-only).

## Refuel rate and speed curve (1.163 only)

Two optional changes for the strategic map. Both **keep the game's own behaviour by default**, each has its own section in `qol.json`, and they only do anything on Steam 1.163 (on 1.151 they are ignored and a warning is logged).

* **Refuel rate**: fleets take fuel from a station faster (or slower).
* **Speed curve**: changes how fast a fleet cruises on the map for a given thrust-to-weight ratio (TWR) of its ships.

### Turning them on, step by step

1. Start the game once with the mod installed. This creates `Modloader/config/qol.json` with a `refuel` and a `speed` section holding the game's own values. If your `qol.json` already existed from an older version, it is not rewritten: add the sections below by hand. A missing section simply means the game's own behaviour.
2. Close the game, open `Modloader/config/qol.json` and change the numbers in the section you want (example below).
3. Start the game. Settings are read once at start-up, so restart after every change.
4. Check `Modloader/logs/Highfleet_<date>.log`. A working setup logs lines like `Refuel rate patch prepared at 0x14011521f (200 -> 2000)` and `Speed curve patch prepared at 0x140080699 (50 * max(TWR - 0, 0) ^ 1)`. If a value is out of range the log says so and the game's own behaviour stays.
5. Refuel: dock at a station with a part-empty tank and watch the fuel gauge. Speed: open a ship in the editor (or launch a fleet). The game caches each ship's speed, so reopen or edit the ship to see the new number.

If you used the standalone `refuel.dll` or `speed.dll` mods, remove them: both patch the same game code, and this section replaces them (`refuel.ini` and the old speed settings are no longer read).

```json
{
  "refuel": {
    "player_rate_multiplier": 4.0,
    "ai_rate_multiplier": 1.0
  },
  "speed": {
    "preset": "custom",
    "coefficient": 25.0,
    "subtract": 0.0,
    "exponent": 1.0,
    "max_kmh": 0
  }
}
```

* **Refuel**: multiplies how fast fleets take fuel at stations (`1.0` is normal; `0` stops refuelling and a negative value drains fuel). A huge value just means "fill up at once"; the amount is still capped by free tank space and station stock. The AI fleets use the same code, so `ai_rate_multiplier` changes how fast they refuel.
* **Speed**: replaces the map cruise speed formula `speed (m/s) = coefficient * max(TWR - subtract, 0) ^ exponent` (the editor shows km/h, which is m/s times 3.6). The 1.163 game uses `50 * sqrt(TWR - 1)`, which is `coefficient 50, subtract 1, exponent 0.5`. `"preset"` picks the curve: `"vanilla"` (the default) is the game's own curve for the running version, `"classic"` is the linear 1.151 curve `25 * TWR`, `"modern"` is the 1.163 curve, and `"custom"` uses the three numbers. Only 1.163 is supported for now, so `vanilla` is the same as `modern`. `max_kmh` caps the speed (`0` is no cap). The game caches each ship's speed, so reopen or edit a ship to see a change, and restart the game after editing the config.

## Standstill (1.163 only)

Lets the ship hold its total velocity at zero with its own engines.
Press the toggle key (`H` by default) in battle to engage it, and press it again to hand the controls back.
While it is on, `W/A/S/D` are additive: they become a target velocity, so the ship nudges in that direction and returns to a stable hover when the key is released.
`Q/E` hull rotation is still ignored while standstill is on.
Weapons, flares and the mouse keep working.

This replaces the standalone `hf_standstill` mod.
Remove its DLL when enabling this section.

The section is off by default.
Add it to `qol.json`, set `"enabled": true`, and restart the game:

```json
{
  "standstill": {
    "enabled": true,
    "toggle_key": "H",
    "hold_horizontal": true,
    "stay_on_across_ships": false,
    "max_tilt_degrees": 45.0,
    "max_thrust_fraction": 1.0,
    "input_speed": 50.0,
    "kp": 1.0,
    "ki": 0.4,
    "kd": 0.0,
    "gravity": 9.82,
    "integral_limit": 20.0
  }
}
```

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Installs the standstill hook. |
| `toggle_key` | `"H"` | Toggles standstill in battle. |
| `hold_horizontal` | `true` | Also drives horizontal velocity to zero. Needs a gimballed engine. |
| `stay_on_across_ships` | `false` | With `false`, a new battle or ship switch turns standstill off until the toggle is pressed again. |
| `max_tilt_degrees` | `45.0` | Largest lean of the commanded thrust. It also limits how fast `A/D` can move the ship. |
| `max_thrust_fraction` | `1.0` | Largest thrust fraction the controller may ask for. |
| `input_speed` | `50.0` | Target speed for a full `W/A/S/D` input, in game units per second. `0` disables additive input and ignores the keys; a negative value inverts them. |
| `kp` | `1.0` | Velocity error to acceleration gain. |
| `ki` | `0.4` | Velocity integral gain. |
| `kd` | `0.0` | Velocity derivative gain; usually not needed. |
| `gravity` | `9.82` | Gravity the hover feed-forward cancels. |
| `integral_limit` | `20.0` | Largest length of the velocity integral vector. |
| `verbose_logging` | `false` | Logs one `STANDSTILL` line every half second while active. |

The ship needs engines, and its thrust-to-weight ratio must be above 1 to hover.
Sustained hover near full thrust overheats the engines; a ratio of about 1.4 or more can hover indefinitely.
The controller holds velocity, not a position target: it stops the ship where it is and does not fly back.

## Aircraft settings

Each entry in `planes` can set the aircraft's health and available loadouts. The generated configuration contains the correct internal aircraft names to edit:

```json
{
  "planes": {
    "CRAFT_T7": {
      "health": 45.0,
      "loadouts": [
        {
          "oid": "LOADOUT_T7_GUN57_K13",
          "icon": "LOADOUT_K13",
          "vec_parts": [
            { "name": "ITEM_K13", "count": 2 }
          ],
          "launch_loadout_weight": 10,
          "gun_ammo": "ITEM_GUN57"
        }
      ]
    }
  }
}
```

`health` sets both current and maximum health whenever that aircraft launches. It must be greater than zero; missing or invalid values use the game's normal `30.0` health.

Older configurations that store each plane as a loadout array are still accepted and use `30.0` health automatically.

### Aircraft gun ammo

A loadout can use `gun_ammo` to select any aircraft-gun ammo definition available when the plane launches, including definitions injected by another mod.

Omit `gun_ammo` (or set it to `null`) for a loadout without a gun. Existing configurations using `"has_gun37mm": true` remain supported and are interpreted as `"gun_ammo": "ITEM_GUN37"`.

The selected definition must be an aircraft-gun ammo (`reticle` 4) with a positive gun capacity. If the definition is missing or invalid, the game falls back to `ITEM_GUN37` for that launch.

## Part menus

City shops normally sell resource parts through five bars (`Hull`, `Armor`, `Fuel`, `Ammo`, `Leg`), and every part without a resource gets its own row.
A part menu is a bar of your own that appears in a matching city shop with a stock count and opens a flyout with the parts you configure, so those parts no longer clutter the shop row.
Part menus target Steam 1.163.

```json
"part_menus": [
  {
    "bar": "ITEM_PAPERS",
    "parts": [
      "MDL_QUARTERS_01",
      "MDL_QUARTERS_02",
      { "oid": "MDL_GENERATOR_01", "cost": 2 }
    ],
    "resource": "custom",
    "rules": [
      { "probability": 1.0, "min_parts": 20, "max_parts": 40, "city_types": [] },
      { "probability": 0.25, "city_types": [7] }
    ]
  }
]
```

* `bar` is the `m_oid` of the shop bar.
  It must exist in `parts.seria` and have a record in `OL.seria`, which gives it its icon and name.
  A vanilla bar oid (`ITEM_HULL`, `ITEM_ARMOR`, `ITEM_FUEL`, `ITEM_AMMO` or `ITEM_LEG`) cannot be extended.
* `parts` are the parts offered by the menu, in order.
  A bare string costs one resource unit.
  The object form sets an explicit `cost`.
* `resource` selects what the menu spends:
  * omitted: a new custom resource;
  * `"custom"`: a new custom resource, independent of hull/armor/fuel/ammo/leg;
  * `"hull"`, `"armor"`, `"fuel"`, `"ammo"`, `"leg"` or `10`/`20`/`30`/`40`/`50`: the matching vanilla resource name and icon;
    the purchase spends that vanilla bar's stock (the shop's `Hull` bar, for example), not this menu's bar stock;
  * a number in `61` to `98`: that specific custom resource id;
  * `"none"`: no resource gating, so the parts cost money only.
* `rules` is one rule or an array.
  The fields are the same as a `shop_parts` rule.
  The first rule whose `city_types` matches the current city is used, and an empty list matches every city type.
  `probability` decides whether the menu appears, and `min_parts`/`max_parts` are its starting stock.
  An omitted `rules` means one rule with probability 1 and stock 1.

Each resource unit is one use of the bar: with stock 20 and a part that costs 2, that part can be bought ten times.
The game's own purchase path is used, so the stock, the money price and the "not enough stock" refusal all behave like a vanilla bar.
A bar bought into the player's inventory keeps its menu there and is a resource body, not a ship part: dragging it onto a ship is refused, and it is meant to be used as a stock counter from the shop or inventory list.

The same menu can appear in the shipworks editor.
The editor row is built from `Libraries/constructor.seria`, so add a body with the menu's bar oid to that file (any existing `ITEM_*` entry can be copied and renamed).
Hovering that button opens the menu, and clicking it does not attach it.
City shops need no such edit: the bar is injected into every matching city automatically.

For a new bar use an oid that has a body prototype in `parts.seria`, not just a stats record in `OL.seria`, and a price of 0.
`ITEM_PAPERS` is a working example, while `MDL_BLOCK4X4_01` is not because it only has stats.
Prefer an oid that appears once in `parts.seria`: a repeated oid makes `DefinePart` clone the first match, which may be a variant the placement code rejects.
A part with a non-zero price charges that price per resource unit.

`ShipworksExtended` hooks the same `BottomMenu_`/`ClickFunc` call sites for its own custom menus.
Whichever mod loads first owns those hooks (`highfleet_qol.dll` sorts before `ShipworksExtended.dll`, so QOL wins), and the other mod logs that its hook could not be installed.
Configure the menus in one place; `ShipworksExtended`'s editor palette loader is independent and keeps working.



