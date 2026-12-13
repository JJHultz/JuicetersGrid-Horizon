# JuicetersGrid for Horizon

Build a datacenter: generate power, wire racks together with PoE Cable, fill Server Racks with servers, switches
and UPSes, and keep it all cool.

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
- **Later machines** (Material Digitizer, Storage Terminal, Decompiler, I/O Port): they can already be placed and
  join networks, but do nothing yet. The fabricators work since milestone 3.

`/jg info <pos>` (operators) prints a block's stored energy, temperature and screen data.

## Milestone 2: Server Racks

- **Server Rack:** two blocks tall, with 10U of space. Its modules are drawn inside it, with lit LEDs when powered.
  - **Installing:** hold a module and use it on the rack's front. A green outline shows where it will go (the lowest
    free spot covering the aimed U), and a red one shows it doesn't fit.
  - **Removing:** sneak and use an empty hand on a module. It comes out with its parts.
  - **Breaking the rack** drops every module with its parts, in creative too.
- **The rack's screen** (use it anywhere but on a module): the U column, and a CRT with state, compute, power,
  temperature, storage, job slots, units, the UPS and the network. Click a module to open it.
- **Modules,** with the Java numbers:
  - Cases (Pizza Box, Clear Case, Training Rig, Blade Chassis, Mainframe) and their part slots.
    - Click a slot to put in or take out the part on your cursor; right-click sends the part to your inventory.
    - The case's CRT shows its CPUs, jobs, cycles, draw and disk.
  - Rack PSU and Managed PSU. A Managed PSU powers cases by priority (Off, Low, Normal, High). Set the priority
    on the case's tag in the rack screen, or with the button in the case's screen.
  - Switch and Managed Switch: link the nearest switched racks by cable, 4 or 8 ports. A Managed Switch's panel
    picks its ports.
  - KVM Drawer: lists the rack's compute units and sets which jobs each takes (any, research, machines). With a
    switch, it links the racks it reaches into one cluster.
  - UPS: 40,000 FE. It covers up to 400 FE/t of its rack's shortfall and charges at 100 FE/t from spare
    generation.
  - Rack Chiller: adds 30 cooling for 40 FE/t.
  - Blanking Panel, JBOD: work as in Java (passive cooling, drive bays).
  - SIM Card, Tape Library, Print Server, Wiretap, Router, Firewall, Honeypot: they can be racked and drawn, and
    some draw power, but their jobs arrive in later milestones.
- **Compute units:** each case is a unit; a switched rack is one unit; a linked cluster is one unit.
  `/jg network units` lists them. Jobs themselves arrive with research.
- **Recipes:** the rack, every module and every rackmount and modern part have their Java recipes. Since milestone 3
  they need research again, as in Java, and the Chip and Nano Fabricators make the Microchips and Nano Chips they
  take.
- **Commands** (operators), for testing:
  - `/jg rack fill <pos> [kit] [modern]`: kits rackmount, modern, cluster, training, blade, mainframe, cold, jbod,
    office, security.
  - `/jg rack modules|eject|priority|temp|ups|link|ports|role <pos> ...`.
  - `/jg network units <pos>` and `/jg network parent <pos>`.
  - `/jg kit <rackmount|modern|cluster|training|mainframe>`.
