"""The Safe Boots line's art and data (docs/GEAR.md): work boots with a steel toe, as an item and on the feet."""
import os

from PIL import Image

from gear_draw import BOTTOM, MOD, art, save_part, write_json

GEAR = [
    {"id": "safe_boots", "name": "Safe Boots", "durability": 500, "rarity": "common"},
    {"id": "dual_boots", "name": "Dual Boots", "durability": 1400, "rarity": "uncommon"},
    {"id": "reboots", "name": "Reboots", "durability": 2600, "rarity": "rare"},
]
TAGS = ["foot_armor"]
TEMPLATE = "minecraft:iron_boots"


def components(gear):
    """What they look like on the feet; how well they protect is worked out from their charge (src/safe_boots.rs)."""
    return {"minecraft:equippable": {"slot": "feet", "equip_sound": "minecraft:item.armor.equip_iron",
                                     "asset_id": f"{MOD}:{gear['id']}"}}


PATCHES = {
    "soft_reset": ("Soft Reset", "No fall damage at all."),
    "bootstraps": ("Bootstraps", "Walk up full blocks without jumping."),
    "cold_boot": ("Cold Boot", "Hot floors and freezing can't hurt you."),
    "sticky_keys": ("Sticky Keys", "Walk into a wall to walk up it. Crouch to hang on."),
    "float": ("Float", "Hold jump to fall slowly. You walk on water."),
    "boot_loop": ("Boot Loop", "Land on a mob: it takes the fall, and you bounce."),
    "fast_boot": ("Fast Boot", "Walk 15% faster."),
    "jump_table": ("Jump Table", "One more jump in the air."),
    "restore_point": ("Restore Point", "Go back to your saved spot whenever you like."),
    "safe_mode": ("Safe Mode", "After a restart, nothing can hurt you for ten seconds."),
}

NODES = [
    ("safe_boots", 0, 1, 64, 120_000, ["switchblade"], "safe_boots", ["safe_boots"], "Steel Yourself",
     "Work boots with a steel toe. They take half of every fall."),
    ("soft_reset", 1, 0, 48, 100_000, ["safe_boots"], "minecraft:hay_block", ["soft_reset"], "Let You Down Easy",
     "They take the other half of every fall, too."),
    ("bootstraps", 1, 2, 64, 140_000, ["safe_boots"], "minecraft:leather", ["bootstraps"], "Pull Yourself Up",
     "Walk up a full block without jumping."),
    ("cold_boot", 1, 3, 48, 100_000, ["safe_boots"], "minecraft:packed_ice", ["cold_boot"], "Cold Feet",
     "Magma, campfires and powder snow can't hurt you."),
    ("dual_boots", 2, 1, 192, 480_000, ["safe_boots", "flip_the_switch"], "dual_boots", ["dual_boots"],
     "Left and Right Partition",
     "Version 2 runs on power, protects like diamond and lets you jump again in the air."),
    ("sticky_keys", 3, 0, 192, 440_000, ["dual_boots"], "minecraft:slime_ball", ["sticky_keys"], "Off the Wall",
     "One of version 2's two forks: walk into a wall and you walk up it. Crouch to hang on."),
    ("float", 3, 2, 192, 440_000, ["dual_boots"], "minecraft:feather", ["float"], "Decimal Places",
     "One of version 2's two forks: hold jump to fall slowly, and walk on water."),
    ("boot_loop", 4, 0, 256, 600_000, ["dual_boots"], "minecraft:slime_block", ["boot_loop"], "Head Start",
     "Land on a mob and it takes the fall. You bounce, and can do it again."),
    ("fast_boot", 4, 2, 384, 800_000, ["dual_boots"], "minecraft:sugar", ["fast_boot"], "Skip the Splash Screen",
     "You walk 15% faster."),
    ("jump_table", 4, 3, 512, 1_000_000, ["dual_boots"], "minecraft:piston", ["jump_table"], "Off by One",
     "One more jump in the air."),
    ("reboots", 5, 1, 4096, 3_000_000, ["dual_boots", "state_of_the_art"], "reboots", ["reboots"],
     "Have You Tried Turning It Off",
     "Version 3: both forks at once. With half a charge, dying puts you back at a saved spot, with your items."),
    ("restore_point", 6, 0, 5120, 3_500_000, ["reboots"], "minecraft:ender_pearl", ["restore_point"],
     "Roll It Back", "Go back to your saved spot whenever you like."),
    ("safe_mode", 6, 2, 6144, 4_000_000, ["reboots"], "minecraft:golden_apple", ["safe_mode"], "Essential Services Only",
     "After a restart, nothing can hurt you for ten seconds."),
]

