"""The gear lines' art and data (docs/GEAR.md), which the NeoForge mod never had.

Called by tools/gen_content.py. The Switchblade is drawn here pixel by pixel, upright, as separate parts (hilt,
blade segments, glowing edges, status lights), and each part becomes a model of thin boxes. The game poses the
parts from code (src/switchblade.rs), which is what folds it.
"""
import json
import math
import os

from PIL import Image

MOD = "juicetersgrid"

# --- the gear this port adds -----------------------------------------------------------------------------

# Item id -> English name, its durability, and the numbers its tool component starts with (closed: a sword).
SWITCHBLADES = [
    {"id": "switchblade", "name": "Switchblade", "durability": 500, "rarity": "common"},
    {"id": "managed_switchblade", "name": "Managed Switchblade", "durability": 1400, "rarity": "uncommon"},
    {"id": "core_switchblade", "name": "Core Switchblade", "durability": 2600, "rarity": "rare"},
]
GEAR_ITEMS = [g["id"] for g in SWITCHBLADES]

# Patch id (its research node's) -> its English name and what it does, as src/gear.rs orders them.
PATCHES = {
    "oiled_hinges": ("Oiled Hinges", "Folds twice as fast. First hit after a fold: +50% damage."),
    "wide_arc": ("Wide Arc", "The open sweep reaches a block further, at full damage."),
    "hard_tip": ("Hard Tip", "Mines what a diamond pickaxe can."),
    "batch_job": ("Batch Job", "Open, it mines 3x3 or a whole ore vein."),
    "blade_server": ("Blade Server", "Sweeps hit crowds harder. Closed, right click lunges."),
    "turbo_button": ("Turbo Button", "Five seconds with almost no attack cooldown."),
    "direct_memory_access": ("Direct Memory Access", "What you mine goes straight to your inventory."),
    "lossless_lossy": ("Lossless / Lossy", "Silk Touch or Fortune, whichever you pick."),
    "regenerative_hinges": ("Regenerative Hinges", "Folding and finishing off mobs put charge back."),
    "detached_process": ("Detached Process", "The blades fly off to fight or mine for ten seconds."),
}

# The gear research tab: (id, column, row, KB, cycles, needs, icon, what it unlocks, title, what it's about).
# Version 1's patches, then version 2's forks and patches, hang off the line from one version to the next.
NODES = [
    ("switchblade", 0, 1, 64, 120_000, ["rack_em_up"], "switchblade", ["switchblade", "patch_bay"], "Double-Edged",
     "A sword with two hinges. Fold it open and it mines and sweeps. A fabricator makes it; a Patch Bay looks after it."),
    ("oiled_hinges", 1, 0, 48, 100_000, ["switchblade"], "minecraft:slime_ball", ["oiled_hinges"], "Hinge Benefits",
     "Folds twice as fast, and the first hit after a fold does 50% more damage."),
    ("wide_arc", 1, 2, 64, 140_000, ["switchblade"], "minecraft:iron_sword", ["wide_arc"], "Arc Angle",
     "The open sweep reaches a block further and hits everything for full damage."),
    ("hard_tip", 1, 3, 96, 200_000, ["switchblade"], "minecraft:diamond", ["hard_tip"], "Tip of the Iceberg",
     "A diamond tip: the open form mines what a diamond pickaxe can."),
    ("managed_switchblade", 2, 1, 192, 480_000, ["switchblade", "flip_the_switch"], "managed_switchblade",
     ["managed_switchblade"], "Middle Management",
     "Version 2 runs on power, folds itself to suit the job and takes an overclock."),
    ("batch_job", 3, 0, 192, 440_000, ["managed_switchblade"], "minecraft:piston", ["batch_job"], "Bulk Discount",
     "One of version 2's two forks: the open form mines 3x3, or follows a whole ore vein."),
    ("blade_server", 3, 2, 192, 440_000, ["managed_switchblade"], "blade_chassis", ["blade_server"], "Serves You Right",
     "One of version 2's two forks: crowded sweeps hit harder, and the closed form lunges."),
    ("turbo_button", 4, 0, 256, 600_000, ["managed_switchblade"], "minecraft:stone_button", ["turbo_button"],
     "Press to Impress", "Five seconds with almost no attack cooldown. Then it has to cool down."),
    ("direct_memory_access", 4, 2, 384, 800_000, ["managed_switchblade"], "ddr_dimm", ["direct_memory_access"],
     "Cut Out the Middleman", "What you mine skips the ground and goes straight into your inventory."),
    ("lossless_lossy", 4, 3, 512, 1_000_000, ["managed_switchblade"], "hard_drive", ["lossless_lossy"],
     "Compression Session", "Silk Touch or Fortune III, whichever you pick, whenever you like."),
    ("core_switchblade", 5, 1, 4096, 3_000_000, ["managed_switchblade", "state_of_the_art"], "core_switchblade",
     ["core_switchblade"], "Core Strength",
     "Version 3: both forks at once, netherite mining, and an overclock that goes to 5."),
    ("regenerative_hinges", 6, 0, 5120, 3_500_000, ["core_switchblade"], "minecraft:amethyst_shard",
     ["regenerative_hinges"], "What Goes Around", "Folding it, and finishing off mobs with it, put charge back."),
    ("detached_process", 6, 2, 6144, 4_000_000, ["core_switchblade"], "minecraft:ender_pearl", ["detached_process"],
     "Split Personality", "Both blades fly off and fight or mine beside you for ten seconds."),
]

