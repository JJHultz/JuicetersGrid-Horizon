# Gear plan (milestone 4)

**Built so far:** step 1, the whole Switchblade line, with the Patch Bay, the Gear Panel and the gear research tab.
The rest is a plan, and every number is a starting point.

The idea: you craft a piece of gear once, then keep improving that same piece for the rest of the game. There are
19 of these **lines**, and each one starts simple.

## How a line grows

1. **Versions.** Every line has three: v1 (terminal era), v2 (rackmount era) and v3 (modern era). To move up, put your
   gear back into a fabricator with better parts. It comes out with a new look, and keeps its name, patches and habits.
2. **Patches.** Small upgrades between versions: v1.1, v1.2 and so on. You research a patch, then fit it at the
   **Patch Bay**, a new block that also charges and repairs gear.
3. **A fork.** At v2 you pick one of two directions. You can switch later, for a price. At v3 the two merge and you get
   both.
4. **Power and overclocking.** From v2, gear runs on power and takes the same parts as your racks:
   - a better CPU makes it faster, a bigger power supply holds more charge, and a better cooler keeps it running;
   - **overclocking** is a dial. Each step mines 15% faster and cuts 10% off the attack cooldown, for more power and
     more heat. Overheat, and it drops to half speed until it cools.
5. **Habits.** Gear logs what you do with it. Mine 500 of one block or beat 100 of one mob, and it gets slightly better
   at exactly that. It keeps three habits at a time, so yours ends up different from your friend's.

Two promises: gear never breaks (at zero it shuts down until you repair it), and powered gear with no charge still
works as well as it did at v1.

## The Switchblade, in full

![Closed, folding and open, at all three versions](previews/switchblade.png)

A sword with two hinges at the top. Press a key and both halves of the blade swing out and up, making a pickaxe that's
also a scythe. The inner edges stay hidden until it opens.

- **Closed:** a sword. Hits hard, one target at a time.
- **Open:** mines like a pickaxe, and every swing sweeps whatever is in front of you.

| Version | What you get |
|---|---|
| **v1.0 Switchblade** | Made from an iron sword, an iron pickaxe and Microchips. Closed: 6.5 damage (iron has 6). Open: 5 damage with a wide sweep, and mining speed 7 (iron has 6). |
| v1.1 Oiled Hinges | Folds twice as fast, and the first hit after folding does 50% more. |
| v1.2 Wide Arc | The open sweep reaches a block further and hits everything for full damage. |
| v1.3 Hard Tip | Mines what a diamond pickaxe can. |
| **v2.0 Managed Switchblade** | Powered. 7.5 damage, mining speed 8.5. Folds by itself to suit what you're hitting. Overclocks up to step 3. |
| *Fork: Batch Job* | The open form mines 3x3, and can follow an ore vein. |
| *Fork: Blade Server* | Every mob caught in a sweep makes it hit harder, and the closed form lunges. |
| v2.1 Turbo Button | Five seconds with almost no attack cooldown. Then it has to cool down. |
| v2.2 Direct Memory Access | What you mine goes straight into your inventory. |
| v2.3 Lossless / Lossy | Choose Silk Touch or extra ore drops, and change whenever you like. |
| **v3.0 Core Switchblade** | 9 damage, mining speed 10, mines what netherite can. Both forks at once. Overclocks up to step 5. |
| v3.1 Regenerative Hinges | Folding and finishing off mobs put charge back. |
| v3.2 Detached Process | The two halves fly off and fight or mine beside you for ten seconds. |

That's 13 research nodes: 11 versions and patches, and one for each fork.

## The other 18 lines

Most of the first list is still here, as versions, patches and forks.

### Tools

| Line | v1 | v2 | Fork | v3 |
|---|---|---|---|---|
| **Microkernel → Swiss Army Kernel → Monolithic Kernel** | Folds between axe and shovel. Patches add a hoe, shears, a lighter and a bottomless bucket. | Picks the right tool by itself | *Tree Traversal* fells whole trees, or *Server Farm* harvests and replants wide fields | Both, and it throws away what's on your junk list |
| **Phishing Rod → Spear Phishing Rod → Whaling Rod** | Fish, and sometimes free research data | Choose what you're fishing for | *Botnet* casts several lines, or *Bait and Switch* trades fish for treasure | Both, and it can reel in mobs |
| **Clipboard → Find and Replace → Copy and Paste** | Places blocks in rows | Swaps one block for another across a patch | *Undo History* takes back your last changes, or *Autofill* fills walls and floors | Copies a small build and pastes it |

### Weapons