LANG = {
    "gear.how.safe_boots": "Wear them",
    "gear.spot": "Saved spot: %s, %s, %s",
    "gear.spot.bed": "Saved spot: your bed",
    "gear.spot.saved": "Spot saved",
    "gear.spot.none": "No spot saved yet",
    "gear.restarted": "Restarted",
    "patch_bay.part.cpu.has.safe_boots": "Walks %s%% faster.",
    "gear_panel.clocked.safe_boots": "Walks +%s%%",
    "gear_panel.walls": "Walls",
    "gear_panel.walk_up": "Walk up",
    "gear_panel.water": "Water",
    "gear_panel.walk_on": "Walk on",
    "gear_panel.dont": "Don't",
    "gear_panel.spot": "Saved spot",
    "gear_panel.save_here": "Save here",
    "gear_panel.go_there": "Go there",
    "gear_panel.needs.v3": "Needs version 3",
    "gear_panel.needs.sticky_keys": "Needs Sticky Keys",
    "gear_panel.needs.float": "Needs Float",
}

STYLES = [
    {   # Terminal era: brown leather, a steel toe.
        "O": (44, 30, 22), "B": (142, 98, 62), "C": (112, 74, 46), "L": (206, 186, 146), "W": (226, 214, 182),
        "S": (176, 182, 184), "E": (224, 230, 232), "K": (62, 54, 50), "R": (40, 36, 34),
    },
    {   # Rackmount era: black rubber and gold laces.
        "O": (16, 17, 21), "B": (62, 66, 76), "C": (44, 47, 56), "L": (96, 102, 113), "W": (232, 190, 92),
        "S": (128, 136, 150), "E": (186, 194, 208), "K": (34, 36, 42), "R": (20, 21, 26),
    },
    {   # Modern era: white ceramic and violet crystal.
        "O": (48, 40, 76), "B": (238, 238, 250), "C": (204, 204, 226), "L": (176, 140, 246), "W": (150, 120, 220),
        "S": (166, 128, 238), "E": (216, 194, 255), "K": (122, 88, 200), "R": (84, 60, 150),
    },
]
# What glows on the feet: green while the item's lights would be, and crystal blue.
GLOW = [(120, 110, 96), (80, 230, 120), (110, 220, 255)]

BOOT = [
    "..OOOOOOOOOO........",
    ".OLLLLLLLLLLO.......",
    ".OLLLLLLLLLLO.......",
    ".OBBBBBBBBBCO.......",
    ".OBBBBBBBBWWO.......",
    ".OBBBBBBBBBCO.......",
    ".OBBGGGGBBWWO.......",
    ".OBBBBBBBBBCO.......",
    ".OBBGGGGBBWWOO......",
    ".OBBBBBBBBBBBOO.....",
    ".OBBGGGGBBBWWBOOO...",
    ".OBBBBBBBBBBBSSSEO..",
    ".OCBBBBBBBBBSSSSEEO.",
    ".OCCBBBBBBBSSSSSSSO.",
    ".OCCCCCCCCCSSSSSSSO.",
    ".OKKKKKKKKKKKKKKKKO.",
    ".OKKRKKRKKRKKRKKRKO.",
    "..OOOOOOOOOOOOOOOO..",
]

