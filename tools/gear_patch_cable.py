"""The Patch Cable line's art and data (docs/GEAR.md): a coil of network cable on a grip, with a plug at its end.

The coil is a part of its own: while the cable is out, only the grip is in the hand, and the game draws the cable in
the world (src/patch_cable.rs)."""
import math
import os

from gear_draw import BOTTOM, MOD, art, in_hand, save_part, write_json

GEAR = [
    {"id": "patch_cable", "name": "Patch Cable", "durability": 500, "rarity": "common"},
    {"id": "cat_6_o_nine_tails", "name": "Cat-6 o' Nine Tails", "durability": 1400, "rarity": "uncommon"},
    {"id": "fiber_optic", "name": "Fiber Optic", "durability": 2600, "rarity": "rare"},
]
TAGS = ["swords"]


def components(_):
    """It digs nothing a hand wouldn't, and breaks nothing in creative: it's for hitting."""
    return {
        "minecraft:tool": {"rules": [], "damage_per_block": 2, "can_destroy_blocks_in_creative": False},
        "minecraft:weapon": {"item_damage_per_attack": 1},
    }


PATCHES = {
    "extension_cord": ("Extension Cord", "Reaches 3 blocks further."),
    "crimped_ends": ("Crimped Ends", "The last quarter of its reach does +50% damage."),
    "cable_ties": ("Cable Ties", "What it pulls in is tied down for two seconds."),
    "daisy_chain": ("Daisy Chain", "Lightning jumps from each target to four more."),
    "uplink": ("Uplink", "Right click: it pulls you to where it lands."),
    "unplugged": ("Unplugged", "Sometimes takes what a mob is holding."),
    "loopback": ("Loopback", "Items and experience in reach come back with it."),
    "broadcast_storm": ("Broadcast Storm", "Five seconds of whirling, hitting everything around you."),
    "total_reflection": ("Total Reflection", "Goes through what it hits, and bounces off walls."),
    "dark_fiber": ("Dark Fiber", "What it hits loses sight of you for five seconds."),
}

NODES = [
    ("patch_cable", 0, 1, 64, 120_000, ["switchblade"], "patch_cable", ["patch_cable"], "Whip It Good",
     "Network cable with a grip on it. It reaches 7 blocks, and pulls in what it hits unless you crouch."),
    ("extension_cord", 1, 0, 32, 80_000, ["patch_cable"], "poe_cable", ["extension_cord"], "At Full Stretch",
     "Three more blocks of reach."),
    ("crimped_ends", 1, 2, 64, 140_000, ["patch_cable"], "minecraft:iron_ingot", ["crimped_ends"], "Tipping Point",
     "Hits with the last quarter of its reach do half as much again."),
    ("cable_ties", 1, 3, 48, 100_000, ["patch_cable"], "minecraft:string", ["cable_ties"], "Family Ties",
     "What it pulls in can't walk away for two seconds."),
    ("cat_6_o_nine_tails", 2, 1, 192, 480_000, ["patch_cable", "flip_the_switch"], "cat_6_o_nine_tails",
     ["cat_6_o_nine_tails"], "Nine Lives Not Included",
     "Version 2 runs on power, takes an overclock and hits up to nine mobs in front of you."),
    ("daisy_chain", 3, 0, 192, 440_000, ["cat_6_o_nine_tails"], "minecraft:lightning_rod", ["daisy_chain"],
     "Flower Power", "One of version 2's two forks: lightning jumps from each target to four more."),
    ("uplink", 3, 2, 192, 440_000, ["cat_6_o_nine_tails"], "minecraft:tripwire_hook", ["uplink"], "Upwardly Mobile",
     "One of version 2's two forks: right click, and it pulls you to where it lands."),
    ("unplugged", 4, 0, 256, 600_000, ["cat_6_o_nine_tails"], "minecraft:fishing_rod", ["unplugged"],
     "Acoustic Version", "One hit in five takes what a mob is holding, and hands it to you."),
    ("loopback", 4, 2, 384, 800_000, ["cat_6_o_nine_tails"], "minecraft:hopper", ["loopback"], "Right Back at You",
     "Items and experience lying in reach come back with the cable."),
    ("broadcast_storm", 4, 3, 512, 1_000_000, ["cat_6_o_nine_tails"], "minecraft:feather", ["broadcast_storm"],
     "Severe Weather Warning", "Five seconds of whirling that hits everything around you."),
    ("fiber_optic", 5, 1, 4096, 3_000_000, ["cat_6_o_nine_tails", "state_of_the_art"], "fiber_optic",
     ["fiber_optic"], "Speed of Light",
     "Version 3: both forks at once, 16 blocks of reach, and the next strike is ready almost at once."),
    ("total_reflection", 6, 0, 5120, 3_500_000, ["fiber_optic"], "minecraft:amethyst_shard", ["total_reflection"],
     "All Angles Covered", "It goes through what it hits, and bounces off walls until it has gone its whole length."),
    ("dark_fiber", 6, 2, 6144, 4_000_000, ["fiber_optic"], "minecraft:ink_sac", ["dark_fiber"], "Going Dark",
     "What it hits loses sight of you for five seconds."),
]

