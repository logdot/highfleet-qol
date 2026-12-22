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

When the mod first runs, it generates default config files in `Modloader/config/qol/`:
* `toggles.json`: the top-level boolean toggles and zoom settings.
* `aircraft.json`: per-aircraft health and loadouts.
* `shops.json`: `enable_shop_parts`, `shop_parts` and `part_menus`.
* `misc.json`: `sell_multiplier`, `refuel`, `speed` and `elevation_rules`.

If an older single `Modloader/config/qol.json` exists and the `qol` folder has no config files yet, QoL splits it into these four files on first launch and leaves the old file untouched.
This is what `toggles.json` looks like by default:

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
  "enable_fleet_waypoints": false,
  "enable_unblocked_ttl": false,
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
7. Intro: On Steam 1.163, set `"enable_intro": true` in `toggles.json` to restore the native startup logos.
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
14. Fleet Waypoints (Steam 1.163 and 1.151): Set `"enable_fleet_waypoints": true` in `toggles.json` to queue multi-point waypoints for the selected player ship escadra on the strategic map, matching the aircraft groups.
    Plain `RMB` places the first waypoint and clears any older queue; `Ctrl+RMB` appends a subsequent waypoint, or closes the tail into a repeating loop when clicked near an older queued point.
    The queued path and loop segment are drawn on the map, and the game pauses only at the final waypoint, not at intermediate waypoints.
    Disabled by default; remove the standalone `hf_fleet_waypoints` DLL before enabling it.

## Refuel rate and speed curve (1.163 only)

Two optional changes for the strategic map. Both **keep the game's own behaviour by default**, each has its own section in `misc.json`, and they only do anything on Steam 1.163 (on 1.151 they are ignored and a warning is logged).

* **Refuel rate**: fleets take fuel from a station faster (or slower).
* **Speed curve**: changes how fast a fleet cruises on the map for a given thrust-to-weight ratio (TWR) of its ships.

### Turning them on, step by step

1. Start the game once with the mod installed. This creates `Modloader/config/qol/misc.json` with a `refuel` and a `speed` section holding the game's own values. If your `misc.json` already existed from an older version, it is not rewritten: add the sections below by hand. A missing section simply means the game's own behaviour.
2. Close the game, open `Modloader/config/qol/misc.json` and change the numbers in the section you want (example below).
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

## Aircraft settings

Each entry in `planes` in `Modloader/config/qol/aircraft.json` can set the aircraft's health and available loadouts. The generated configuration contains the correct internal aircraft names to edit:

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
A menu can also extend one of the vanilla resource bars, adding configured parts to its flyout while keeping the game's bar and its stock.
Part menus target Steam 1.163.
Configure them under `part_menus` in `Modloader/config/qol/shops.json`, alongside `enable_shop_parts` and `shop_parts`:

