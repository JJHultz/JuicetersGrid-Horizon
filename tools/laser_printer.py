"""The Laser Printer: its block, its screen, and the shapes it prints (docs/GEAR.md).

Called by tools/gen_content.py, after the gear's own art. It's two blocks tall and as white as the fabricators: a cabinet
with a screen, a bed, a glass chamber, and a gantry on top that the game moves the laser head along (src/printer.rs).

What it prints is drawn a row at a time, so each thing it makes is flattened here into one picture (its parts as they
look when new), an outline of that for what's still to come, and the runs of pixels in each row (src/print_shapes.rs).
"""
import os

from PIL import Image

from gear_draw import CANVAS, MOD, beige_panel, write_json

BLOCK = "laser_printer"

RECIPE = {
    "type": f"{MOD}:researched_shaped", "research": "switchblade", "category": "misc",
    "pattern": ["ILI", "MGM", "IPI"],
    "key": {"I": "minecraft:iron_ingot", "L": "minecraft:redstone_lamp", "M": f"{MOD}:microchip",
            "G": "minecraft:glass", "P": "minecraft:piston"},
    "result": {"id": f"{MOD}:{BLOCK}", "count": 1},
}

LANG = {
    f"block.{MOD}.{BLOCK}": "Laser Printer",
    f"container.{MOD}.{BLOCK}": "Laser Printer",
    **{f"{MOD}.{BLOCK}.{key}": text for key, text in {
        "print": "Print",
        "cancel": "Cancel",
        "gear": "Gear",
        "keycaps": "Keycaps",
        "idle": "Pick a blueprint",
        "printing": "Printing",
        "no_power": "No power",
        "full": "Take the print out",
        "cost": "%s s at %s FE/t",
        "needs": "Research %s first",
        "have": "You have %s of %s",
    }.items()},
}

# What it prints: the parts gear is drawn from, or None for an item that is one flat picture; and whether its model
# leans to the right as the game's tools do.
PRINTS = {
    "switchblade": (["hilt", "hinges", "root_r", "root_l", "end_r", "end_l", "root_glow_r", "root_glow_l", "end_glow_r",
                     "end_glow_l", "lights"], True),
    "microkernel": (["handle", "axe", "axe_glow", "lights"], True),
    "patch_cable": (["grip", "coil", "lights"], True),
    "safe_boots": (["pair", "lights"], False),
    "num_pad": (["case", "keys", "lights"], False),
}
LIGHT = (74, 240, 120)
# A closed Switchblade's edge.
SHUT = (124, 128, 128)

WHITE, PALE, GREY, STEEL = (229, 233, 236), (206, 212, 217), (184, 190, 198), (138, 145, 152)
DARK, INK, RED, EMBER = (58, 64, 74), (24, 28, 36), (232, 64, 42), (255, 150, 70)
GHOST, GHOST_IN = (110, 226, 255), (46, 128, 168)


def noisy(base, width=16, height=16, amount=2):
    image = Image.new("RGBA", (width, height))
    for y in range(height):
        for x in range(width):
            n = (x * 7 + y * 13 + x * y * 3) % (2 * amount + 1) - amount
            image.putpixel((x, y), tuple(max(0, min(255, c + n)) for c in base) + (255,))
    return image


def box(image, x0, y0, x1, y1, colour):
    for y in range(y0, y1 + 1):
        for x in range(x0, x1 + 1):
            image.putpixel((x, y), tuple(colour) + (255,))