LANG = {
    "gear.on.broadcast_storm": "Broadcast storm!",
    "gear.how.patch_cable": "Pulls in what it hits, unless you crouch",
    "gear.how.uplink": "Right click to pull yourself along",
    "patch_bay.part.cpu.has.patch_cable": "Strikes %s%% faster.",
    "gear_panel.clocked.patch_cable": "Cooldown -%s%%",
    "gear_panel.pulls": "Pulls",
    "gear_panel.to_you": "To you",
    "gear_panel.nothing": "Nothing",
    "gear_panel.tails": "Hits",
    "gear_panel.all_tails": "All tails",
}

STYLES = [
    {   # Terminal era: a beige plug's boot for a grip.
        "O": (46, 44, 40), "B": (214, 200, 166), "C": (186, 170, 134), "L": (120, 106, 80), "P": (190, 194, 196),
    },
    {   # Rackmount era: black rubber with gold contacts.
        "O": (18, 19, 23), "B": (58, 62, 71), "C": (42, 45, 53), "L": (96, 102, 113), "P": (232, 190, 92),
    },
    {   # Modern era: white ceramic and violet crystal.
        "O": (48, 40, 76), "B": (236, 236, 248), "C": (204, 204, 226), "L": (150, 138, 196), "P": (176, 140, 246),
    },
]

# The cables of each version's coil, from the outside in: light, middle, dark.
BLUE = ((98, 150, 238), (54, 110, 210), (24, 54, 118))
COILS = [
    [BLUE, BLUE, BLUE],
    [((245, 190, 100), (232, 163, 58), (160, 100, 24)), ((120, 165, 240), (74, 134, 224), (42, 88, 168)),
     ((130, 220, 150), (88, 192, 112), (47, 136, 72)), ((240, 130, 115), (224, 90, 74), (150, 48, 34))],
    [((255, 255, 255), (214, 240, 255), (120, 190, 240)), ((255, 255, 255), (214, 240, 255), (120, 190, 240))],
]

GRIP = [
    "..OPPPPO..",
    ".OOOOOOOO.",
    ".OBBBBBCO.",
    "..OBBBCO..",
    "..OLLLLO..",
    "..OBBBCO..",
    "..OLLLLO..",
    "..OBBBCO..",
    "..OLLLLO..",
    "..OBBBCO..",
    "..OBGGCO..",
    "..OBBBCO..",
    "..OBGGCO..",
    "..OBBBCO..",
    "..OBGGCO..",
    ".OBBBBBCO.",
    ".OCCCCCCO.",
    "..OOOOOO..",
]
# The plug at the cable's end: clear plastic, gold contacts and its little lever.
PLUG = [
    "..KK..",
    "..KK..",
    ".TTTT.",
    "TTVVTT",
    "TTVVTT",
    "TYYYYT",
    "TYYYYT",
    ".TTTT.",
]
PLUG_COLOURS = {"T": (206, 220, 226), "V": (170, 186, 196), "Y": (232, 190, 92)}


