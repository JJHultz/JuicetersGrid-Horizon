# Gear plan (milestone 4)

**Built so far:** steps 1 and 2: the Switchblade, Microkernel, Patch Cable, Safe Boots and Num Pad lines, with the
Laser Printer, the Patch Bay, the Gear Panel and a research tab for each line. The rest is a plan, and its numbers are
starting points.

The idea: you craft a piece of gear once, then keep improving that same piece for the rest of the game. There are
19 of these **lines**, and each one starts simple.

## How a line grows

1. **Versions.** Every line has three: v1 (terminal era), v2 (rackmount era) and v3 (modern era). The
   **Laser Printer** makes v1: pick a blueprint, and its lasers build it in 15 seconds. To move up, put your gear on the
   **Patch Bay** with better parts. It gets a new look, and keeps its name, patches and habits.
2. **Patches.** Small upgrades between versions: v1.1, v1.2 and so on. You research a patch, then fit it at the
   Patch Bay, which also charges and repairs gear.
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

## The Microkernel, in full

A pocket multi-tool. One head is out at a time, and the others fold into the handle. Crouch and use it (or press the
fold key) to turn to the next one; from v2 it picks the right one by itself.

| Version | What you get |
|---|---|
| **v1.0 Microkernel** | Made from an iron axe, an iron shovel and Microchips. Axe and shovel heads. Mining speed 7, axe hits for 9. |
| v1.1 Crop Tool | Adds a hoe. |
| v1.2 Ctrl+X | Adds shears. |
| v1.3 CD Burner | Adds a lighter. |
| v1.4 Bit Bucket | Adds a bucket that never fills up and never runs out of water. Anything else it picks up is gone for good. |
| **v2.0 Swiss Army Kernel** | Powered. Mining speed 8.5. Picks the right head for what you look at. Overclocks up to step 3. |
| *Fork: Tree Traversal* | Fells the whole tree. |
| *Fork: Server Farm* | Harvests a 9x9 field and replants it. The hoe tills 3x3. |
| v2.1 Flat File | The shovel digs 3x3. |
| v2.2 Growth Hack | Use the hoe on a plant: charge works as bone meal. |
| **v3.0 Monolithic Kernel** | Mining speed 10, mines what netherite can. Both forks at once. Overclocks up to step 5. |
| v3.1 Spam Filter | A junk list. What's on it is thrown away before it drops. |
| v3.2 Kernel Panic | Ten seconds in which wood, dirt, leaves and plants break at a touch. |

## The Patch Cable, in full

A whip made of network cable. Every hit pulls the target to you, unless you crouch.

| Version | What you get |
|---|---|
| **v1.0 Patch Cable** | Made from PoE Cable, a lead and Microchips. 5 damage at up to 7 blocks. |
| v1.1 Extension Cord | Reaches 3 blocks further. |
| v1.2 Crimped Ends | Hits with the last quarter of its reach do 50% more. |
| v1.3 Cable Ties | What it pulls in is tied down for two seconds. |
| **v2.0 Cat-6 o' Nine Tails** | Powered. 6.5 damage at 8 blocks, and the tails hit up to nine mobs in front of you. |
| *Fork: Daisy Chain* | Lightning jumps from each target to four more. |
| *Fork: Uplink* | Right click: it pulls you to where it lands. |
| v2.1 Unplugged | Sometimes takes what a mob is holding. |
| v2.2 Loopback | Items and experience lying in reach come back with it. |
| v2.3 Broadcast Storm | Five seconds of whirling that hits everything around you. |
| **v3.0 Fiber Optic** | 8 damage at 16 blocks, and the next strike is ready almost at once. Both forks. |
| v3.1 Total Reflection | Goes through what it hits, and bounces off walls. |
| v3.2 Dark Fiber | What it hits loses sight of you for five seconds. |

## The Safe Boots, in full

| Version | What you get |
|---|---|
| **v1.0 Safe Boots** | Made from iron boots, leather and Microchips. Half the fall damage. |
| v1.1 Soft Reset | No fall damage at all. |
| v1.2 Bootstraps | Walk up full blocks without jumping. |
| v1.3 Cold Boot | Hot floors and freezing can't hurt you. |
| **v2.0 Dual Boots** | Powered. Protect like diamond. Jump again in the air. Each overclock step makes you walk 5% faster. |
| *Fork: Sticky Keys* | Walk into a wall to walk up it. Crouch to hang on. |
| *Fork: Float* | Hold jump to fall slowly. You walk on water. |
| v2.1 Boot Loop | Land on a mob: it takes the fall, and you bounce. |
| v2.2 Fast Boot | Walk 15% faster. |
| v2.3 Jump Table | One more jump in the air. |
| **v3.0 Reboots** | Protect better than netherite. Both forks. With half a charge, dying restarts you at a saved spot (or your bed), with your items. |
| v3.1 Restore Point | Go back to your saved spot whenever you like. |
| v3.2 Safe Mode | After a restart, nothing can hurt you for ten seconds. |