def textures():
    out = {}
    # The cabinet's faces use the lower seven rows, the gantry's the upper five.
    side = noisy(WHITE)
    for top, bottom in ((0, 4), (9, 15)):
        box(side, 0, top, 15, top, (246, 248, 250))
        box(side, 0, bottom, 15, bottom, GREY)
        box(side, 15, top, 15, bottom, GREY)
    for x in range(3, 13, 2):
        box(side, x, 11, x, 13, STEEL)
    box(side, 4, 2, 11, 2, STEEL)
    out["side"] = side

    for suffix, on in (("", False), ("_on", True)):
        front = side.copy()
        box(front, 1, 10, 14, 14, WHITE)
        # The screen: a line of text, and how far it's got.
        box(front, 2, 10, 9, 14, STEEL)
        box(front, 3, 11, 8, 13, INK)
        box(front, 3, 11, 5, 11, LIGHT if on else (31, 90, 48))
        box(front, 3, 13, 7 if on else 3, 13, EMBER if on else (31, 90, 48))
        for x, colour in ((11, LIGHT if on else DARK), (13, RED if on else DARK)):
            box(front, x, 11, x, 11, colour)
        box(front, 11, 13, 13, 13, GREY)
        # The gantry's face: a warning strip, lit while the laser is.
        box(front, 1, 1, 14, 3, WHITE)
        for x in range(2, 14):
            box(front, x, 2, x, 2, ((EMBER if x % 3 else RED) if on else (DARK if x % 3 else STEEL)))
        out["front" + suffix] = front

        bed = noisy((44, 49, 58), amount=1)
        for n in range(2, 15, 3):
            line = (150, 70, 40) if on else (66, 73, 85)
            box(bed, n, 1, n, 14, line)
            box(bed, 1, n, 14, n, line)
        for x, y in ((1, 1), (14, 1), (1, 14), (14, 14)):
            box(bed, x, y, x, y, STEEL)
        out["bed" + suffix] = bed

        under = noisy((36, 40, 48), amount=1)
        for x in range(3, 13):
            for y in (3, 12):
                box(under, x, y, x, y, (255, 214, 190) if on else (84, 90, 100))
        out["under" + suffix] = under

    top = noisy(WHITE)
    box(top, 0, 0, 15, 0, (246, 248, 250))
    box(top, 0, 15, 15, 15, GREY)
    box(top, 15, 0, 15, 15, GREY)
    box(top, 3, 3, 12, 12, STEEL)
    box(top, 4, 4, 11, 11, INK)
    for x in range(4, 12, 2):
        box(top, x, 4, x, 11, DARK)
    out["top"] = top

    # Seen through the chamber: a dark wall with a ruler up its side.
    back = noisy((40, 45, 54), amount=1)
    for y in range(0, 16):
        if y % 2 == 0:
            box(back, 3, y, 4 if y % 4 else 5, y, (96, 104, 118))
    out["back"] = back

    glass = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    for x, y in ((4, 11), (5, 10), (6, 9), (7, 8), (4, 9), (5, 8), (10, 4), (11, 3)):
        glass.putpixel((x, y), (236, 246, 250, 255))
    out["glass"] = glass
    out["frame"] = noisy(PALE)

    rail = noisy(STEEL, amount=1)
    for y in range(0, 16, 4):
        box(rail, 0, y, 15, y, (196, 202, 208))
        box(rail, 0, y + 3, 15, y + 3, (92, 99, 108))
    out["rail"] = rail

    # The head: a white carriage with a dark foot and a red band.
    head = noisy(WHITE)
    box(head, 0, 0, 15, 2, (246, 248, 250))
    box(head, 0, 8, 15, 10, RED)
    box(head, 0, 14, 15, 15, DARK)
    out["head"] = head
    nozzle = noisy(DARK, amount=1)
    box(nozzle, 0, 12, 15, 15, STEEL)
    out["nozzle"] = nozzle
    lens = noisy((255, 226, 206), amount=1)
    out["lens"] = lens
    return out


def face(texture, uv, cull=None, glow=False):
    return {"uv": uv, "texture": "#" + texture, **({"cullface": cull} if cull else {})}


def element(a, b, faces, **more):
    return {"from": a, "to": b, "faces": faces, **more}


def chamber(y0, y1):
    """The posts, the back wall and the glass sides, over one half's heights."""
    high = y1 - y0
    uv = lambda u0, u1: [u0, 16 - min(high, 16), u1, 16]
    parts = []
    for x in (0, 14):
        for z in (0, 14):
            parts.append(element([x, y0, z], [x + 2, y1, z + 2], {
                d: face("frame", uv(0, 2)) for d in ("north", "south", "west", "east")}))
    parts.append(element([2, y0, 15], [14, y1, 16], {
        "north": face("back", uv(2, 14)), "south": face("frame", uv(2, 14))}))
    for x in (0.5, 15):
        parts.append(element([x, y0, 2], [x + 0.5, y1, 14], {
            d: face("glass", uv(2, 14)) for d in ("west", "east")}))
    return parts


def lower():
    cabinet = element([0, 0, 0], [16, 7, 16], {
        "north": face("front", [0, 9, 16, 16], "north"),
        **{d: face("side", [0, 9, 16, 16], d) for d in ("south", "west", "east")},
        "up": face("frame", [0, 0, 16, 16]), "down": face("frame", [0, 0, 16, 16], "down")})
    bed = element([2, 7, 2], [14, 8, 14], {
        "up": face("bed", [2, 2, 14, 14]),
        **{d: face("rail", [2, 0, 14, 1]) for d in ("north", "south", "west", "east")}})
    return [cabinet, bed, *chamber(7, 16)]


