# JuicetersGrid for Horizon

Build a datacenter: generate power, wire racks together with PoE Cable, and keep your Terminal Cabinets cool.

This is a port of the NeoForge mod JuicetersGrid 0.15.0 (Minecraft 26.1.2) to [Horizon](https://playhorizon.dev),
Minecraft: Java Edition 26.3 rewritten in Rust. It's a native mod pinned to Horizon Nightly 2026-12-06 (`11cd443`,
mod API 0.2), and it's being ported in playable milestones.

## Installing

In the Horizon launcher, open **Mods**, choose **Add from GitHub**, and paste
`https://github.com/JJHultz/JuicetersGrid-Horizon`. The launcher installs the latest release, then builds it.

From the command line, that's:

```powershell
horizon-launcher mods add-github https://github.com/JJHultz/JuicetersGrid-Horizon --trust-native-code
horizon-launcher native-build
```

- **Native mods run unsandboxed.** The launcher compiles the Rust source on your computer, and it asks you to trust
  native code first.
- **Horizon version:** you need the Dec 6 Nightly (`11cd443`), or a later build the mod still fits.
- **Updating:** `horizon-launcher mods update-github juicetersgrid` updates to the newest release, or use the
  launcher's update check. Then build again.
- **A copy you installed by hand isn't replaced.** Delete `horizon-native-mods\juicetersgrid.hmod` from your game
  folder first.
- **Multiplayer:** the server and every player need the same version.

## Milestone 1: Foundation

- **All slice-1 blocks and items,** with their textures, names, recipes and loot.
- **Power:**
  - Combustion Generator: burns fuel at 40 FE/t, and hoppers feed it fuel only.
  - Solar Array: up to 12 FE/t, following the sun.
  - Geothermal Tap: 60 FE/t over a lava source, 90 FE/t in the Nether.
  - Battery Bank: 500k FE, 2000 FE/t in and out, with charge bars on the block.
  - GE Bridge: a placeholder that waits for GoudaTry. Its import/export button works.
  - Fuel Cell: a placeholder that waits for the Material Digitizer.
- **PoE Cable networks:** racks and power blocks joined by cable (or touching) share power.
  - Racks are paid free power first, then fuel, then batteries.
  - Spare power charges the batteries.
  - A short network runs every rack at the same fraction.
  - The Parent button picks the network's parent rack.
- **Terminal Cabinet:**
  - Two blocks tall, with eight part slots and the original slot and era rules.
  - CPUs run only as far as the RAM reaches; the PSU caps the power draw.
  - Heat, with throttling from 70 °C to 100 °C, and the CRT screen.
- **Later machines:** they can already be placed and join networks, but do nothing yet.

`/jg info <pos>` (operators) prints a block's stored energy, temperature and screen data.

Next milestones: racks and research, then machines, then handhelds, then the City.

## Building from source

You need the Horizon launcher's Rust (`horizon-launcher rust install`) and `cargo-horizon-mod`:

```powershell
cargo install --locked --git https://github.com/horizon-rust/horizon cargo-horizon-mod
```

Then:

- `cargo horizon-mod build` checks the content, fetches the pinned SDK into `.horizon/sdk/`, and packs
  `target/horizon-mod/juicetersgrid.hmod`.
- `cargo test --lib` tests the network, cabinet and heat maths without the game. Use the launcher's cargo, from
  `%APPDATA%\horizon-launcher\rust\<version>\bin`.
- To play a build, put the `.hmod` in your game folder's `horizon-native-mods\`, add `mod.juicetersgrid:true` to
  `horizon-mods.txt`, and run `horizon-launcher native-build`.
  - Don't use `native-build <folder>` on an instance you play: it builds only that folder's mod, and the next
    launcher Build drops it.

The maintainer's own workflow uses a local porting kit (`..\_kit\scripts\build.ps1`, `play.ps1`, `ctl.ps1`; see
`..\_kit\PORTING_GUIDE.md`). It tests builds in a separate `juicetersgrid-dev` instance.

### Layout

- `tools/gen_content.py` regenerates `assets/` and `data/` from the NeoForge mod's resources
  (`python -I tools/gen_content.py <path to the NeoForge project>`).
- `src/`, by file:
  - `content.rs`: part stats.
  - `grid.rs`: networks.
  - `power.rs`: power blocks.
  - `rack.rs`: the Terminal Cabinet and heat.
  - `blocks.rs`: placement, the two-tall racks, tooltips and slot rules.
  - `lib.rs`: registration and hooks.

### Horizon quirks found on this build

- **Menus:** a declared container's menu doesn't open on right-click by itself, so `use_without_item` opens it.
- **Loot tables** can't use vanilla `"conditions": [{"condition": ...}]` lists: a pool with one drops nothing.
  - So the tables carry no conditions.
  - The upper half of a two-tall rack is kept from dropping in `block_drops`.
  - Our blocks drop whole from explosions.
- **Two-tall racks:** when the upper half is broken, the lower half is removed without its loot. So
  `on_destroyed_by_player` breaks the lower half itself.
