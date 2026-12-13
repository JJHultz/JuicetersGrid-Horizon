"""The Microkernel line's art and data (docs/GEAR.md): a handle shaped like a chip, and six heads that fold into it."""
from gear_draw import BOTTOM, MOD, art, folding_item, in_hand, save_part

GEAR = [
    {"id": "microkernel", "name": "Microkernel", "durability": 500, "rarity": "common"},
    {"id": "swiss_army_kernel", "name": "Swiss Army Kernel", "durability": 1400, "rarity": "uncommon"},
    {"id": "monolithic_kernel", "name": "Monolithic Kernel", "durability": 2600, "rarity": "rare"},
]
# What enchanting and the rest of the game take it for.
TAGS = ["axes", "shovels", "hoes"]


def components(_):
    """New, its axe is out; another head puts its own rules on the stack (src/gear.rs)."""
    return {
        "minecraft:tool": {
            "rules": [{"blocks": "#minecraft:incorrect_for_iron_tool", "correct_for_drops": False},
                      {"blocks": "#minecraft:mineable/axe", "speed": 7.0, "correct_for_drops": True}],
            "damage_per_block": 1, "can_destroy_blocks_in_creative": True},
        "minecraft:weapon": {"item_damage_per_attack": 1, "disable_blocking_for_seconds": 5.0},
    }


PATCHES = {
    "crop_tool": ("Crop Tool", "Adds a hoe."),
    "ctrl_x": ("Ctrl+X", "Adds shears."),
    "cd_burner": ("CD Burner", "Adds a lighter."),
    "bit_bucket": ("Bit Bucket", "Adds a bucket: endless water, and it never fills up."),
    "tree_traversal": ("Tree Traversal", "Fells the whole tree."),
    "server_farm": ("Server Farm", "Harvests a 9x9 field and replants it. Tills 3x3."),
    "flat_file": ("Flat File", "The shovel digs 3x3."),
    "growth_hack": ("Growth Hack", "Use the hoe on a plant: charge works as bone meal."),
    "spam_filter": ("Spam Filter", "Throws away what's on your junk list."),
    "kernel_panic": ("Kernel Panic", "Ten seconds of breaking soft blocks at a touch."),
}

NODES = [
    ("microkernel", 0, 1, 64, 120_000, ["switchblade"], "microkernel", ["microkernel"], "Small But Handy",
     "A pocket multi-tool with an axe and a shovel. Crouch and use it to turn to the next head."),
    ("crop_tool", 1, 0, 32, 80_000, ["microkernel"], "minecraft:iron_hoe", ["crop_tool"], "Select Your Field",
     "A hoe for the Microkernel."),
    ("ctrl_x", 1, 2, 32, 80_000, ["microkernel"], "minecraft:shears", ["ctrl_x"], "Cutting Edge",
     "Shears for the Microkernel. No pasting yet."),
    ("cd_burner", 1, 3, 48, 100_000, ["microkernel"], "minecraft:flint_and_steel", ["cd_burner"], "Burn After Reading",
     "A lighter for the Microkernel."),
    ("bit_bucket", 2, 3, 96, 200_000, ["cd_burner"], "minecraft:water_bucket", ["bit_bucket"], "Data Pool",
     "A bucket for the Microkernel. It never runs out of water, and what it picks up is gone for good."),
    ("swiss_army_kernel", 2, 1, 192, 480_000, ["microkernel", "flip_the_switch"], "swiss_army_kernel",
     ["swiss_army_kernel"], "Neutral Territory",
     "Version 2 runs on power, picks the right head by itself and takes an overclock."),
    ("tree_traversal", 3, 0, 192, 440_000, ["swiss_army_kernel"], "minecraft:oak_log", ["tree_traversal"],
     "Branch Prediction", "One of version 2's two forks: cut one log and the whole tree comes down."),
    ("server_farm", 3, 2, 192, 440_000, ["swiss_army_kernel"], "minecraft:wheat", ["server_farm"], "Cloud Harvest",
     "One of version 2's two forks: it brings in a 9x9 field and sows it again. The hoe tills 3x3."),
    ("flat_file", 4, 0, 256, 600_000, ["swiss_army_kernel"], "minecraft:iron_shovel", ["flat_file"], "Plain Text",
     "The shovel digs 3x3."),
    ("growth_hack", 4, 2, 384, 800_000, ["swiss_army_kernel"], "minecraft:bone_meal", ["growth_hack"],
     "Organic Traffic", "Use the hoe on a plant and charge does what bone meal would."),
    ("monolithic_kernel", 5, 1, 4096, 3_000_000, ["swiss_army_kernel", "state_of_the_art"], "monolithic_kernel",
     ["monolithic_kernel"], "Written in Stone",
     "Version 3: both forks at once, digs what netherite can, and an overclock that goes to 5."),
    ("spam_filter", 6, 0, 5120, 3_500_000, ["monolithic_kernel"], "minecraft:cactus", ["spam_filter"],
     "Mark as Junk", "Put what you never want on a list, and it's thrown away before it drops."),
    ("kernel_panic", 6, 2, 6144, 4_000_000, ["monolithic_kernel"], "minecraft:tnt", ["kernel_panic"],
     "Please Remain Calm", "Ten seconds in which wood, dirt, leaves and plants break at a touch."),
]