| Line | v1 | v2 | Fork | v3 |
|---|---|---|---|---|
| **Brute Force → Dictionary Attack → Rainbow Table** | Mace. Each hit in a row on one target does more | Remembers the mobs it has beaten and starts stronger against them | *Stack Smash* slams a shockwave, or *Password Spray* spreads your streak to mobs nearby | Both at once |
| **Patch Cable → Cat-6 o' Nine Tails → Fiber Optic** | Whip with long reach that pulls mobs in | Nine tails hit everything in a cone | *Daisy Chain* makes lightning jump between mobs, or *Uplink* pulls you to where it lands | Strikes instantly, at twice the range |
| **Lag Spike → Packet Loss → Time Out** | Spear. The target stutters back to where it was a second ago | Some of the target's hits don't land | *Latency* delivers damage late, with interest, or *Throttle* slows everything round the target | Freezes a whole group |
| **Dot Matrix → Inkjet → Laser Printer** | Shotgun that sprays copper pins | Rapid spray in four inks, each with its own effect | *Draft Mode* shoots faster, or *Best Quality* fires one heavy long-range shot | A beam that burns hotter the longer it's on target |
| **Laser Pointer → Dangling Pointer → Null Pointer** | Mobs chase the dot | Picks a mob up and dangles it | *Man in the Middle* turns two mobs on each other, or *Bubble Sort* lines them up from weakest to strongest | Points at something and it's gone |
| **Fork Bomb → Logic Bomb → Zero Day** | Throw it, it splits in two, then splits again. Refills instead of being used up | You choose what sets it off | *Zip Bomb* digs and piles up the drops, or *Garbage Collector* drags mobs and items together | Both, in any order you like |
| **Personal Firewall → Packet Filter → DMZ** | Shield. Whatever hits it catches fire | Stops arrows from every side while raised | *Bounce* sends shots back, or *Buffer Overflow* stores hits and lets them out as a shockwave | A dome that covers everyone near you |

### Armor

Each piece is its own line, starting between iron and diamond and ending above netherite.

| Line | v1 | v2 | Fork | v3 |
|---|---|---|---|---|
| **Dark Mode → Heads-Up Display → Augmented Reality** (helmet) | Night vision | Shows mob health, light level and your gear's charge | *Thermal Camera* shows mobs through walls, or *Surveyor* shows ores | Both |
| **Heat Sink → Cold Plate → Heat Pump** (chestplate) | Soaks up fire | Cools your other gear, so you can overclock for longer | *Upload* is a jetpack, or *Hang Time* is a glider | Both, and it vents stored heat at your enemies |
| **Short Circuits → Multithreaded Leggings → Parallel Pants** (leggings) | Shorts that zap whatever hits you | Faster sprint for less hunger | *Fast Lane* keeps getting faster while you sprint, or *Side Channel* is a quick dodge | Both |
| **Safe Boots → Dual Boots → Reboots** (boots) | Little fall damage, then none | Double jump | *Sticky Keys* walks up walls, or *Float* falls slowly and walks on water | Both. Once per charge, dying restarts you at a saved spot with your items |

### Gadgets

| Line | v1 | v2 | Fork | v3 |
|---|---|---|---|---|
| **Num Pad → Macro Pad → Mechanical Keyboard** | Holds 3 keycaps | Holds 6 | *Shortcut* shortens cooldowns, or *Key Combo* fires two caps at once | Holds 10, with both |
| **Packet Sniffer → Deep Packet Inspector → Intrusion Detector** | The one you have now. Patches add Grep (outlines matching ores), Ping (outlines mobs) and Traceroute (a trail to your last death) | The one you have now | *Full-Text Search* looks for several ores at once, or *Surveillance* follows marked mobs | Both, and it scans while you walk |
| **Thumb Drive → Backup Drive → Cloud Drive** | Backpack with 9 slots. A patch adds an item magnet | 27 slots | *Compression* makes stacks bigger, or *Auto-Sort* keeps it tidy | Opens your network's storage from anywhere (needs Save As, milestone 5) |
| **Script → Daemon → Root Daemon** | A small floating helper that picks things up | Fights beside you | *Guard* protects you, or *Courier* carries items home | Both, with two helpers |

**Keycaps** are small abilities that level up on their own: Esc (up to the surface), Home (to your bed), Shift (blink
forward), Ctrl+Z (back where you were 5 seconds ago, with the health you had), Pause/Break (freeze mobs), Alt+Tab (swap
places), Page Up (up a floor), Caps Lock (a shout that knocks things back) and Print Screen (a decoy of you).

### Small extras, with no line

Backlight (places light), Rubber Duck (tells you why a machine is stuck), Quarantine Capsule (carries one mob), and the
break room: Cookies, Micro Chips, Space Bar, RAM Chop, Power Surge and Hotfix.

## Toward the suit

The four armor lines, the keycaps and the overclock dial are the suit's building blocks. When the suit arrives
(milestone 7), what you've already upgraded should carry over to it.

## Build order

Build one line completely first, to find out whether growing a tool is fun. The others reuse the same system.

| Step | Lines |
|---|---|
| **1** | The Switchblade, v1 to v3, with the Patch Bay, forks, overclocking, habits and the first gear research tab |
| **2** | One of each kind: Microkernel, Patch Cable, Safe Boots, Num Pad |
| **3** | Brute Force, Lag Spike, Dot Matrix, Fork Bomb, Personal Firewall |
| **4** | Phishing Rod, Dark Mode, Heat Sink, Short Circuits, Packet Sniffer, Thumb Drive |
| **5** | The hardest: Clipboard, Laser Pointer, Script |

Two rules from the mod's design notes still apply: names are computing wordplay, and nothing borrows from Tron, so
there are no thrown discs and no light trails.