def upper():
    gantry = element([0, 11, 0], [16, 16, 16], {
        "north": face("front", [0, 0, 16, 5], "north"),
        **{d: face("side", [0, 0, 16, 5], d) for d in ("south", "west", "east")},
        "up": face("top", [0, 0, 16, 16], "up"), "down": face("under", [0, 0, 16, 16])})
    rails = [element([2, 9, z], [14, 10, z + 1], {
        d: face("rail", [2, 0, 14, 1] if d != "up" else [2, 4, 14, 5]) for d in ("north", "south", "up", "down")})
        for z in (4, 11)]
    # The two lasers in the back corners that meet the head's.
    side_lasers = [element([x, 8, 12], [x + 2, 10, 14], {
        d: face("nozzle", [0, 0, 4, 4]) for d in ("north", "west", "east", "up", "down")}) for x in (2, 12)]
    return [gantry, *rails, *side_lasers, *chamber(0, 11)]


def shift(elements, up):
    return [{**e, "from": [e["from"][0], e["from"][1] + up, e["from"][2]],
             "to": [e["to"][0], e["to"][1] + up, e["to"][2]],
             "faces": {d: {k: v for k, v in f.items() if k != "cullface"} for d, f in e["faces"].items()}} for e in elements]


def models(assets):
    for suffix in ("", "_on"):
        tex = {n: f"{MOD}:block/{BLOCK}_{n}" for n in ("side", "top", "back", "glass", "frame", "rail", "nozzle")}
        tex.update({n: f"{MOD}:block/{BLOCK}_{n}{suffix}" for n in ("front", "bed", "under")})
        tex["particle"] = tex["side"]
        for half, elements in (("lower", lower()), ("upper", upper())):
            write_json(os.path.join(assets, "models", "block", f"{BLOCK}_{half}{suffix}.json"),
                       {"parent": "minecraft:block/block", "textures": tex, "elements": elements})
        if not suffix:
            # In a slot and in the hand, both halves at once, small enough to fit.
            scaled = lambda turn, at, size: {"rotation": turn, "translation": at, "scale": [size] * 3}
            write_json(os.path.join(assets, "models", "item", f"{BLOCK}.json"), {
                "parent": "minecraft:block/block", "textures": tex, "elements": shift(lower(), 0) + shift(upper(), 16),
                "display": {
                    "gui": scaled([30, 225, 0], [0, -3, 0], 0.4),
                    "ground": scaled([0, 0, 0], [0, 1, 0], 0.2),
                    "fixed": scaled([0, 180, 0], [0, -3.5, 0], 0.4),
                    "thirdperson_righthand": scaled([75, 45, 0], [0, 1, 0], 0.28),
                    "thirdperson_lefthand": scaled([75, 45, 0], [0, 1, 0], 0.28),
                    "firstperson_righthand": scaled([0, 135, 0], [0, 0, 0], 0.28),
                    "firstperson_lefthand": scaled([0, 135, 0], [0, 0, 0], 0.28),
                }})
    write_json(os.path.join(assets, "items", f"{BLOCK}.json"),
               {"model": {"type": "minecraft:model", "model": f"{MOD}:item/{BLOCK}"}})


def blockstate():
    variants = {}
    for facing, turn in (("north", 0), ("east", 90), ("south", 180), ("west", 270)):
        for half in ("lower", "upper"):
            for status in ("off", "on", "hot"):
                model = {"model": f"{MOD}:block/{BLOCK}_{half}" + ("" if status == "off" else "_on")}
                variants[f"facing={facing},half={half},status={status}"] = {**model, "y": turn} if turn else model
    return {"variants": variants}


# --- the screen ------------------------------------------------------------------------------------------

SCREEN = (314, 206)


def screen(assets):
    """Three inputs, a CRT that shows the print, the output, the blueprints' CRT and the inventory."""
    width, height = SCREEN
    image, hole, crt = beige_panel(width, height)
    for y in (27, 47, 67):
        hole(13, y)
    crt(36, 17, 112, 92)
    hole(153, 47)
    crt(176, 17, 130, 181)
    for row in range(3):
        for column in range(9):
            hole(8 + column * 18, height - 82 + row * 18)
    for column in range(9):
        hole(8 + column * 18, height - 24)
    image.save(os.path.join(assets, "textures", "gui", f"{BLOCK}.png"))