```json
"part_menus": [
  {
    "bar": "ITEM_PAPERS",
    "parts": [
      "MDL_QUARTERS_01",
      "MDL_QUARTERS_02",
      "MDL_GENERATOR_01"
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
  A vanilla resource bar oid (`ITEM_HULL`, `ITEM_ARMOR`, `ITEM_FUEL`, `ITEM_AMMO` or `ITEM_LEG`) extends that existing bar: the game's bar keeps its native stock, and its flyout shows the vanilla library parts followed by the configured parts.
  For a vanilla bar, `rules` use `probability` and `city_types` to decide whether the extra parts are added in that city; `min_parts`/`max_parts` are ignored because the bar keeps its native stock.
  A configured part that is already in the vanilla library is skipped.
* `parts` are the part oids offered by the menu, in order.
  A part's own `m_resources` entries in `OL.seria` decide what its purchase spends: the first entry names the resource and the number of entries is the cost.
* `resource` selects what the menu spends:
  * omitted: a new custom resource (resource kind `61`, `62`, and so on in menu order); for a vanilla bar, its own vanilla resource instead;
  * `"custom"`: a new custom resource, independent of hull/armor/fuel/ammo/leg; for a vanilla bar, its own vanilla resource instead;
  * `"hull"`, `"armor"`, `"fuel"`, `"ammo"`, `"leg"` or `10`/`20`/`30`/`40`/`50`: the matching vanilla resource name and icon;
    the purchase spends that vanilla bar's stock (the shop's `Hull` bar, for example), not this menu's bar stock;
  * a number in `61` to `98`: that specific custom resource id;
  * `"none"`: no resource of its own; the menu leaves `OL.seria` alone and its parts follow their own `m_resources`.
* `rules` is one rule or an array.
  The fields are the same as a `shop_parts` rule.
  The first rule whose `city_types` matches the current city is used, and an empty list matches every city type.
  `probability` decides whether the menu appears, and `min_parts`/`max_parts` are its starting stock.
  An omitted `rules` means one rule with probability 1 and stock 1.

New custom resource bars use resource kind `61` for the first new custom resource, `62` for the second, and so on (`61 + n` in menu order, skipping explicit ids).
Explicit ids in `61` to `98` are reserved and skipped by the automatic allocation.
Put that resource kind in each configured part's `m_resources` in `Libraries/OL.seria`: for the first new custom resource, one `m_resources=61` line costs one unit and two `m_resources=61` lines cost two units of resource kind `61`.
Edit `Libraries/OL.seria` while the game is closed, because the game writes its live `Stats` table back to `OL.seria` when it exits.

QoL leaves every part's `m_resources` alone: the `OL.seria` data is authoritative.
For a part to consume the menu's resource, add the menu's resource kind to the part's `m_resources` once per unit it costs.
QoL names custom resource ids after the game loads its libraries (resource `61` becomes the bar oid `ITEM_PAPERS`) and logs each listed part's native `m_resources`; it warns when a gated menu's part has no `m_resources` matching the menu resource id.
If the same part oid is listed by more than one QoL menu, its `OL.seria` `m_resources` still decides what it spends and QoL logs a warning.

A part with native `m_resources` is a native resource blueprint, like a hull or armor part.
Its flyout entry shows its cost as `N PARTS`, where `N` is the number of `m_resources` entries.
Buying it consumes `N` units from the shop bar named by that resource and adds those `N` resource units to the player's cargo hold; the blueprint stays in the flyout.
Build the physical part in the shipworks editor from its normal category, which spends those resource units from the cargo hold; removing the part from a ship returns them.
A part with no `m_resources` is a plain money-priced part: its flyout entry shows no resource cost and buying it adds the part itself to the cargo hold.
Each resource unit is one use of the bar: with stock 20 and a part that costs 2, the bar has enough stock for ten purchases.
The game's own purchase path is used, so the stock, the money price and the "not enough stock" refusal all behave like a vanilla bar.
A bar bought into the player's inventory keeps its menu there and is a resource body, not a ship part: dragging it onto a ship is refused, and it is meant to be used as a stock counter from the shop or inventory list.

Shift+LMB on a placed part buys its replacement through the same libraries, including QoL's part-menu libraries, so parts using a custom resource bar spend that bar's stock.

For a new bar use an oid that has a body prototype in `parts.seria`, not just a stats record in `OL.seria`, and a price of 0.
`ITEM_PAPERS` is a working example, while `MDL_BLOCK4X4_01` is not because it only has stats.
Prefer an oid that appears once in `parts.seria`: a repeated oid makes `DefinePart` clone the first match, which may be a variant the placement code rejects.
A part with a non-zero price charges that price per resource unit.

QoL part menus apply to city shops and the player inventory only.
The shipworks editor's custom menus are configured separately in `Shipworks.json` by `hf_shipworks_extended`.
Both mods can use the same bar oid: `hf_shipworks_extended` handles the constructor screen and QoL handles city shops.

QoL owns the shared GUI hook host used for the flyout and click handling.
If another mod already provides that shared GUI host (for example mxtrnhf's split highfleet-allies ACES, CCU or Ally DLLs), QoL skips its own host installation and disables part menus for that session.




