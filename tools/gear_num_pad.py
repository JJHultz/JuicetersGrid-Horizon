"""The Num Pad line's art and data (docs/GEAR.md): a small keyboard to carry, and the keycaps that go in it."""
import os

from PIL import Image

from gear_draw import BOTTOM, MOD, save_part, write_json

GEAR = [
    {"id": "num_pad", "name": "Num Pad", "durability": 500, "rarity": "common"},
    {"id": "macro_pad", "name": "Macro Pad", "durability": 1400, "rarity": "uncommon"},
    {"id": "mechanical_keyboard", "name": "Mechanical Keyboard", "durability": 2600, "rarity": "rare"},
]
TAGS = []


def components(_):
    """It's no weapon: hitting something with it is hitting it with a hand. No enchantment goes on it either."""
    return {"minecraft:damage": 0, "minecraft:enchantable": None}


TEMPLATE = "minecraft:paper"

# Keycap -> its name, what it does, its top's colour and the drawing on it.
KEYCAPS = {
    "shift": ("Shift", "Blink ahead.", (126, 178, 236), [
        "...#...", "..###..", ".#####.", "#######", "..###..", "..###.."]),
    "esc": ("Esc", "Up to the surface.", (232, 112, 96), [
        "..###..", "...##..", "..#.#..", ".#.....", "#......", "#######"]),
    "home": ("Home", "Home to your bed.", (236, 190, 96), [
        "...#...", "..###..", ".#####.", "#######", ".##.##.", ".##.##."]),
    "caps_lock": ("Caps Lock", "A shout that knocks mobs back.", (240, 152, 80), [
        "..###..", ".#...#.", ".#####.", ".#...#.", ".......", "#######"]),
    "page_up": ("Page Up", "Up a floor. Crouch: down a floor.", (130, 206, 130), [
        "#######", "...#...", "..###..", ".#####.", "...#...", "...#..."]),
    "pause": ("Pause", "Mobs near you stand still.", (150, 214, 230), [
        "##...##", "##...##", "##...##", "##...##", "##...##", "##...##"]),
    "ctrl_z": ("Ctrl+Z", "Back to 5 seconds ago, health too.", (196, 148, 240), [
        "..#....", ".#####.", "#######", ".#....#", "..#...#", "...###."]),
    "alt_tab": ("Alt+Tab", "Swap places with a mob you look at.", (240, 148, 190), [
        ".....#.", "#######", ".....#.", ".#.....", "#######", ".#....."]),
    "print_screen": ("Print Screen", "Leaves a copy of you that mobs go for.", (206, 210, 200), [
        "..##...", "#######", "#.....#", "#.###.#", "#.###.#", "#######"]),
}
ITEMS = [f"keycap_{name}" for name in KEYCAPS]

PATCHES = {
    "double_shot": ("Double Shot", "Keycaps level up twice as fast."),
    "shortcut": ("Shortcut", "Keycaps are ready again 30% sooner."),
    "key_combo": ("Key Combo", "Pick a keycap that fires along with any other."),
    "anti_ghosting": ("Anti-Ghosting", "For a second after each keycap, nothing can hit you."),
    "n_key_rollover": ("N-Key Rollover", "Finishing off a mob takes 2 seconds off every wait."),
    "key_repeat": ("Key Repeat", "Every keycap can fire twice before it has to wait."),
}

NODES = [
    ("num_pad", 0, 1, 64, 120_000, ["switchblade"], "num_pad", ["num_pad", "keycap_shift", "keycap_caps_lock"],
     "By the Numbers", "A pad of keys that each do something. Fit keycaps to it; the number pad fires them."),
    ("double_shot", 1, 0, 48, 100_000, ["num_pad"], "minecraft:arrow", ["double_shot"], "Espresso Yourself",
     "Keycaps level up twice as fast."),
    ("page_up", 1, 2, 64, 140_000, ["num_pad"], "keycap_page_up", ["keycap_page_up", "keycap_esc"], "Moving On Up",
     "Two keycaps: up or down a floor, and all the way up to the surface."),
    ("home_key", 1, 3, 64, 140_000, ["num_pad"], "keycap_home", ["keycap_home"], "There's No Place Like It",
     "A keycap that takes you to your bed."),
    ("macro_pad", 2, 1, 192, 480_000, ["num_pad", "flip_the_switch"], "macro_pad", ["macro_pad"], "Macro Economics",
     "Version 2 runs on power, holds six keycaps and takes an overclock."),
    ("shortcut", 3, 0, 192, 440_000, ["macro_pad"], "minecraft:clock", ["shortcut"], "Cutting Corners",
     "One of version 2's two forks: every keycap is ready again 30% sooner."),
    ("key_combo", 3, 2, 192, 440_000, ["macro_pad"], "minecraft:comparator", ["key_combo"], "Press Any Two Keys",
     "One of version 2's two forks: pick a keycap that fires along with any other."),
    ("pause_key", 3, 3, 192, 440_000, ["macro_pad"], "keycap_pause", ["keycap_pause", "keycap_alt_tab"],
     "Hold That Thought", "Two keycaps: mobs near you stand still, and you swap places with one you look at."),
    ("anti_ghosting", 4, 0, 256, 600_000, ["macro_pad"], "minecraft:phantom_membrane", ["anti_ghosting"],
     "Who You Gonna Click", "For a second after each keycap, nothing can hit you."),
    ("n_key_rollover", 4, 2, 384, 800_000, ["macro_pad"], "minecraft:redstone_torch", ["n_key_rollover"], "On a Roll",
     "Finishing off a mob takes two seconds off every wait."),
    ("undo_key", 4, 3, 512, 1_000_000, ["macro_pad"], "keycap_ctrl_z", ["keycap_ctrl_z", "keycap_print_screen"],
     "No Regrets", "Two keycaps: back to where you were five seconds ago, and a decoy of you."),
    ("mechanical_keyboard", 5, 1, 4096, 3_000_000, ["macro_pad", "state_of_the_art"], "mechanical_keyboard",
     ["mechanical_keyboard"], "Sounds Expensive", "Version 3: ten keycaps, both forks at once, and an overclock that goes to 5."),
    ("key_repeat", 6, 1, 5120, 3_500_000, ["mechanical_keyboard"], "minecraft:repeater", ["key_repeat"], "Déjà Vu",
     "Every keycap can fire twice before it has to wait."),
]