- **Not in this milestone:**
  - Shift-clicking parts into a module.
  - The module editor in your hand (Java's use in the air): fit parts once the module is racked.
  - The GE Bridge stays a placeholder until GoudaTry's Horizon port has its GE.
- Server Racks and Terminal Cabinets now let light through, as in Java, so modules aren't drawn black. A rack placed
  with 0.1.0 relights itself on its first tick.

## Milestone 3: Research and fabrication

- **Research data** lives on drives and tapes, in Terminal Cabinets and in Server Rack modules. A drive's tooltip
  shows "Data: X / Y". A network writes to its parent rack first, drives before tapes.
- **Packet Sniffer and Deep Packet Inspector:** hold use on a mob, a block or the sky to sniff research data into
  the buffer, with data bits flying into your hand.
  - The first scan of a thing gives 4, 8 or 16 KB, the next four 1 KB each, then nothing (per player, as in Java).
  - Packet Sniffer: 64 KB buffer, 1 s per scan, range 8. Deep Packet Inspector: 256 KB, 0.5 s, range 16.
  - Use it on a Terminal Cabinet or Server Rack to upload the buffer into that network's drives and tapes.
- **Research screen:** the Research button on a Terminal Cabinet or Server Rack opens the tree, as in Java.
  - Drag or scroll to pan, and click a node for its description, what it unlocks, its cost and the network's data
    and compute. Hover a node for its name.
  - **Train** takes the data and starts the job; **Cancel** (only the player who started it) gives the data back.
  - The status line says what's missing: earlier research, data, compute, or a network busy training.
  - One job per network. It runs on the compute unit where it runs fastest, and its owner hears when it's done.
    A job that finishes while its owner is offline waits for them.
  - The screen closes when you walk more than 8 blocks from the rack. Tabs appear once there's more than one tree
    (milestone 4).
- **What you've researched is kept with the world,** in
  `horizon-mod-data/juicetersgrid/research/<player uuid>.json`, so a crash can't lose it.
- **Locked recipes:** the Java mod's 51 research nodes lock 64 recipes. A locked recipe shows a Locked Recipe
  ("Needs research: ...") that gives the ingredients back when taken.
- **Chip and Nano Fabricators,** with the Java numbers:
  - Three inputs, one output, and the four recipes: Silicon to 4 Silicon Wafers, a wafer, 2 Copper Wire and a Gold
    Nugget to 2 Microchips; and on the Nano Fabricator also Crystal Wafers and Nano Chips.
  - With a recipe loaded, room for the result and full power (24 FE/t, or 64 for the Nano), a fabricator queues a
    machine job on its network and builds the batch from the compute it gets.
  - The CRT shows the state (Running, Job Queued, No Power, No Compute, Output Full), progress, ETA, cost and the
    compute share. The block lights while it works.
  - Hoppers fill the inputs from the top and sides, each different input in its own slot, and take the output
    from the bottom.
- **Commands** (operators), for testing:
  - `/jg research list [player]`, `/jg research grant|revoke <player> <node>`.
  - `/jg research finish|cancel <pos>` and `/jg research train <pos> <node>` (a rack's job).
  - `/jg data add <pos> <kb>`, `/jg scans reset [player]`, `/jg sniffer fill <kb>`.
- **Not in this milestone:** the Job Pager, and the SIM Card's, Wiretap's, Honeypot's and Print Server's jobs.

## Milestone 4: Gear (in progress)

Gear that keeps growing after you craft it. [docs/GEAR.md](docs/GEAR.md) has the whole plan: 19 lines of tools,
weapons, armour and gadgets, and every version and patch of the five that work so far.

| Line | Versions | What it is | The fork at version 2 |
|---|---|---|---|
| **Switchblade** | Switchblade, Managed Switchblade, Core Switchblade | A sword on two hinges that folds open into a pickaxe and scythe | Batch Job (mines 3x3 or a vein) or Blade Server (bigger sweeps, a lunge) |
| **Microkernel** | Microkernel, Swiss Army Kernel, Monolithic Kernel | A pocket multi-tool: axe and shovel, then hoe, shears, lighter and a bottomless bucket | Tree Traversal (fells trees) or Server Farm (harvests and replants 9x9) |
| **Patch Cable** | Patch Cable, Cat-6 o' Nine Tails, Fiber Optic | A whip that pulls what it hits to you, from 7 blocks to 16 | Daisy Chain (lightning jumps between targets) or Uplink (pulls you along) |
| **Safe Boots** | Safe Boots, Dual Boots, Reboots | Boots against falls, with jumps in the air and, at version 3, a restart when you die | Sticky Keys (walk up walls) or Float (fall slowly, walk on water) |
| **Num Pad** | Num Pad, Macro Pad, Mechanical Keyboard | A pad whose keycaps each do something, fired with the number pad | Shortcut (shorter cooldowns) or Key Combo (one key fires two) |

What all the lines share:

- **The Laser Printer** makes new gear and the Num Pad's keycaps: a machine two blocks tall that builds them up from its
  bed, a row at a time, with three lasers.

  ![A Switchblade being printed](docs/previews/laser_printer.gif)

  - Pick a blueprint on its screen and press **Print**. It takes the materials from your inventory: an ordinary item or
    two and Microchips. A name and enchantments on the first one carry over.
  - A print takes 15 seconds at 40 FE/t. Without full power it waits where it is, and it goes on after the world was
    closed.
  - **Cancel,** or breaking the printer, gives the materials back.
  - Hoppers into its lower half bring what its last blueprint takes, and a hopper under it takes the prints.
- **The Patch Bay** is the upgrade station. Put a piece of gear on it and it lies there for everyone to see.
  - It makes it into its line's next **version,** once you've researched that: version 2 takes diamonds and Microchips or
    a Switch, version 3 takes 8 Nano Chips and a netherite ingot. Your piece keeps its name, enchantments, patches and
    habits.
  - It fits **patches** you've researched. Those and versions are paid for with materials from your inventory.
  - It charges gear and repairs it from the network (40 FE a point of durability).
  - It also swaps the rack parts that version 2 and up run on: a CPU makes it faster, a power supply holds more charge,
    and a cooler sheds heat faster. Version 2 takes rackmount parts, version 3 modern ones too.
- **A fork** at version 2. You can switch for the same price. Version 3 has both.
- **Overclocking** (version 2 and up): each step makes it quicker at its job, for more power and heat. Overheated gear
  runs at half speed until it cools.
- **Habits:** mine 500 of a block or beat 100 of a mob, and the gear gets 10% better at exactly that. It keeps three.
  Boots learn the ground you walk on instead, and a Num Pad's keycaps level up with use.
- **Gear never breaks.** At zero it shuts down until it's repaired. Without charge it works as version 1 did.
- **Keys** (change them in Controls):

  | Key | What it does |
  |---|---|
  | R, or crouch + use | Folds the Switchblade, turns the Microkernel to its next head, picks the Num Pad's next keycap (crouch + use only) |
  | K | Gear Panel: overclock, the gear's own switches, habits, and the Num Pad's keycaps |
  | V | The gear's boost, such as the Turbo Button |
  | H | The gear's special, such as Detached Process, or going back to the boots' saved spot |
  | Number pad 1 to 9, 0 | The Num Pad's keycaps, from anywhere in your inventory |

- **The Num Pad's keycaps:** Shift (blink), Caps Lock (a shout that knocks mobs back), Page Up (change floors), Esc (to
  the surface), Home (to your bed), Pause (mobs stop), Alt+Tab (swap places), Ctrl+Z (undo five seconds) and Print
  Screen (a decoy of you).
- **Research:** a tab for each line.
- **Commands** (operators), for testing: `/jg gear info`, `/jg gear set <what> <value>`, `/jg gear fit <patch>`,
  `/jg gear part <part>`, `/jg gear practise <block|mob> <name> <count>` (the name without `minecraft:`, or a keycap's
  name while you hold a Num Pad).
- **Not tested yet:** gear with more than one player.

## Roadmap

The port no longer follows the Java mod step by step. It builds toward a digital powersuit and the JuicetersGrid
dimension:

1. **Research and fabrication** (done, milestone 3): the Packet Sniffer, the research screen, the Java mod's
   research nodes and working Chip and Nano Fabricators, so survival can build racks.
2. **Gear** (in progress, milestone 4): lines of gear that grow from simple tools to powered, patched and overclocked
   ones. Five of the 19 lines are done: Switchblade, Microkernel, Patch Cable, Safe Boots and Num Pad.
3. **Save As:** digital storage (the Material Digitizer, Storage Terminal and Decompiler).
4. **Logging In:** the JuicetersGrid dimension and your network's City, with more racks and compute.
5. **Wearable Tech:** a modular digital suit, compiled in JuicetersGrid and materialized onto you in the Overworld
   as a powersuit.

## Building from source

You need the Horizon launcher's Rust (`horizon-launcher rust install`) and `cargo-horizon-mod`:

```powershell
cargo install --locked --git https://github.com/horizon-rust/horizon cargo-horizon-mod
```

Then:

- `cargo horizon-mod build` checks the content, fetches the pinned SDK into `.horizon/sdk/`, and packs
  `target/horizon-mod/juicetersgrid.hmod`.
- `cargo test --lib` tests the network, jobs, cabinet, Server Rack, heat and recipe maths without the game. Use the launcher's cargo, from
  `%APPDATA%\horizon-launcher\rust\<version>\bin`.
- To play a build, put the `.hmod` in your game folder's `horizon-native-mods\`, add `mod.juicetersgrid:true` to
  `horizon-mods.txt`, and run `horizon-launcher native-build`.
  - Don't use `native-build <folder>` on an instance you play: it builds only that folder's mod, and the next
    launcher Build drops it.

The maintainer's own workflow uses a local porting kit (`..\_kit\scripts\build.ps1`, `play.ps1`, `ctl.ps1`; see
`..\_kit\PORTING_GUIDE.md`). It tests builds in a separate `juicetersgrid-dev` instance.