# A boot's four sides from the cuff down, each as the game lays them out: right, front, left, back.
WORN = [
    "LLLLLLLLLLLLLLLL",
    "BBBBBWWBBBBBBBBB",
    "BGBBBBBBBBGBBCCB",
    "BGBBBWWBBBGBBCCB",
    "BBBSSEESSBBBBBBB",
    "CCSSSSSSSSCCCCCC",
    "KKKKKKKKKKKKKKKK",
]


def worn(assets, gear, style, glow):
    """The texture the game wraps round the legs: the boots are its leg boxes' lowest rows, and their soles."""
    image = Image.new("RGBA", (64, 32), (0, 0, 0, 0))
    colours = {**style, "G": glow}
    for up, line in enumerate(reversed(WORN)):
        for x, letter in enumerate(line):
            image.putpixel((x, 31 - up), colours[letter] + (255,))
    for y in range(16, 20):
        for x in range(8, 12):
            image.putpixel((x, y), style["R" if y % 2 else "K"] + (255,))
    path = os.path.join(assets, "textures", "entity", "equipment", "humanoid", gear["id"] + ".png")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    image.save(path)
    write_json(os.path.join(assets, "equipment", gear["id"] + ".json"),
               {"layers": {"humanoid": [{"texture": f"{MOD}:{gear['id']}"}]}})


# As the game holds anything flat that isn't a tool.
DISPLAY = {
    "gui": {"rotation": [0, 0, 0], "translation": [0, 0, 0], "scale": [1.12] * 3},
    "ground": {"rotation": [0, 0, 0], "translation": [0, 2, 0], "scale": [0.55] * 3},
    "fixed": {"rotation": [0, 180, 0], "scale": [1.1] * 3},
    "head": {"rotation": [0, 180, 0], "translation": [0, 13, 7], "scale": [1, 1, 1]},
    "thirdperson_righthand": {"rotation": [0, 0, 0], "translation": [0, 3, 1], "scale": [0.6] * 3},
    "thirdperson_lefthand": {"rotation": [0, 0, 0], "translation": [0, 3, 1], "scale": [0.6] * 3},
    "firstperson_righthand": {"rotation": [0, -90, 25], "translation": [1.13, 3.2, 1.13], "scale": [0.72] * 3},
    "firstperson_lefthand": {"rotation": [0, 90, -25], "translation": [1.13, 3.2, 1.13], "scale": [0.72] * 3},
}


def pair(rows, style):
    """The boot twice: one behind the other, in its shade."""
    def moved(px, dx, dy):
        return {(x + dx, y + dy): colour for (x, y), colour in px.items()}

    solid, lit = art(rows, style, BOTTOM + 8)
    behind = {at: tuple(c * 3 // 4 for c in colour) for at, colour in {**solid, **{p: style["C"] for p in lit}}.items()}
    front, lights = moved(solid, -4, 0), moved(lit, -4, 0)
    back = {at: colour for at, colour in moved(behind, 4, 5).items() if at not in front and at not in lights}
    return {**back, **front}, lights


def draw(assets):
    for version, (gear, style, glow) in enumerate(zip(GEAR, STYLES, GLOW), 1):
        name = f"safe_boots_{version}"
        solid, lit = pair(BOOT, style)
        save_part(assets, f"{name}_pair", solid, 2.4)
        save_part(assets, f"{name}_lights", lit, 2.6, glow=True)
        write_json(os.path.join(assets, "models", "item", "gear", f"{name}_base.json"),
                   {"gui_light": "front", "textures": {"particle": f"{MOD}:item/gear/{name}_pair"}, "display": DISPLAY})
        write_json(os.path.join(assets, "items", gear["id"] + ".json"), {"model": {
            "type": "minecraft:special", "base": f"{MOD}:item/gear/{name}_base",
            "model": {"type": f"{MOD}:gear_body", "parts": [f"{name}_pair", f"{name}_lights"], "lean": 0}}})
        worn(assets, gear, style, glow)


assert all(len(row) == 20 for row in BOOT) and all(len(row) == 16 for row in WORN), "rows of one width"