LANG = {
    "gear.how.num_pad": "Use it, or press the number pad. Crouch + use: next keycap",
    "gear.cap.how": "Goes in a Num Pad",
    "gear.cap.level": "%s is level %s now",
    "gear.cap.level_of": "Level %s of %s",
    "gear.cap.with_level": "%s %s",
    "gear.caps.1": "Keys: %s",
    "gear.caps.2": "Keys: %s, %s",
    "gear.caps.3": "Keys: %s, %s, %s",
    "gear.cap.picked": "Picked %s",
    "gear.cap.none": "No keycap there",
    "gear.cap.twice": "That one's in already",
    "gear.cap.full": "No room for another keycap",
    "gear.cap.nowhere": "Nowhere to go",
    "gear.cap.no_room": "No room there",
    "gear.cap.no_surface": "There's no surface here",
    "gear.cap.at_surface": "Already at the surface",
    "gear.cap.no_floor.up": "No floor above",
    "gear.cap.no_floor.down": "No floor below",
    "gear.cap.nobody": "Nobody's near",
    "gear.cap.no_target": "Look at a mob",
    "gear.cap.no_undo": "Nothing to undo",
    "patch_bay.part.cpu.has.num_pad": "Keycaps are ready %s%% sooner.",
    "gear_panel.clocked.num_pad": "Ready %s%% sooner",
    "gear_panel.cap": "%s: %s  Lv %s  %s s",
    "gear_panel.cap.next": "Next level in %s uses.",
    "gear_panel.cap.empty": "Click a keycap below to fit it",
    "gear_panel.cap.no_spare": "No keycaps on you. A Laser Printer makes them.",
    "gear_panel.cap.take": "Take out",
    "gear_panel.cap.combo": "Combo",
}
for name, (title, what, *_) in KEYCAPS.items():
    LANG[f"gear.cap.keycap_{name}"] = title
    LANG[f"gear.cap.keycap_{name}.what"] = what
# Whole keys of the language file, not filed under the mod's name.
NAMES = {f"item.{MOD}.keycap_{name}": f"{title} Keycap" for name, (title, *_) in KEYCAPS.items()}
NAMES.update({f"key.{MOD}.keycap_{n}": f"Num Pad Key {n}" for n in range(10)})

STYLES = [
    {   # Terminal era: beige, with brown keys.
        "out": (70, 60, 46), "case": (214, 200, 166), "shade": (170, 154, 120), "key": (238, 230, 206),
        "key2": (190, 178, 148), "plate": (112, 100, 80), "lit": (3, 3),
        "accents": {(0, 2): (232, 112, 96), (2, 0): (130, 206, 130)},
    },
    {   # Rackmount era: black, amber lights.
        "out": (15, 16, 19), "case": (58, 62, 71), "shade": (38, 41, 48), "key": (96, 102, 114),
        "key2": (64, 68, 78), "plate": (24, 26, 31), "lit": (3, 4),
        "accents": {(0, 3): (240, 152, 80), (2, 0): (232, 190, 92), (2, 1): (232, 190, 92)},
    },
    {   # Modern era: white ceramic, and light between its keys.
        "out": (48, 40, 76), "case": (238, 238, 250), "shade": (198, 196, 222), "key": (250, 250, 255),
        "key2": (206, 200, 234), "plate": (92, 70, 150), "lit": (5, 4),
        "accents": {(0, 3): (240, 148, 190), (1, 0): (196, 148, 240), (2, 0): (196, 148, 240), (3, 0): (196, 148, 240),
                    (4, 1): (126, 178, 236)},
    },
]