### Layout

- `tools/gen_content.py` regenerates `assets/` and `data/` from the NeoForge mod's resources
  (`python -I tools/gen_content.py <path to the NeoForge project>`). `tools/gen_gear.py` draws the Patch Bay
  and the Switchblade, and `tools/gear_<line>.py` each other line, with its research nodes and texts.
  `tools/laser_printer.py` draws the Laser Printer, and works out the rows its laser traces from the gear's own art.
- `src/`, by file:
  - `content.rs`: part stats.
  - `grid.rs`: networks.
  - `power.rs`: power blocks.
  - `rack.rs`: the Terminal Cabinet and heat.
  - `modules.rs`: the rack module kinds.
  - `server_rack.rs`: the Server Rack: modules, power, heat, the UPS, installing, drawing, item tooltips.
  - `rack_screen.rs`: the rack's screens (rack, module, panel) and their buttons.
  - `rack_commands.rs`: `/jg rack`, `/jg network` and `/jg kit`.
  - `data.rs`: research data on drives and tapes.
  - `research.rs`, `research_tree.rs`: research, the locked recipes, jobs and `/jg research`; the generated tree.
  - `research_screen.rs`: the research screen and its payloads.
  - `sniffer.rs`: the Packet Sniffer and Deep Packet Inspector.
  - `fabricator.rs`: the Chip and Nano Fabricators.
  - `printer.rs`, `print_shapes.rs`: the Laser Printer and its blueprints (`PRINT_TICKS` is how long a print takes); the
    generated rows of everything it prints.
  - `gear.rs`: what a piece of gear remembers and what follows from it: versions, patches, power, heat and habits.
  - `gear_item.rs`: what every line shares in the game: the items, keys, tooltips, wear and `/jg gear`.
  - `switchblade.rs`, `microkernel.rs`, `patch_cable.rs`, `safe_boots.rs`, `num_pad.rs`: one line each.
  - `gear_model.rs`: the folding models. `detached.rs`: the blades that fly off.
  - `num_pad_panel.rs`: the Num Pad's page in the Gear Panel.
  - `gear_panel.rs`: the Gear Panel and the heat gauge. `patch_bay.rs`: the Patch Bay: versions, patches and parts.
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
- **Don't open a menu right after `merge_data` on its block entity.** `merge_data` reloads the block entity, as
  `/data merge` does, and the client then shows the player's inventory a slot off, or items twice. What the server holds
  stays right. So the view a rack opens on is kept in memory instead.