# A pixel of the drawings is half a model unit (1/32 block), on a canvas this many pixels square.
CANVAS = 48
UNIT = 0.5
MID = CANVAS // 2
# Rows from the bottom of the canvas: the sword is 40 pixels tall.
BOTTOM = 4
HINGE = BOTTOM + 32
BLADE = 20
SPLIT = 10
# How many poses the fold has, closed and open included.
FRAMES = 17

STYLES = [
    {   # Terminal era: beige plastic, grey steel, green phosphor.
        "body": (176, 180, 178), "dark": (124, 128, 128), "edge": (230, 234, 230), "rib": (164, 148, 116),
        "spine": (214, 200, 166), "spine2": (164, 148, 116), "grip": (96, 84, 70), "grip2": (66, 56, 46),
        "out": (46, 44, 40), "panel": (22, 32, 26), "gap": 0,
        "width": [3, 4, 4, 5, 5, 5, 5, 5, 5, 5, 5, 5, 4, 4, 4, 3, 3, 2, 2, 1],
    },
    {   # Rackmount era: black steel with vents, amber.
        "body": (84, 89, 99), "dark": (50, 53, 61), "edge": (208, 214, 224), "rib": (112, 118, 130),
        "spine": (156, 162, 172), "spine2": (98, 103, 113), "grip": (40, 42, 49), "grip2": (25, 26, 31),
        "out": (20, 21, 25), "panel": (16, 17, 21), "gap": 0,
        "width": [4, 4, 5, 5, 6, 6, 6, 6, 5, 6, 6, 5, 6, 5, 5, 4, 4, 3, 2, 1],
    },
    {   # Modern era: violet crystal on white ceramic, its blades floating off the spine.
        "body": (150, 110, 226), "dark": (104, 70, 188), "edge": (246, 240, 255), "rib": (196, 168, 250),
        "spine": (234, 234, 247), "spine2": (160, 160, 196), "grip": (64, 56, 92), "grip2": (42, 36, 64),
        "out": (40, 30, 66), "panel": (26, 20, 44), "gap": 1,
        "width": [3, 4, 5, 5, 6, 6, 6, 6, 6, 6, 5, 5, 5, 4, 4, 4, 3, 3, 2, 1],
    },
]