def board(style, cols, rows):
    """The pad from above, with `cols` x `rows` keys of 4x4 and a strip with its lights along the top."""
    wide, tall = cols * 5 + 3, rows * 5 + 6
    x0, y0 = -(wide // 2), BOTTOM + 22 - tall // 2
    case, keys, lit = {}, {}, {}
    for y in range(tall):
        for x in range(wide):
            corner = x in (0, wide - 1) and y in (0, tall - 1)
            edge = x in (0, wide - 1) or y in (0, tall - 1)
            if not corner:
                colour = "out" if edge else "shade" if y == 1 or x == wide - 2 else "case"
                case[(x0 + x, y0 + y)] = style[colour]
    for x in range(2, wide - 2):
        for y in range(2, rows * 5 + 2):
            case[(x0 + x, y0 + y)] = style["plate"]
    white = (255, 255, 255)
    for row in range(rows):
        for col in range(cols):
            accent = style["accents"].get((col, row))
            for dx in range(4):
                for dy in range(4):
                    at = (x0 + 2 + col * 5 + dx, y0 + 2 + row * 5 + dy)
                    low = dy == 0 or dx == 3
                    keys[at] = shaded(accent, 0.78 if low else 1) if accent else style["key2" if low else "key"]
    for i in range(cols):
        lit[(x0 + 2 + i * 5 + 1, y0 + tall - 3)] = white
        lit[(x0 + 2 + i * 5 + 2, y0 + tall - 3)] = white
    return case, keys, lit


DISPLAY = {
    "gui": {"rotation": [0, 0, 0], "translation": [0, 0, 0], "scale": [1.04] * 3},
    "ground": {"rotation": [0, 0, 0], "translation": [0, 2, 0], "scale": [0.55] * 3},
    "fixed": {"rotation": [0, 180, 0], "scale": [1.1] * 3},
    "head": {"rotation": [0, 180, 0], "translation": [0, 13, 7], "scale": [1, 1, 1]},
    # Lying in the hand, its keys up.
    "thirdperson_righthand": {"rotation": [-55, 0, 0], "translation": [0, 2.2, 0.4], "scale": [0.55] * 3},
    "thirdperson_lefthand": {"rotation": [-55, 0, 0], "translation": [0, 2.2, 0.4], "scale": [0.55] * 3},
    "firstperson_righthand": {"rotation": [-38, 8, 0], "translation": [0.8, 2.6, -0.8], "scale": [0.42] * 3},
    "firstperson_lefthand": {"rotation": [-38, 8, 0], "translation": [0.8, 2.6, -0.8], "scale": [0.42] * 3},
}


def shaded(colour, k):
    return tuple(max(0, min(255, round(c * k))) for c in colour)


def keycap(colour, drawing):
    """A keycap seen from a little in front: its top with the drawing, its front edge and its outline."""
    image = Image.new("RGBA", (16, 16), (0, 0, 0, 0))

    def box(x0, y0, x1, y1, c):
        for y in range(y0, y1 + 1):
            for x in range(x0, x1 + 1):
                image.putpixel((x, y), c + (255,))

    out, ink = shaded(colour, 0.32), shaded(colour, 0.26)
    box(1, 2, 14, 14, out)
    box(2, 1, 13, 15, out)
    box(2, 2, 13, 14, shaded(colour, 0.62))
    box(2, 12, 13, 14, shaded(colour, 0.5))
    box(3, 2, 12, 11, colour)
    box(3, 2, 12, 2, shaded(colour, 1.18))
    for y, line in enumerate(drawing):
        for x, dot in enumerate(line):
            if dot == "#":
                image.putpixel((4 + x, 4 + y), ink + (255,))
    return image


def draw(assets):
    for version, (gear, style) in enumerate(zip(GEAR, STYLES), 1):
        name = f"num_pad_{version}"
        case, keys, lit = board(style, *style["lit"])
        save_part(assets, f"{name}_case", case, 1.6)
        save_part(assets, f"{name}_keys", keys, 2.8)
        save_part(assets, f"{name}_lights", lit, 1.8, glow=True)
        write_json(os.path.join(assets, "models", "item", "gear", f"{name}_base.json"),
                   {"gui_light": "front", "textures": {"particle": f"{MOD}:item/gear/{name}_case"}, "display": DISPLAY})
        write_json(os.path.join(assets, "items", gear["id"] + ".json"), {"model": {
            "type": "minecraft:special", "base": f"{MOD}:item/gear/{name}_base",
            "model": {"type": f"{MOD}:gear_body", "parts": [f"{name}_case", f"{name}_keys", f"{name}_lights"],
                      "lean": 0}}})
    for name, (_, _, colour, drawing) in KEYCAPS.items():
        item = f"keycap_{name}"
        folder = os.path.join(assets, "textures", "item")
        keycap(colour, drawing).save(os.path.join(folder, item + ".png"))
        write_json(os.path.join(assets, "models", "item", item + ".json"),
                   {"parent": "minecraft:item/generated", "textures": {"layer0": f"{MOD}:item/{item}"}})
        write_json(os.path.join(assets, "items", item + ".json"),
                   {"model": {"type": "minecraft:model", "model": f"{MOD}:item/{item}"}})


assert all(len(d) == 6 and all(len(line) == 7 for line in d) for *_, d in KEYCAPS.values()), "drawings of 7x6"