- **A menu has at most 256 data slots** (16-bit each). The rack's screens pack two part codes to a slot, and a
  module's priority into its power share.
- **A menu's layout is fixed when it opens,** so the rack, module and panel screens are views of one menu, picked on
  the client. A module's part slots are drawn from the menu data and clicked through menu buttons.
- **Quick move can't empty a source slot** (stack counts can't be 0), which is why shift-click isn't supported.
- **Light inside an occluding block is 0,** so what a block entity draws there is black. `"occludes": false` goes in
  the block's `properties`. A world keeps the old stored light until something relights it
  (`level.check_light`).
- **Tooltip line colours are `0xAABBGGRR`** (red in the low byte), not ARGB. `util::tooltip_color` converts.
- **Block use hooks run on the server only.** The client goes on to use the held item after a click that opened a menu:
  boots in your hand are put on, food is eaten. So `right_click_block` answers `Success` on the client for a click on one of
  the machines; the server still gets the click and opens it. And the sniffer claims rack clicks in its item `use_on` (both sides), and the server
  tracks open menus with `player_container_open` and `player_container_close`.
- **`InteractionResult::SuccessServer` swings the arm,** which starts the attack cooldown over. `Consume` doesn't.
- **On a client, `living` only answers for the local player,** so a client can't ask whether a mob is alive.
- **Some reads answer `None` on a client,** even for its own player: `on_ground`, `is_passenger`, `view_vector`,
  `ticks_frozen`, `line_of_sight` and `fluid_state`. The boots look for the ground with `has_collisions` under the feet,
  for a vehicle with `vehicle`, and for water with `fluid_height`.