# --- what it prints --------------------------------------------------------------------------------------

def depth_of(assets, name):
    import json
    with open(os.path.join(assets, "models", "item", "gear", name + ".json"), encoding="utf-8") as f:
        e = json.load(f)["elements"][0]
    return round(e["to"][2] - e["from"][2], 3)


def flatten(assets, item, parts):
    """One picture of a piece of gear's parts, the thickest in front, and how deep each pixel is."""
    picture, deep = Image.new("RGBA", (CANVAS, CANVAS), (0, 0, 0, 0)), {}
    layers = sorted((depth_of(assets, f"{item}_1_{p}"), p) for p in parts)
    for depth, name in layers:
        image = Image.open(os.path.join(assets, "textures", "item", "gear", f"{item}_1_{name}.png")).convert("RGBA")
        tint = LIGHT if name == "lights" else SHUT if item == "switchblade" else LIGHT
        for y in range(CANVAS):
            for x in range(CANVAS):
                r, g, b, a = image.getpixel((x, y))
                if a:
                    if name == "lights" or "glow" in name:
                        r, g, b = tint
                    picture.putpixel((x, y), (r, g, b, 255))
                    deep[(x, y)] = depth
    return picture, deep


def outline(picture):
    """What's still to come: the picture's edge in light, and every other pixel within it."""
    size = picture.width
    solid = lambda x, y: 0 <= x < size and 0 <= y < size and picture.getpixel((x, y))[3] > 0
    out = Image.new("RGBA", picture.size, (0, 0, 0, 0))
    for y in range(size):
        for x in range(size):
            if not solid(x, y):
                continue
            edge = not all(solid(x + dx, y + dy) for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)))
            if edge:
                out.putpixel((x, y), GHOST + (255,))
            elif (x + y) % 2 == 0 and y % 2 == 0:
                out.putpixel((x, y), GHOST_IN + (255,))
    return out


def shapes(root, assets, flat):
    """src/print_shapes.rs, and each print's two pictures. `flat` names the items that are one picture already."""
    folder = os.path.join(assets, "textures", "block", "print")
    os.makedirs(folder, exist_ok=True)
    lines = ["//! Generated by tools/laser_printer.py: don't edit.",
             "//!",
             "//! The shape of everything the Laser Printer makes, as the rows its laser traces.",
             "",
             "/// One print: how many pixels its picture is a side (`block/print/<id>`), whether its item's model leans, and",
             "/// its runs of pixels from the bottom row up: the row (from the picture's bottom), the first pixel, the one after",
             "/// the last, and how deep they are in tenths of a model unit.",
             "pub struct Shape {",
             "    pub id: &'static str,",
             "    pub size: u8,",
             "    pub leans: bool,",
             "    pub runs: &'static [(u8, u8, u8, u8)],",
             "}",
             "",
             "pub const SHAPES: &[Shape] = &["]
    for item, (parts, leans) in {**PRINTS, **{name: (None, False) for name in flat}}.items():
        if parts:
            picture, deep = flatten(assets, item, parts)
        else:
            picture = Image.open(os.path.join(assets, "textures", "item", item + ".png")).convert("RGBA")
            deep = {(x, y): 1.0 for x in range(16) for y in range(16) if picture.getpixel((x, y))[3] > 0}
        picture.save(os.path.join(folder, item + ".png"))
        outline(picture).save(os.path.join(folder, item + "_ghost.png"))
        size = picture.width
        runs = []
        for y in reversed(range(size)):
            for x in range(size):
                if (x, y) not in deep:
                    continue
                depth = round(deep[(x, y)] * 10)
                last = runs[-1] if runs else None
                if last and last[0] == size - 1 - y and last[2] == x and last[3] == depth:
                    last[2] = x + 1
                else:
                    runs.append([size - 1 - y, x, x + 1, depth])
        rows = ", ".join("({}, {}, {}, {})".format(*run) for run in runs)
        lines.append(f'    Shape {{ id: "{item}", size: {size}, leans: {str(leans).lower()}, runs: &[{rows}] }},')
    lines += ["];", ""]
    with open(os.path.join(root, "src", "print_shapes.rs"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines))


def art(root, assets, flat):
    folder = os.path.join(assets, "textures", "block")
    for name, image in textures().items():
        image.save(os.path.join(folder, f"{BLOCK}_{name}.png"))
    models(assets)
    screen(assets)
    shapes(root, assets, flat)
