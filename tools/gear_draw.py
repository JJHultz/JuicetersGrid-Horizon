"""What every line of gear is drawn with: pixel drawings as thin models, and the mod's screen panels."""
import json
import os

from PIL import Image

MOD = "juicetersgrid"

# A pixel of the drawings is half a model unit (1/32 block), on a canvas this many pixels square.
CANVAS = 48
UNIT = 0.5
MID = CANVAS // 2
# The lowest row drawn on.
BOTTOM = 4


def write_json(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        json.dump(value, f, separators=(",", ":"), ensure_ascii=False)
        f.write("\n")


def mirror(px):
    return {(-1 - x, y): c for (x, y), c in px.items()}


def part(of, keep):
    return {p: c for p, c in of.items() if keep(p)}


def art(rows, colours, bottom, glow="G"):
    """Pixels from lines of letters, the last line at row `bottom` and the middle of each line at 0: what's painted,
    and what glows (white, for the game to tint)."""
    solid, lit = {}, {}
    for up, line in enumerate(reversed(rows)):
        for i, letter in enumerate(line):
            at = (i - len(line) // 2, bottom + up)
            if letter in glow:
                lit[at] = (255, 255, 255)
            elif letter != ".":
                solid[at] = colours[letter]
    return solid, lit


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


def in_hand(gui, gui_at=(0, 0, 0), up=0.0):
    """Where hands and slots hold something drawn upright that leans to the right: the game's own places for a
    sword, `up` from there."""
    return {
        "gui": {"rotation": [0, 0, 0], "translation": list(gui_at), "scale": [gui] * 3},
        "ground": {"rotation": [0, 0, 0], "translation": [0, 2, 0], "scale": [0.55] * 3},
        "fixed": {"rotation": [0, 180, 0], "scale": [0.95] * 3},
        "head": {"rotation": [0, 180, 0], "translation": [0, 13, 7], "scale": [1, 1, 1]},
        "thirdperson_righthand": {"rotation": [0, -90, 55], "translation": [0, 4.4 + up, 0.6], "scale": [0.95] * 3},
        "thirdperson_lefthand": {"rotation": [0, 90, -55], "translation": [0, 4.4 + up, 0.6], "scale": [0.95] * 3},
        # Turned a little toward the player, so its face shows. The left hand's is its exact mirror image: the game
        # negates the last two turns there, and what leans right has to lean left first.
        "firstperson_righthand": {"rotation": [0, -78, 22], "translation": [-0.4, 2.8 + up, -2.2], "scale": [0.66] * 3},
        "firstperson_lefthand": {"rotation": [0, -78, -68], "translation": [-0.4, 2.8 + up, -2.2], "scale": [0.66] * 3},
    }


# How many poses a fold has, its start and its end included.
FRAMES = 17


def folding_item(assets, item, name, version, renderer, display, texture):
    """An item whose parts the game poses from code (src/gear_model.rs), by how far it has folded."""
    entries = []
    for frame in range(FRAMES):
        open_ = frame / (FRAMES - 1)
        base = f"{name}_base_{frame}"
        write_json(os.path.join(assets, "models", "item", "gear", base + ".json"),
                   {"gui_light": "front", "textures": {"particle": f"{MOD}:item/gear/{texture}"},
                    "display": display(open_)})
        entries.append({"threshold": round((frame - 0.5) / (FRAMES - 1), 5) if frame else 0.0, "model": {
            "type": "minecraft:special", "base": f"{MOD}:item/gear/{base}",
            "model": {"type": f"{MOD}:{renderer}", "version": version, "open": open_}}})
    write_json(os.path.join(assets, "items", item + ".json"),
               {"model": {"type": "minecraft:range_dispatch", "property": f"{MOD}:fold",
                          "entries": entries, "fallback": entries[0]["model"]}})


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