Their habits are grounds: after 500 steps on a kind of block, they're 10% faster on it.

## The Num Pad, in full

It works from anywhere in your inventory. The number pad's keys fire its keycaps, or hold it and right click (crouch and
right click picks the next keycap). Fit keycaps on its page of the Gear Panel (K). The corner of the view shows which are
ready.

| Version | What you get |
|---|---|
| **v1.0 Num Pad** | Made from stone buttons, Copper Wire and Microchips. Holds 3 keycaps. |
| v1.1 Double Shot | Keycaps level up twice as fast. |
| **v2.0 Macro Pad** | Powered. Holds 6. Each overclock step makes cooldowns 10% shorter. |
| *Fork: Shortcut* | Cooldowns are 30% shorter. |
| *Fork: Key Combo* | Pick a keycap that fires along with any other. |
| v2.1 Anti-Ghosting | For a second after each keycap, nothing can hit you. |
| v2.2 N-Key Rollover | Finishing off a mob takes two seconds off every cooldown. |
| **v3.0 Mechanical Keyboard** | Holds 10. Both forks. |
| v3.1 Key Repeat | Every keycap can fire twice before it has to cool down. |

**Keycaps** are crafted one at a time and level up to 5 as you use them. A better level means a shorter cooldown, and
more range where that makes sense. A keycap keeps its level when you take it out.

| Keycap | What it does |
|---|---|
| Shift | Blink forward |
| Esc | Up to the surface |
| Home | Back to your bed |
| Caps Lock | A shout that knocks things back |
| Page Up | Up a floor. Crouch: down a floor |
| Pause | Freezes the mobs around you |
| Ctrl+Z | Back where you were 5 seconds ago, with the health you had |
| Alt+Tab | Swaps places with what you look at |
| Print Screen | Leaves a decoy of you, which mobs go for |

## The other 14 lines

Most of the first list is still here, as versions, patches and forks.

### Tools

| Line | v1 | v2 | Fork | v3 |
|---|---|---|---|---|
| **Phishing Rod → Spear Phishing Rod → Whaling Rod** | Fish, and sometimes free research data | Choose what you're fishing for | *Botnet* casts several lines, or *Bait and Switch* trades fish for treasure | Both, and it can reel in mobs |
| **Clipboard → Find and Replace → Copy and Paste** | Places blocks in rows | Swaps one block for another across a patch | *Undo History* takes back your last changes, or *Autofill* fills walls and floors | Copies a small build and pastes it |

### Weapons

| Line | v1 | v2 | Fork | v3 |
|---|---|---|---|---|
| **Brute Force → Dictionary Attack → Rainbow Table** | Mace. Each hit in a row on one target does more | Remembers the mobs it has beaten and starts stronger against them | *Stack Smash* slams a shockwave, or *Password Spray* spreads your streak to mobs nearby | Both at once |
| **Lag Spike → Packet Loss → Time Out** | Spear. The target stutters back to where it was a second ago | Some of the target's hits don't land | *Latency* delivers damage late, with interest, or *Throttle* slows everything round the target | Freezes a whole group |
| **Dot Matrix → Inkjet → Thermal Printer** | Shotgun that sprays copper pins | Rapid spray in four inks, each with its own effect | *Draft Mode* shoots faster, or *Best Quality* fires one heavy long-range shot | A beam that burns hotter the longer it's on target |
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

### Gadgets

| Line | v1 | v2 | Fork | v3 |
|---|---|---|---|---|
| **Packet Sniffer → Deep Packet Inspector → Intrusion Detector** | The one you have now. Patches add Grep (outlines matching ores), Ping (outlines mobs) and Traceroute (a trail to your last death) | The one you have now | *Full-Text Search* looks for several ores at once, or *Surveillance* follows marked mobs | Both, and it scans while you walk |
| **Thumb Drive → Backup Drive → Cloud Drive** | Backpack with 9 slots. A patch adds an item magnet | 27 slots | *Compression* makes stacks bigger, or *Auto-Sort* keeps it tidy | Opens your network's storage from anywhere (needs Save As, milestone 5) |
| **Script → Daemon → Root Daemon** | A small floating helper that picks things up | Fights beside you | *Guard* protects you, or *Courier* carries items home | Both, with two helpers |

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