def ring(px, middle, radius, cable):
    """A loop of cable, two pixels thick with a dark edge, over whatever is there already."""
    light, body, dark = cable
    (cx, cy), (rx, ry) = middle, radius
    rows = {}
    for y in range(BOTTOM, BOTTOM + 44):
        for x in range(-24, 24):
            dx, dy = x + 0.5 - cx, y + 0.5 - cy
            # How far outside the loop's middle line this pixel is.
            far = (math.hypot(dx / rx, dy / ry) - 1) * min(rx, ry)
            if -2.0 <= far < 2.0:
                rows[x, y] = dark if not -1.0 <= far < 1.0 else light if far >= 0 else body
    px.update(rows)
    return px


def coil(cables):
    """Loops hanging from the top of the grip, one over the other, and the plug hanging out of them."""
    px = {}
    middle = (0.0, BOTTOM + 28.0)
    places = [((-3.6, 1.2), (9.2, 9.2)), ((3.6, 0.6), (9.2, 8.8)), ((0.0, -1.4), (9.4, 7.0)), ((0.0, 1.6), (4.6, 4.4))]
    for cable, ((dx, dy), radius) in zip(cables, places):
        ring(px, (middle[0] + dx, middle[1] + dy), radius, cable)
    # Its end leaves the coil at the right and hangs down.
    light, body, dark = cables[0]
    for y in range(BOTTOM + 15, BOTTOM + 28):
        sway = round(math.sin((y - BOTTOM) / 4.0) * 0.8)
        for x, colour in ((11, dark), (12, light), (13, body), (14, dark)):
            px[(x + sway, y)] = colour
    rows = [row.replace("K", "T") for row in PLUG]
    for up, line in enumerate(reversed(rows)):
        for i, letter in enumerate(line):
            if letter != ".":
                px[(10 + i, BOTTOM + 8 + up)] = PLUG_COLOURS[letter]
    return px


def display():
    """As a sword is held, but smaller in first person: the coil is twice as wide as a blade."""
    places = in_hand(0.94, (-0.6, -0.6, 0))
    for hand in ("firstperson_righthand", "firstperson_lefthand"):
        places[hand] = {**places[hand], "translation": [0.2, 2.0, -2.2], "scale": [0.5] * 3}
    return places


def item_model(name, version, parts, lean):
    return {"type": "minecraft:special", "base": f"{MOD}:item/gear/{name}_base",
            "model": {"type": f"{MOD}:gear_body", "parts": [f"{name}_{part}" for part in parts], "lean": lean}}


def draw(assets):
    for version, style in enumerate(STYLES, 1):
        name = f"patch_cable_{version}"
        solid, lit = art(GRIP, style, BOTTOM)
        save_part(assets, f"{name}_grip", solid, 3.0)
        save_part(assets, f"{name}_lights", lit, 3.2, glow=True)
        save_part(assets, f"{name}_coil", coil(COILS[version - 1]), 1.3)
        write_json(os.path.join(assets, "models", "item", "gear", f"{name}_base.json"),
                   {"gui_light": "front", "textures": {"particle": f"{MOD}:item/gear/{name}_grip"},
                    "display": display()})
        write_json(os.path.join(assets, "items", GEAR[version - 1]["id"] + ".json"), {"model": {
            "type": "minecraft:range_dispatch", "property": f"{MOD}:fold",
            "entries": [{"threshold": 0.5, "model": item_model(name, version, ["grip", "lights"], 1)}],
            "fallback": item_model(name, version, ["grip", "lights", "coil"], 1)}})


assert all(len(row) == 10 for row in GRIP) and all(len(row) == 6 for row in PLUG), "rows of one width"