- **Damage that repeats, such as suffocating, asks `living_incoming_damage` every tick,** the ticks it does nothing too.
- **A box drawn with `draw.cube` needs its own `with_uv` once it's above 16 or below 0.** Without one, its faces take their
  pixels from its place in the block, which is then outside the picture and shows its neighbours in the atlas.
- **The upper half of a two-tall block has no container,** so a hopper on top of one does nothing. Feed its lower half.
- **`clip` answers nothing for a very long ray.** Look in pieces of 32 blocks.
- **Particles need their key registered at start** (`registrar.particle_key`).
- **`playing()` is false while any screen is open,** the mod's own included.
- **A `keybind` text finds only the game's own bindings:** a mod's shows its name, not its key. `mod_key` gives the key.
- **B is Horizon's emote wheel** (`key.emote`). `all_keybinds()` lists every key in use.
- **An item display can show any item model file,** through the `minecraft:item_model` component of its stack.
- **`PlayerRef::container_menu` returns None for the acting player** inside item-use hooks.
- **Locking a recipe:** `prepare_item_craft` results can't be taken, `crafting_changed` can't run in the player's own
  turn, and `container_menu` refuses crafting tables. So each researched recipe has a twin "research lock" recipe,
  and `crafting_recipe_choice` picks the real one only for a player with the research.
- **A block has one menu,** so the research screen is the mod's own screen (`mod_screen_open`). It talks to the
  server through typed payloads (`play_to_server_typed`, `play_to_client_typed`). `mod_screen_open` returns false
  while another screen is open, so the client closes the rack's screen first.
- **An autosave leaves out player attachments.** It writes the player's file with no `horizon:attachments` at all,
  over one that had them. Only a clean quit writes them, so after a crash they're gone. Research is therefore
  also written with `world_data_files()`: at once when a node is unlocked, with the player's save for scans, and
  read back when the player joins.
- **An invalid registry key refuses the whole mod at startup** (for example `item_key("juicetersgrid:")`), and the
  game stops with a crash report.