def hilt(s):
    """Grip, guard, spine, hinges and the fixed tip. Returns pixels keyed by (x from the middle, row)."""
    px = {}

    def row(y, half, colour, shade=None):
        for x in range(-half, half):
            px[(x, y)] = shade if shade and x == half - 1 else colour

    y = BOTTOM
    row(y, 2, s["spine2"])
    for y in range(BOTTOM + 1, BOTTOM + 8):
        row(y, 1, s["grip2"] if y % 2 else s["grip"], s["grip2"])
    row(BOTTOM + 8, 4, s["spine2"])
    row(BOTTOM + 9, 5, s["spine"], s["spine2"])
    row(BOTTOM + 10, 4, s["spine"], s["spine2"])
    for x in range(-2, 2):
        px[(x, BOTTOM + 9)] = s["panel"]
    for y in range(BOTTOM + 11, HINGE):
        row(y, 1, s["spine"], s["spine2"])
    tip = [3, 3, 2, 2, 2, 1, 1, 1]
    for i, half in enumerate(tip):
        y = HINGE + 1 + i
        row(y, half, s["body"])
        px[(-half, y)] = s["edge"]
        px[(half - 1, y)] = s["edge"]
    return px


def hinges(s):
    px = {}
    for y in (HINGE - 1, HINGE, HINGE + 1):
        for x in (-3, -2, -1, 0, 1, 2):
            middle = y == HINGE and x in (-2, 1)
            px[(x, y)] = s["spine"] if middle else s["spine2"]
    return px


def blade(s):
    """The right half, hanging from its hinge: its steel, and its inner edge, which lights up when it's open."""
    steel, glow = {}, {}
    inner = 1 + s["gap"]
    for i, width in enumerate(s["width"]):
        y = HINGE - 1 - i
        for k in range(width):
            x = inner + k
            if k == 0:
                glow[(x, y)] = (255, 255, 255)
            elif k == width - 1:
                steel[(x, y)] = s["edge"]
            elif k == width - 2 and width > 3:
                steel[(x, y)] = s["body"]
            else:
                steel[(x, y)] = s["rib"] if i % 5 == 3 else s["dark"]
    return steel, glow


def lights(s):
    px = {(x, BOTTOM + 9): (255, 255, 255) for x in (-2, 0)}
    px[(1, BOTTOM + 9)] = (255, 255, 255)
    for y in range(BOTTOM + 14, HINGE - 2, 4):
        px[(-1, y)] = (255, 255, 255)
    return px


def mirror(px):
    return {(-1 - x, y): c for (x, y), c in px.items()}


def part(of, keep):
    return {p: c for p, c in of.items() if keep(p)}


def save_part(assets, name, px, depth, glow=False):
    """One part: its texture, and a model with a thin box for every run of pixels in a row."""
    image = Image.new("RGBA", (CANVAS, CANVAS), (0, 0, 0, 0))
    for (x, y), colour in px.items():
        image.putpixel((x + MID, CANVAS - 1 - y), tuple(colour) + (255,))
    texture = os.path.join(assets, "textures", "item", "gear", name + ".png")
    os.makedirs(os.path.dirname(texture), exist_ok=True)
    image.save(texture)

    uv = 16 / CANVAS
    elements = []
    for y in sorted({y for _, y in px}):
        xs = sorted(x for x, row in px if row == y)
        runs = []
        for x in xs:
            if runs and runs[-1][1] == x - 1:
                runs[-1][1] = x
            else:
                runs.append([x, x])
        for a, b in runs:
            u0, u1 = (a + MID) * uv, (b + 1 + MID) * uv
            v0, v1 = (CANVAS - 1 - y) * uv, (CANVAS - y) * uv
            near = lambda u: round(u, 4)
            face = lambda box: {"uv": [near(n) for n in box], "texture": "#t", **({"tintindex": 0} if glow else {})}
            faces = {
                "south": face([u0, v0, u1, v1]),
                "north": face([u1, v0, u0, v1]),
                "west": face([u0, v0, u0 + uv, v1]),
                "east": face([u1 - uv, v0, u1, v1]),
            }
            if any((x, y + 1) not in px for x in range(a, b + 1)):
                faces["up"] = face([u0, v0, u1, v1])
            if any((x, y - 1) not in px for x in range(a, b + 1)):
                faces["down"] = face([u0, v0, u1, v1])
            element = {
                "from": [8 + a * UNIT, (y - BOTTOM - 20) * UNIT + 8, 8 - depth / 2],
                "to": [8 + (b + 1) * UNIT, (y + 1 - BOTTOM - 20) * UNIT + 8, 8 + depth / 2],
                "faces": faces,
            }
            if glow:
                element["light_emission"] = 15
                element["shade"] = False
            elements.append(element)
    path = f"{MOD}:item/gear/{name}"
    write_json(os.path.join(assets, "models", "item", "gear", name + ".json"),
               {"textures": {"t": path, "particle": path}, "elements": elements})