LANG = {
    "gear.on.kernel_panic": "Kernel panic!",
    "gear.how.microkernel": "%s or crouch + use for the next head",
    "gear.head.axe": "axe",
    "gear.head.shovel": "shovel",
    "gear.head.hoe": "hoe",
    "gear.head.shears": "shears",
    "gear.head.lighter": "lighter",
    "gear.head.bucket": "bucket",
    "patch_bay.part.cpu.has.microkernel": "Digs %s%% faster.",
    "gear_panel.clocked.microkernel": "Digs +%s%%, cooldown -%s%%",
    "gear_panel.fells": "Fells",
    "gear_panel.tree": "Tree",
    "gear_panel.digs": "Digs",
    "gear_panel.heads": "Heads",
    "gear_panel.needs.tree_traversal": "Needs Tree Traversal",
    "gear_panel.needs.flat_file": "Needs Flat File",
    "gear_panel.junk": "Junk list",
    "gear_panel.junk.back": "Back",
    "gear_panel.junk.how": "Click what you carry to put it on the list",
    "gear_panel.junk.off": "Click it here to take it off",
    "gear_panel.junk.none": "Nothing is junk yet",
}

STYLES = [
    {   # Terminal era: a beige chip with tin legs.
        "O": (46, 44, 40), "B": (214, 200, 166), "C": (186, 170, 134), "L": (120, 106, 80), "P": (190, 194, 196),
        "Q": (138, 142, 146), "S": (176, 180, 178), "D": (124, 128, 128), "E": (230, 234, 230), "N": (150, 152, 150),
    },
    {   # Rackmount era: a black chip with gold legs.
        "O": (18, 19, 23), "B": (58, 62, 71), "C": (42, 45, 53), "L": (128, 133, 144), "P": (232, 190, 92),
        "Q": (176, 136, 56), "S": (96, 102, 113), "D": (58, 62, 71), "E": (208, 214, 224), "N": (72, 77, 87),
    },
    {   # Modern era: white ceramic, violet legs and crystal edges.
        "O": (48, 40, 76), "B": (236, 236, 248), "C": (204, 204, 226), "L": (150, 138, 196), "P": (176, 140, 246),
        "Q": (122, 88, 200), "S": (160, 122, 234), "D": (108, 76, 190), "E": (246, 240, 255), "N": (206, 206, 228),
    },
]

HANDLE = [
    "....OBBBBBBO....",
    "...OBBCOOCBBO...",
    ".QPOBBCCCCBBOPQ.",
    "...OBBBBBBBCO...",
    "...OBLLLLLBCO...",
    ".QPOBBBBBBBCOPQ.",
    "...OBLLLBBBCO...",
    "...OBBBBBBBCO...",
    ".QPOBBBBBBBCOPQ.",
    "...OBLLLLBBCO...",
    "...OBBBBBBBCO...",
    ".QPOBBBBBBBCOPQ.",
    "...OBBBBBBBCO...",
    "...OBGBGBGBCO...",
    ".QPOBBBBBBBCOPQ.",
    "...OBBBBBBBCO...",
    "...OCCCCCCCCO...",
    "....OOOOOOOO....",
]
# Where the heads turn: the notch at the handle's top.
PIVOT = BOTTOM + 17