def write_json(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        json.dump(value, f, separators=(",", ":"), ensure_ascii=False)
        f.write("\n")


def display(open_):
    """Where hands and slots hold it: the game's own places for a sword, and a smaller icon the wider it opens."""
    icon = 0.92 - 0.24 * open_
    return {
        "gui": {"rotation": [0, 0, 0], "translation": [-1.6 * open_, -1.2 * open_, 0], "scale": [icon] * 3},
        "ground": {"rotation": [0, 0, 0], "translation": [0, 2, 0], "scale": [0.55] * 3},
        "fixed": {"rotation": [0, 180, 0], "scale": [0.95] * 3},
        "head": {"rotation": [0, 180, 0], "translation": [0, 13, 7], "scale": [1, 1, 1]},
        "thirdperson_righthand": {"rotation": [0, -90, 55], "translation": [0, 4.4, 0.6], "scale": [0.95] * 3},
        "thirdperson_lefthand": {"rotation": [0, 90, -55], "translation": [0, 4.4, 0.6], "scale": [0.95] * 3},
        # Turned a little toward the player, so both blades show. The left hand's is its exact mirror image: the
        # game negates the last two turns there, and the sword, which leans right, has to lean left first.
        "firstperson_righthand": {"rotation": [0, -78, 22], "translation": [-0.4, 2.8, -2.2], "scale": [0.66] * 3},
        "firstperson_lefthand": {"rotation": [0, -78, -68], "translation": [-0.4, 2.8, -2.2], "scale": [0.66] * 3},
    }


# Item models that aren't an item's own: what an item display shows.
MODEL_ONLY = ["core_blade_r", "core_blade_l"]


def detached_blades(assets):
    """A Core Switchblade's halves by themselves, for the item displays they fly as (src/detached.rs)."""
    for side in "rl":
        parts = [{"type": "minecraft:model", "model": f"{MOD}:item/gear/switchblade_3_{p}_{side}"} for p in ("root", "end")]
        parts += [{"type": "minecraft:model", "model": f"{MOD}:item/gear/switchblade_3_{p}_glow_{side}",
                   "tints": [{"type": "minecraft:constant", "value": 0xFF78D6}]} for p in ("root", "end")]
        write_json(os.path.join(assets, "items", f"core_blade_{side}.json"),
                   {"model": {"type": "minecraft:composite", "models": parts}})


def switchblade_art(assets):
    detached_blades(assets)
    for version, style in enumerate(STYLES, 1):
        steel, glow = blade(style)
        upper = lambda p: p[1] >= HINGE - SPLIT - 1
        lower = lambda p: p[1] < HINGE - SPLIT
        name = f"switchblade_{version}"
        save_part(assets, f"{name}_hilt", hilt(style), 1.0)
        save_part(assets, f"{name}_hinges", hinges(style), 1.6)
        save_part(assets, f"{name}_lights", lights(style), 1.1, glow=True)
        for side, turn in (("r", lambda p: p), ("l", mirror)):
            save_part(assets, f"{name}_root_{side}", turn(part(steel, upper)), 0.8)
            save_part(assets, f"{name}_end_{side}", turn(part(steel, lower)), 0.7)
            save_part(assets, f"{name}_root_glow_{side}", turn(part(glow, upper)), 0.82, glow=True)
            save_part(assets, f"{name}_end_glow_{side}", turn(part(glow, lower)), 0.72, glow=True)

        entries = []
        for frame in range(FRAMES):
            open_ = frame / (FRAMES - 1)
            base = f"switchblade_{version}_base_{frame}"
            hilt_texture = f"{MOD}:item/gear/{name}_hilt"
            write_json(os.path.join(assets, "models", "item", "gear", base + ".json"),
                       {"gui_light": "front", "textures": {"particle": hilt_texture}, "display": display(open_)})
            entries.append({"threshold": round((frame - 0.5) / (FRAMES - 1), 5) if frame else 0.0, "model": {
                "type": "minecraft:special", "base": f"{MOD}:item/gear/{base}",
                "model": {"type": f"{MOD}:switchblade", "version": version, "open": open_}}})
        write_json(os.path.join(assets, "items", SWITCHBLADES[version - 1]["id"] + ".json"),
                   {"model": {"type": "minecraft:range_dispatch", "property": f"{MOD}:fold",
                              "entries": entries, "fallback": entries[0]["model"]}})


def sword_tool(tier_speed=1.5):
    """Closed, it digs as a sword does. Opening it puts a pickaxe's rules on the stack (src/gear.rs)."""
    return {"rules": [{"blocks": "minecraft:cobweb", "speed": 15.0, "correct_for_drops": True},
                      {"blocks": "#minecraft:sword_efficient", "speed": tier_speed}],
            "damage_per_block": 2, "can_destroy_blocks_in_creative": False}


def item_file(gear):
    return {
        "template": "minecraft:iron_sword",
        "max_stack_size": 1,
        "rarity": gear["rarity"],
        "components": {
            "minecraft:max_damage": gear["durability"],
            "minecraft:tool": sword_tool(),
            "minecraft:enchantable": {"value": 14},
        },
    }


def lang():
    names = {f"item.{MOD}.{g['id']}": g["name"] for g in SWITCHBLADES}
    names.update({
        f"key.{MOD}.gear_fold": "Fold Gear",
        f"key.{MOD}.gear_turbo": "Turbo Button",
        f"key.{MOD}.gear_detach": "Detached Process",
        f"key.{MOD}.gear_panel": "Gear Panel",
        f"{MOD}.gear.turbo": "Turbo!",
        f"{MOD}.gear.turbo_wait": "Turbo Button: ready in %s s",
        f"{MOD}.gear.detach": "Blades detached",
        f"{MOD}.gear.detach_wait": "Detached Process: ready in %s s",
        f"{MOD}.gear.no_charge": "Not enough charge",
        f"{MOD}.gear.overheated": "Overheated: half speed until it cools",
        f"{MOD}.gear.cooled": "Cooled down",
        f"{MOD}.gear.learned": "New habit: %s",
        f"{MOD}.gear.version": "Version %s, %s",
        f"{MOD}.gear.open": "open",
        f"{MOD}.gear.closed": "closed",
        f"{MOD}.gear.worn_out": "Shut down: repair it at a Patch Bay",
        f"{MOD}.gear.charge": "Charge: %s / %s FE",
        f"{MOD}.gear.overclock": "Overclock: %s of %s",
        f"{MOD}.gear.part": "Runs on: %s",
        f"{MOD}.gear.patch": "Patch: %s",
        f"{MOD}.gear.habit": "Habit: %s (+10%%)",
        f"{MOD}.gear.patch_key": "Patch: %s (%s)",
        f"{MOD}.gear.how": "%s or crouch + use to fold",
        f"{MOD}.gear.panel": "%s for its settings",
    })
    for node, *_, title, about in NODES:
        names[f"{MOD}.research.{node}.name"] = title
        names[f"{MOD}.research.{node}.desc"] = about
    names.update({
        f"{MOD}.research.tree.0": "Main",
        f"{MOD}.research.tree.1": "Gear",
        f"block.{MOD}.patch_bay": "Patch Bay",
        f"container.{MOD}.patch_bay": "Patch Bay",
        f"{MOD}.patch_bay.gear": "Gear",
        f"{MOD}.patch_bay.part": "Part",
        f"{MOD}.patch_bay.empty.1": "Put a piece of gear",
        f"{MOD}.patch_bay.empty.2": "in the gear slot",
        f"{MOD}.patch_bay.fit": "Fit",
        f"{MOD}.patch_bay.take_out": "Eject",
        f"{MOD}.patch_bay.fitted": "Fitted",
        f"{MOD}.patch_bay.built_in": "Built in",
        f"{MOD}.patch_bay.locked": "Locked",
        f"{MOD}.patch_bay.open": "Open",
        f"{MOD}.patch_bay.v2": "Needs V2",
        f"{MOD}.patch_bay.v3": "Needs V3",
        f"{MOD}.patch_bay.part.later": "Version 2 and up run on rack parts.",
        f"{MOD}.patch_bay.part.cpu": "A CPU mines faster. Put one in the part slot.",
        f"{MOD}.patch_bay.part.power": "A PSU holds more charge. Put one in the part slot.",
        f"{MOD}.patch_bay.part.cooler": "A cooler sheds heat. Put one in the part slot.",
        f"{MOD}.patch_bay.part.cpu.has": "Mines %s%% faster.",
        f"{MOD}.patch_bay.part.power.has": "Holds %s FE in all.",
        f"{MOD}.patch_bay.part.cooler.has": "Sheds %s heat a second in all.",
    })
    names.update({f"{MOD}.gear_panel.{k}": v for k, v in {
        "empty": "Hold a piece of gear", "wear": "Health", "charge": "Charge", "heat": "Heat",
        "overclock": "Overclock", "mines": "Mines", "drops": "Drops", "folds": "Folds",
        "area": "3x3", "vein": "Vein", "single": "Single", "lossless": "Lossless", "lossy": "Lossy", "plain": "Plain",
        "itself": "By itself", "by_hand": "By hand", "stock": "Stock speed: no extra heat",
        "clocked": "Mines +%s%%, cooldown -%s%%", "needs.v2": "Needs version 2",
        "needs.batch_job": "Needs Batch Job", "needs.lossless_lossy": "Needs Lossless / Lossy",
        "habits": "Habits", "habits.none": "It gets better at what you use it on most",
    }.items()})
    for patch, (name, what) in PATCHES.items():
        names[f"{MOD}.gear.patch.{patch}"] = name
        names[f"{MOD}.gear.patch.{patch}.what"] = what
    return names


# --- the Patch Bay ---------------------------------------------------------------------------------------

PORT_BLOCKS = ["patch_bay"]

PATCH_BAY_RECIPE = {
    "type": f"{MOD}:researched_shaped", "research": "switchblade", "category": "misc",
    "pattern": ["MCM", "ITI", "IRI"],
    "key": {"M": f"{MOD}:microchip", "C": f"{MOD}:copper_wire", "I": "minecraft:iron_ingot",
            "T": "minecraft:smithing_table", "R": "minecraft:redstone_block"},
    "result": {"id": f"{MOD}:patch_bay", "count": 1},
}

STEEL, STEEL_LIGHT, STEEL_DARK = (138, 145, 152), (185, 190, 196), (92, 99, 108)
BLACK, JACK = (42, 46, 51), (20, 26, 34)
CABLES = [(214, 90, 74), (74, 130, 214), (240, 190, 70), (96, 190, 120)]


def patch_bay_art(assets):
    """A workbench with a patch panel along its back: jacks, and coloured cables between them."""
    def sheet(base):
        image = Image.new("RGBA", (16, 16), base + (255,))
        for y in range(16):
            for x in range(16):
                n = (x * 7 + y * 13 + x * y * 3) % 5 - 2
                image.putpixel((x, y), tuple(max(0, min(255, c + n)) for c in base) + (255,))
        return image

    def box(image, x0, y0, x1, y1, colour):
        for y in range(y0, y1 + 1):
            for x in range(x0, x1 + 1):
                image.putpixel((x, y), colour + (255,))

    def edges(image, top=0):
        box(image, 0, top, 15, top, STEEL_LIGHT)
        box(image, 0, 15, 15, 15, STEEL_DARK)
        box(image, 0, top, 0, 15, STEEL_LIGHT)
        box(image, 15, top, 15, 15, STEEL_DARK)

    # The cabinet's faces use the lower ten rows; the panel's the upper six.
    side = sheet(STEEL)
    edges(side, 6)
    for y in (9, 11, 13):
        box(side, 4, y, 11, y, BLACK)
    front = sheet(STEEL)
    edges(front, 6)
    box(front, 2, 8, 13, 10, STEEL_LIGHT)
    box(front, 2, 12, 13, 14, STEEL_LIGHT)
    for y in (9, 13):
        box(front, 6, y, 9, y, STEEL_DARK)
    box(front, 2, 11, 13, 11, STEEL_DARK)
    top = sheet((58, 92, 128))
    for edge in ((0, 0, 15, 0), (0, 15, 15, 15), (0, 0, 0, 15), (15, 0, 15, 15)):
        box(top, *edge, STEEL_LIGHT)
    for n in range(3, 13, 3):
        box(top, n, 2, n, 11, (72, 108, 146))
        box(top, 2, n - 1, 13, n - 1, (72, 108, 146))

    def panel(on):
        image = sheet(BLACK)
        box(image, 0, 0, 15, 0, STEEL_LIGHT)
        for x in range(2, 14, 2):
            box(image, x, 1, x, 1, (74, 240, 120) if on and x % 4 == 2 else (34, 70, 44))
            box(image, x, 2, x, 2, JACK)
            box(image, x, 4, x, 4, JACK)
        for i, (a, b) in enumerate(((2, 6), (4, 12), (8, 10))):
            colour = CABLES[i]
            box(image, a, 2, a, 3, colour)
            box(image, a, 3, b, 3, colour)
            box(image, b, 3, b, 4, colour)
        return image

    plain = sheet(STEEL)
    edges(plain)
    textures = {"side": side, "front": front, "top": top, "panel": panel(False), "panel_on": panel(True), "plain": plain}
    folder = os.path.join(assets, "textures", "block")
    for name, image in textures.items():
        image.save(os.path.join(folder, f"patch_bay_{name}.png"))

    def face(texture, uv, cull=None):
        return {"uv": uv, "texture": "#" + texture, **({"cullface": cull} if cull else {})}

    def model(on):
        tex = {n: f"{MOD}:block/patch_bay_{n}" for n in ("side", "front", "top", "plain")}
        tex["panel"] = f"{MOD}:block/patch_bay_panel" + ("_on" if on else "")
        tex["particle"] = tex["side"]
        cabinet = {"from": [0, 0, 0], "to": [16, 10, 16], "faces": {
            "north": face("front", [0, 6, 16, 16], "north"), "south": face("side", [0, 6, 16, 16], "south"),
            "west": face("side", [0, 6, 16, 16], "west"), "east": face("side", [0, 6, 16, 16], "east"),
            "up": face("top", [0, 0, 16, 16]), "down": face("plain", [0, 0, 16, 16], "down")}}
        back = {"from": [0, 10, 13], "to": [16, 16, 16], "faces": {
            "north": face("panel", [0, 0, 16, 6]), "south": face("plain", [0, 0, 16, 6], "south"),
            "west": face("plain", [0, 0, 3, 6], "west"), "east": face("plain", [13, 0, 16, 6], "east"),
            "up": face("plain", [0, 0, 16, 3], "up")}}
        posts = [{"from": [x, 10, 7], "to": [x + 1, 12, 10], "faces": {
            d: face("plain", [1, 1, 2, 3]) for d in ("north", "south", "west", "east", "up")}} for x in (3, 12)]
        return {"parent": "minecraft:block/block", "textures": tex, "elements": [cabinet, back, *posts]}

    for suffix, on in (("", False), ("_on", True)):
        write_json(os.path.join(assets, "models", "block", f"patch_bay{suffix}.json"), model(on))
    write_json(os.path.join(assets, "items", "patch_bay.json"),
               {"model": {"type": "minecraft:model", "model": f"{MOD}:block/patch_bay"}})
    patch_bay_screen(assets)
    gear_panel_screen(assets)


def patch_bay_blockstate():
    variants = {}
    for facing, turn in (("north", 0), ("east", 90), ("south", 180), ("west", 270)):
        for lit, suffix in (("false", ""), ("true", "_on")):
            model = {"model": f"{MOD}:block/patch_bay{suffix}"}
            variants[f"facing={facing},lit={lit}"] = {**model, "y": turn} if turn else model
    return {"variants": variants}


def patch_bay_shapes():
    """The bench, and the panel along its back, whichever way it faces."""
    bench = [0, 0, 0, 1, 0.625, 1]
    back = {"north": [0, 0.625, 0.8125, 1, 1, 1], "south": [0, 0.625, 0, 1, 1, 0.1875],
            "east": [0, 0.625, 0, 0.1875, 1, 1], "west": [0.8125, 0.625, 0, 1, 1, 1]}
    return {"properties": ["facing"], "values": {f: [bench, b] for f, b in back.items()}}


SCREEN = (314, 192)


def beige_panel(width, height):
    """A screen's background in the beige of the fabricators', and what draws slots and CRTs on it."""
    image = Image.new("RGBA", (width, height), (0, 0, 0, 0))

    def box(x, y, w, h, colour):
        for j in range(y, y + h):
            for i in range(x, x + w):
                image.putpixel((i, j), colour + (255,))

    box(0, 0, width, height, (0, 0, 0))
    box(1, 1, width - 2, height - 2, (235, 225, 200))
    box(3, 3, width - 4, height - 4, (181, 166, 132))
    for y in range(3, height - 3):
        for x in range(3, width - 3):
            n = (x * 5 + y * 11 + x * y) % 5 - 2
            image.putpixel((x, y), (216 + n, 203 + n, 171 + n, 255))

    def hole(x, y):
        box(x - 1, y - 1, 18, 18, (255, 255, 255))
        box(x - 1, y - 1, 17, 17, (55, 55, 55))
        box(x, y, 16, 16, (139, 139, 139))

    def crt(x, y, w, h):
        box(x - 1, y - 1, w + 2, h + 2, (139, 124, 92))
        box(x, y, w, h, (26, 26, 20))
        for j in range(y + 1, y + h - 1):
            box(x + 1, j, w - 2, 1, (17, 26, 18) if j % 2 else (11, 20, 12))

    return image, hole, crt


def gear_panel_screen(assets):
    image, _, crt = beige_panel(222, 176)
    crt(8, 17, 206, 151)
    image.save(os.path.join(assets, "textures", "gui", "gear_panel.png"))


def patch_bay_screen(assets):
    """Two slots, two CRTs and the inventory."""
    width, height = SCREEN
    image, hole, crt = beige_panel(width, height)
    hole(13, 23)
    hole(13, 63)
    crt(38, 17, 132, 78)
    crt(176, 17, 130, 167)
    for row in range(3):
        for column in range(9):
            hole(8 + column * 18, height - 82 + row * 18)
    for column in range(9):
        hole(8 + column * 18, height - 24)
    image.save(os.path.join(assets, "textures", "gui", "patch_bay.png"))


def item_tags():
    """Enchanting and everything else that asks what kind of tool it is: it's a sword and a pickaxe."""
    ids = [f"{MOD}:{g['id']}" for g in SWITCHBLADES]
    return {"swords": ids, "pickaxes": ids}


if __name__ == "__main__":
    raise SystemExit("Run tools/gen_content.py: it calls this.")