HEADS = {
    "axe": (1.0, [
        ".......NN.......",
        "....EE.NN.......",
        "..EEGSSNNSD.....",
        ".EEGSSSNNSDD....",
        "EEGSSSDNNSDDD...",
        "EGSSSDDNNSDDD...",
        "EGSSSDDNNSDDD...",
        "EEGSSSDNNSDDD...",
        ".EEGSSSNNSDD....",
        "..EEGSSNNSD.....",
        "....EE.NN.......",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        "......DNND......",
    ]),
    "shovel": (0.8, [
        "......EEEE......",
        ".....EESSEE.....",
        "....EESSSSEE....",
        "....ESSGGSSE....",
        "....ESSGGSSE....",
        "....ESSGGSSE....",
        "....ESSGGSSE....",
        "....ESSGGSSE....",
        "....ESSGGSSE....",
        "....EDDDDDDE....",
        ".....DDNNDD.....",
        "......DNND......",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        "......DNND......",
    ]),
    "hoe": (0.9, [
        "...EESSSNND.....",
        ".EESSSSSNNSD....",
        "EEGGGGGGNNSDD...",
        "EESSDDDDNNDD....",
        "ESSD...NNN......",
        "ESD....NN.......",
        "EE.....NN.......",
        "E......NN.......",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        "......DNND......",
    ]),
    "shears": (0.9, [
        "...E........E...",
        "...EG......GE...",
        "...ESG....GSE...",
        "...ESSG..GSSE...",
        "....ESSGGSSE....",
        "....ESSSSSSE....",
        ".....ESSSSE.....",
        "......DNND......",
        "......SNNS......",
        ".....SSNNSS.....",
        ".....SD..DS.....",
        ".....SD..DS.....",
        ".....SSNNSS.....",
        "......SNNS......",
        ".......NN.......",
        "......DNND......",
    ]),
    "lighter": (2.2, [
        "........G.......",
        ".......GG.......",
        "......GGG.......",
        "......GGGG......",
        ".....GGGGG......",
        ".....GGGGGG.....",
        "......GGGG......",
        ".....DNNNND.....",
        "....ESSSSSSD....",
        "....ESSSSSSD....",
        "....ESSSSSSD....",
        "....ESSSSSSD....",
        "....ESSSSSSD....",
        ".....DDDDDD.....",
        ".......NN.......",
        "......DNND......",
    ]),
    "bucket": (3.4, [
        "..EESSSSSSSSDD..",
        "..EGGGGGGGGGGD..",
        "..ESGGGGGGGGSD..",
        "..ESSSSSSSSSSD..",
        "...ESSSSSSSSD...",
        "...ESSSSSSSSD...",
        "...ESSSSSSSSD...",
        "....ESSSSSSD....",
        "....ESSSSSSD....",
        "....EESSSSDD....",
        ".....DDDDDD.....",
        ".......NN.......",
        ".......NN.......",
        ".......NN.......",
        "......DNND......",
    ]),
}


def draw(assets):
    for version, style in enumerate(STYLES, 1):
        name = f"microkernel_{version}"
        solid, lit = art(HANDLE, style, BOTTOM)
        save_part(assets, f"{name}_handle", solid, 2.4)
        save_part(assets, f"{name}_lights", lit, 2.6, glow=True)
        for head, (depth, rows) in HEADS.items():
            solid, lit = art(rows, style, PIVOT)
            save_part(assets, f"{name}_{head}", solid, depth)
            save_part(assets, f"{name}_{head}_glow", lit, depth + 0.1, glow=True)
        folding_item(assets, GEAR[version - 1]["id"], name, version, "microkernel",
                     lambda _: in_hand(0.94, (-0.6, -0.6, 0)), f"{name}_handle")


assert all(len(row) == 16 for rows in [HANDLE, *(r for _, r in HEADS.values())] for row in rows), "a row of 16 letters"
assert MOD == "juicetersgrid"
