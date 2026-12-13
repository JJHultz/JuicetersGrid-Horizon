"""Generates JuicetersGrid's Horizon content from the NeoForge mod's resources.

Run from the project root:  python tools/gen_content.py [path to the NeoForge project]

It copies the art (block states, models, item model definitions, textures) and the English names, and writes
what Horizon declares in data instead of Java: data/juicetersgrid/horizon/{block,item,menu,creative_tab}/,
plus the recipes, loot tables and tags this milestone ships. Running it again rewrites everything it owns.
"""
import json
import os
import shutil
import sys

MOD = "juicetersgrid"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.join(ROOT, "tools"))

import gen_gear  # noqa: E402  (the gear lines, which this port adds: docs/GEAR.md)
import laser_printer  # noqa: E402  (the machine that makes them)

JAVA = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
    os.path.dirname(os.path.dirname(ROOT)), "JuicetersGrid")
SRC = os.path.join(JAVA, "src", "main", "resources")
SRC_ASSETS = os.path.join(SRC, "assets", MOD)
SRC_DATA = os.path.join(SRC, "data", MOD)
OUT_ASSETS = os.path.join(ROOT, "assets", MOD)
OUT_DATA = os.path.join(ROOT, "data", MOD)

FACING = {"type": "enum", "values": ["north", "south", "east", "west"]}
LIT = {"type": "boolean"}


def machine(hardness=3.0, resistance=6.0, lit_light=0, unlit_light=0, sounds="minecraft:iron_block",
            shapes=None):
    """A facing machine with a lit state (most of the mod's blocks)."""
    block = {
        "template": "minecraft:iron_block",
        "properties": {"hardness": hardness, "explosion_resistance": resistance, "requires_tool": True,
                       "sounds": sounds, "light": 0},
        "state_properties": {"facing": FACING, "lit": LIT},
        "default_state": {"facing": "north", "lit": "false"},
    }
    if lit_light or unlit_light:
        block["state_light"] = {"properties": ["lit"], "values": {"true": lit_light, "false": unlit_light},
                                "default": unlit_light}
    if shapes is not None:
        block["shapes"] = shapes
    return block


def tall(hardness, resistance, light):
    """A two-block-tall rack (Terminal Cabinet, Server Rack): facing, half and status. It occludes nothing, so
    light reaches what its block entity draws inside it, and pistons can't move it (`noOcclusion`,
    `PushReaction.BLOCK`)."""
    return {
        "template": "minecraft:iron_block",
        "properties": {"hardness": hardness, "explosion_resistance": resistance, "requires_tool": True,
                       "sounds": "minecraft:iron_block", "light": 0, "occludes": False,
                       "push_reaction": "IMMOVEABLE"},
        "state_properties": {"facing": FACING,
                             "half": {"type": "enum", "values": ["lower", "upper"]},
                             "status": {"type": "enum", "values": ["off", "on", "hot"]}},
        "default_state": {"facing": "north", "half": "lower", "status": "off"},
        "state_light": {"properties": ["status"], "values": {"on": light, "hot": light, "off": 0}, "default": 0},
    }


# The rack modules, in the order of the Java `ModuleKind` (and of `modules::KINDS`).
MODULES = """pizza_box clear_case rack_psu managed_psu blanking_panel switch managed_switch kvm_drawer ups rack_chiller
training_rig sim_card blade_chassis mainframe jbod tape_library print_server wiretap router firewall honeypot""".split()


def display(template, properties, default):
    """A block that is never placed (no item, no loot, no collision): the Server Rack draws its states."""
    return {
        "template": template,
        "item": False,
        "properties": {"hardness": -1.0, "explosion_resistance": 3600000.0, "light": 0, "occludes": False},
        "state_properties": properties,
        "default_state": default,
        "collision_shapes": {"default": []},
    }


BLOCKS = {
    # Milestone 1: working.
    "terminal_cabinet": tall(2.5, 6.0, 5),
    "combustion_generator": machine(lit_light=10),
    "poe_cable": {
        "template": "minecraft:chorus_plant",
        "connects_to": f"#{MOD}:poe_connects",
        "thickness": 6,
        "properties": {"hardness": 0.5, "explosion_resistance": 0.5, "sounds": "minecraft:white_wool",
                       "light": 0},
    },
    "solar_array": machine(hardness=2.0,
                           shapes={"default": [[0, 0, 0, 1, 0.375, 1]]}),
    "geothermal_tap": machine(hardness=3.5, resistance=12.0, lit_light=9),
    "battery_bank": {
        **machine(),
        "state_properties": {"facing": FACING, "lit": LIT,
                             "charge": {"type": "enum", "values": ["0", "1", "2", "3", "4"]}},
        "default_state": {"facing": "north", "lit": "false", "charge": "0"},
        "state_light": {"properties": ["charge"], "values": {"1": 4, "2": 4, "3": 4, "4": 4}, "default": 0},
    },
    "ge_bridge": machine(lit_light=6),
    "fuel_cell": machine(lit_light=9, unlit_light=1),
    # Milestone 2: working.
    "server_rack": tall(3.0, 6.0, 6),
    # Never placed: their block states carry the models the Server Rack draws (modules, the install highlight).
    "rack_module": display("minecraft:glass", {"module": {"type": "enum", "values": MODULES},
                                               "lit": LIT},
                           {"module": MODULES[0], "lit": "false"}),
    "rack_highlight": display("minecraft:white_stained_glass",
                              {"size": {"type": "enum", "values": [str(n) for n in range(1, 11)]},
                               "ok": {"type": "boolean"}},
                              {"size": "1", "ok": "true"}),
    # Later milestones: placeable, joined to networks by cable, not working yet.
    "chip_fabricator": machine(lit_light=8),
    "material_digitizer": machine(lit_light=10, unlit_light=2),
    "storage_terminal": machine(lit_light=7),
    "decompiler": machine(lit_light=10, unlit_light=2),
    "io_port": machine(lit_light=6),
    "nano_fabricator": machine(lit_light=10, unlit_light=3),
    # This port's own: where gear is charged, repaired and patched (tools/gen_gear.py has its art).
    "patch_bay": {**machine(lit_light=7, shapes=gen_gear.patch_bay_shapes())},
    # And where it's made (tools/laser_printer.py).
    laser_printer.BLOCK: tall(3.0, 6.0, 9),
}
BLOCKS["patch_bay"]["properties"]["occludes"] = False

# Blocks every network block joins through (PoE Cable connects to these, as GridNode blocks did).
DISPLAY_BLOCKS = {"rack_module", "rack_highlight"}
NETWORK_BLOCKS = [b for b in BLOCKS if b != "poe_cable" and b not in DISPLAY_BLOCKS]

# Rack parts (16 a stack), the stack-of-one items, and what the creative tab leaves out.
PARTS = """cpu_8bit core_memory tape_drive bench_psu desk_fan cpu_16bit reel_to_reel box_fan linear_psu cpu_32bit
ddr_dimm hard_drive server_psu fan_tray cpu_dual_core raid_array ecc_dimm heat_pipe_cooler cpu_multicore hbm_stack
nvme_drive titanium_psu liquid_cooling_loop gpu_pixel_pusher gpu_shader cpu_chiplet gpu_tensor dlt_tape lto_cartridge
yagi_antenna phased_array""".split()
# Modules with part slots, the UPS and the Firewall stack to one, the other modules to 16 (`JGItems.module`).
SINGLES = """packet_sniffer deep_packet_inspector cron_job o3_module pocket_terminal admin_tablet job_pager blade_chassis
clear_case firewall jbod mainframe managed_psu pizza_box rack_psu router tape_library training_rig ups""".split()
RACK_MODULE_STACK_16 = """blanking_panel switch managed_switch kvm_drawer rack_chiller sim_card print_server wiretap
honeypot""".split()
# Items of this port alone, with their art in tools/port_assets: the Locked Recipe a crafting grid shows a
# player who hasn't done a recipe's research.
PORT_ITEMS = {"locked_recipe"}
PORT_ART = os.path.join(ROOT, "tools", "port_assets")
NOT_IN_TAB = {"scan_booth", "data_lift"} | PORT_ITEMS

# Every recipe of the Java mod ships: the plain ones as they are, and the research-locked ones
# (`juicetersgrid:researched_shaped`, matched by the mod's own crafting kind, src/research.rs). Nodes whose
# content arrives in a later milestone of the port show as previews, and their recipes wait.
PORT_PREVIEWS = {"logging_in": "Logging In", "playing_with_fire": "Logging In", "elevator_pitch": "Logging In"}
WAITING_RECIPES = {"scan_booth", "data_lift", "firewall"}

# Creative tab order: what works now first.
TAB_FIRST = ["terminal_cabinet", "poe_cable", "combustion_generator", "solar_array", "geothermal_tap",
             "battery_bank", "fuel_cell", "ge_bridge", "cpu_8bit", "core_memory", "tape_drive", "bench_psu",
             "desk_fan", "cpu_16bit", "reel_to_reel", "box_fan", "linear_psu", "server_rack", *MODULES,
             "cpu_32bit", "ddr_dimm", "hard_drive", "server_psu", "fan_tray", "cpu_dual_core", "raid_array",
             "ecc_dimm", "heat_pipe_cooler", "gpu_pixel_pusher", "gpu_shader", "cpu_multicore", "hbm_stack",
             "nvme_drive", "titanium_psu", "liquid_cooling_loop", "cpu_chiplet", "gpu_tensor", "dlt_tape",
             "lto_cartridge", "yagi_antenna", "phased_array", "copper_wire", "logic_chip", "silicon_blend",
             "silicon", "silicon_wafer", "microchip", "packet_sniffer", "deep_packet_inspector",
             laser_printer.BLOCK, "patch_bay", *gen_gear.GEAR_ITEMS]

MENUS = {
    "terminal_cabinet": {"slots": 8, "data_slots": 20},
    "combustion_generator": {"slots": 1, "data_slots": 6},
    # The readout-only power blocks: one hidden slot (a menu needs at least one), no automation faces.
    "power_block": {"slots": 1, "data_slots": 14},
    # The Server Rack: one hidden slot; its views and module part slots are drawn from the data.
    "server_rack": {"slots": 1, "data_slots": 242},
    # Three inputs and the output; data as ChipFabricatorBlockEntity.data.
    "chip_fabricator": {"slots": 4, "data_slots": 8},
    "nano_fabricator": {"slots": 4, "data_slots": 8},
    # Three inputs and the output; what it's doing, its blueprint, how far it is and the seconds left.
    laser_printer.BLOCK: {"slots": 4, "data_slots": 4},
    # The gear and a spare part.
    "patch_bay": {"slots": 2, "data_slots": 4},
}


def write_json(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        json.dump(value, f, indent=2, ensure_ascii=False)
        f.write("\n")


def read_json(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def reset(path):
    if os.path.isdir(path):
        shutil.rmtree(path)


def copy_assets():
    for sub in ("models", "items", "textures", "particles"):
        reset(os.path.join(OUT_ASSETS, sub))
        shutil.copytree(os.path.join(SRC_ASSETS, sub), os.path.join(OUT_ASSETS, sub))
    gen_gear.gear_art(OUT_ASSETS)
    gen_gear.patch_bay_art(OUT_ASSETS)
    for sub in ("textures", "particles"):
        shutil.copytree(os.path.join(PORT_ART, sub), os.path.join(OUT_ASSETS, sub), dirs_exist_ok=True)
    for name in PORT_ITEMS:
        write_json(os.path.join(OUT_ASSETS, "models", "item", name + ".json"),
                   {"parent": "minecraft:item/generated", "textures": {"layer0": f"{MOD}:item/{name}"}})
        write_json(os.path.join(OUT_ASSETS, "items", name + ".json"),
                   {"model": {"type": "minecraft:model", "model": f"{MOD}:item/{name}"}})
    laser_printer.art(ROOT, OUT_ASSETS, sorted(i for i in gen_gear.GEAR_ITEMS if i.startswith("keycap_")))
    # Block states only for the blocks this milestone registers (the City's come with the City).
    reset(os.path.join(OUT_ASSETS, "blockstates"))
    write_json(os.path.join(OUT_ASSETS, "blockstates", "patch_bay.json"), gen_gear.patch_bay_blockstate())
    write_json(os.path.join(OUT_ASSETS, "blockstates", laser_printer.BLOCK + ".json"), laser_printer.blockstate())
    for block in BLOCKS:
        if block in gen_gear.PORT_BLOCKS:
            continue
        src = os.path.join(SRC_ASSETS, "blockstates", block + ".json")
        write_json(os.path.join(OUT_ASSETS, "blockstates", block + ".json"), read_json(src))
    # Item model definitions only for items that exist here.
    for name in os.listdir(os.path.join(OUT_ASSETS, "items")):
        if name[:-5] not in all_items() | set(gen_gear.MODEL_ONLY):
            os.remove(os.path.join(OUT_ASSETS, "items", name))
    lang = read_json(os.path.join(SRC_ASSETS, "lang", "en_us.json"))
    lang[f"itemGroup.{MOD}.main"] = lang.get(f"itemGroup.{MOD}", "JuicetersGrid")
    lang.update({
        f"{MOD}.rack.parent_button": lang.get(f"{MOD}.rack.parent_button", "Parent"),
        f"{MOD}.milestone.later": "Arrives in a later milestone of the Horizon port.",
        # No in-hand module editor in this port: parts go in once the module is racked.
        f"{MOD}.module.use": "Use on a Server Rack's front to slide it in, then open it there to fit its parts.",
        # Research-locked recipes in a crafting grid, for a player without the research.
        f"{MOD}.research.recipe_locked": "Needs research: %s",
        f"item.{MOD}.locked_recipe": "Locked Recipe",
        **gen_gear.lang(),
    })
    write_json(os.path.join(OUT_ASSETS, "lang", "en_us.json"), lang)


def all_items():
    src = os.path.join(SRC_ASSETS, "items")
    names = {n[:-5] for n in os.listdir(src) if n.endswith(".json")} | PORT_ITEMS
    names |= set(gen_gear.GEAR_ITEMS) | set(gen_gear.PORT_BLOCKS)
    # Block items of blocks this milestone doesn't register yet are left out.
    unregistered = {"scan_booth", "data_lift"}
    return {n for n in names if n not in unregistered}


def item_files():
    out = os.path.join(OUT_DATA, "horizon", "item")
    reset(out)
    gear = {g["id"]: g for g in gen_gear.GEAR}
    for name in sorted(all_items()):
        if name in BLOCKS:
            continue
        if name in gear:
            write_json(os.path.join(out, name + ".json"), gen_gear.item_file(gear[name]))
            continue
        item = {"template": "minecraft:paper"}
        if name in PARTS or name in RACK_MODULE_STACK_16:
            item["max_stack_size"] = 16
        elif name in SINGLES or name in PORT_ITEMS:
            item["max_stack_size"] = 1
        write_json(os.path.join(out, name + ".json"), item)


def block_files():
    out = os.path.join(OUT_DATA, "horizon", "block")
    reset(out)
    for name, block in BLOCKS.items():
        write_json(os.path.join(out, name + ".json"), block)


def menus_and_tab():
    out = os.path.join(OUT_DATA, "horizon", "menu")
    reset(out)
    for name, menu in MENUS.items():
        write_json(os.path.join(out, name + ".json"), menu)
    items = [n for n in TAB_FIRST if n in all_items()]
    items += sorted(n for n in all_items() if n not in items and n not in NOT_IN_TAB and n not in DISPLAY_BLOCKS)
    tab = {"title": f"itemGroup.{MOD}.main", "icon": f"{MOD}:terminal_cabinet",
           "items": [f"{MOD}:{n}" for n in items]}
    reset(os.path.join(OUT_DATA, "horizon", "creative_tab"))
    write_json(os.path.join(OUT_DATA, "horizon", "creative_tab", "main.json"), tab)


def plain_loot(table):
    """A block loot table without vanilla's `"conditions": [{"condition": ...}]` lists, which Horizon's mod loot
    reader (this build) takes as never passing: a table with one drops nothing at all. The two-tall racks'
    upper half is kept from dropping in code (`block_drops`) instead of by a `half` condition, and blocks drop
    whole from explosions."""
    pools = []
    for pool in table.get("pools", []):
        entries = [{k: v for k, v in entry.items() if k != "conditions"} for entry in pool.get("entries", [])]
        rolls = pool.get("rolls", 1)
        pools.append({"rolls": int(rolls) if isinstance(rolls, float) and rolls.is_integer() else rolls,
                      "entries": entries})
    return {"type": table.get("type", "minecraft:block"), "pools": pools}


def recipes_loot_tags():
    out = os.path.join(OUT_DATA, "recipe")
    reset(out)
    researched = []
    recipes = {f: read_json(os.path.join(SRC_DATA, "recipe", f)) for f in os.listdir(os.path.join(SRC_DATA, "recipe"))}
    recipes["patch_bay.json"] = gen_gear.PATCH_BAY_RECIPE
    recipes[laser_printer.BLOCK + ".json"] = laser_printer.RECIPE
    for file, recipe in sorted(recipes.items()):
        if file[:-5] in WAITING_RECIPES:
            continue
        write_json(os.path.join(out, file), recipe)
        if recipe["type"] == f"{MOD}:researched_shaped":
            for value in recipe["key"].values():
                assert isinstance(value, str) and not value.startswith("#"), (file, value)
            researched.append(recipe)
    research_tree(researched)
    # The one recipe that stands in for every researched recipe a player hasn't researched (src/research.rs).
    write_json(os.path.join(out, "research_lock.json"), {"type": f"{MOD}:research_lock"})

    out = os.path.join(OUT_DATA, "loot_table", "blocks")
    reset(os.path.join(OUT_DATA, "loot_table"))
    for name in BLOCKS:
        if name in DISPLAY_BLOCKS:
            continue
        if name in gen_gear.PORT_BLOCKS:
            table = {"pools": [{"entries": [{"type": "minecraft:item", "name": f"{MOD}:{name}"}]}]}
        else:
            table = read_json(os.path.join(SRC_DATA, "loot_table", "blocks", name + ".json"))
        write_json(os.path.join(out, name + ".json"), plain_loot(table))

    reset(os.path.join(OUT_DATA, "tags"))
    write_json(os.path.join(OUT_DATA, "tags", "item", "fuel_cell_fuels.json"),
               read_json(os.path.join(SRC_DATA, "tags", "item", "fuel_cell_fuels.json")))
    write_json(os.path.join(OUT_DATA, "tags", "block", "poe_connects.json"),
               {"values": [f"{MOD}:{b}" for b in NETWORK_BLOCKS]})
    pickaxe = [f"{MOD}:{b}" for b in BLOCKS if BLOCKS[b].get("properties", {}).get("requires_tool")]
    write_json(os.path.join(ROOT, "data", "minecraft", "tags", "block", "mineable", "pickaxe.json"),
               {"values": pickaxe})
    for tag, ids in gen_gear.item_tags().items():
        write_json(os.path.join(ROOT, "data", "minecraft", "tags", "item", tag + ".json"), {"values": ids})


def java_items():
    """JGItems constant name -> item id (the constants are the ids in capitals)."""
    known = set(all_items())
    later = {"scan_booth", "data_lift"}
    return lambda const: (const.lower() if const.lower() in known else "" if const.lower() in later
                          else sys.exit(f"Unknown JGItems.{const}"))


def research_tree(researched):
    """src/research_tree.rs: ResearchTree.NODES, and the item ids the research-locked recipes use."""
    import re
    source = open(os.path.join(JAVA, "src", "main", "java", "com", "jace", MOD, "research", "ResearchTree.java"),
                  encoding="utf-8").read()
    body = source[source.index("NODES = List.of(") + len("NODES = List.of("):source.index("private static ResearchNode node(")]
    body = re.sub(r"//[^\n]*", "", body)
    item = java_items()
    nodes = []
    for m in re.finditer(r'(node|preview)\(\s*"(\w+)",\s*(\d+),\s*(\d+),\s*(\d+),(.*?)\)\s*(?=,\s*(?:node|preview)\(|\s*\);)',
                         body, re.S):
        kind, nid, index, col, row, rest = m.groups()
        rest = " ".join(rest.split())
        if kind == "node":
            a = re.fullmatch(r"([\d_]+), ([\d_]+), List\.of\(([^)]*)\), JGItems\.(\w+), List\.of\(([^)]*)\)", rest)
            assert a, (nid, rest)
            data_kb, cycles, req, icon, unlocks = a.groups()
            arrives = ""
        else:
            a = re.fullmatch(r'List\.of\(([^)]*)\), JGItems\.(\w+), "([^"]*)"', rest)
            assert a, (nid, rest)
            req, icon, arrives = a.groups()
            data_kb, cycles, unlocks = "0", "0", ""
        assert int(index) == len(nodes), nid
        if nid in PORT_PREVIEWS:
            data_kb, cycles, unlocks, arrives = "0", "0", "", PORT_PREVIEWS[nid]
        reqs = [r.strip().strip('"') for r in req.split(",") if r.strip()]
        reqs = ["hello_world" if r == "ROOT" else r for r in reqs]
        nodes.append({"id": nid, "tree": 0, "col": int(col), "row": int(row), "data_kb": int(data_kb.replace("_", "")),
                      "cycles": int(cycles.replace("_", "")), "requires": reqs, "icon": item(icon),
                      "unlocks": [item(u.strip().removeprefix("JGItems.")) for u in unlocks.split(",") if u.strip()],
                      "arrives": arrives})
    assert len(nodes) == source.count('node("') + source.count('preview("'), "a node was missed"
    known = all_items()
    for tree, gear_nodes in enumerate(gen_gear.TREES, 1):
        for nid, col, row, data_kb, cycles, requires, icon, unlocks, *_ in gear_nodes:
            assert ":" in icon or icon in known, (nid, icon)
            assert all(u in known or u in gen_gear.PATCHES for u in unlocks), (nid, unlocks)
            nodes.append({"id": nid, "tree": tree, "col": col, "row": row, "data_kb": data_kb, "cycles": cycles,
                          "requires": requires, "icon": icon, "unlocks": unlocks, "arrives": ""})
    ids = {n["id"] for n in nodes}
    assert len(ids) == len(nodes), "two nodes share an id"
    for n in nodes:
        assert all(r in ids for r in n["requires"]), n["id"]
    for r in researched:
        assert r["research"] in ids, r["research"]
    recipe_items = sorted({v for r in researched for v in r["key"].values()} | {r["result"]["id"] for r in researched})
    q = lambda xs: "&[" + ", ".join(f'"{x}"' for x in xs) + "]"
    lines = ["//! Generated by tools/gen_content.py from the NeoForge mod's ResearchTree.java and, for tree 1 and up (gear),",
             "//! tools/gen_gear.py: don't edit.",
             "",
             "use crate::research::Node;",
             "",
             "/// `ResearchTree.NODES`, in the order of their saved indices, then this port's gear nodes.",
             "pub const NODES: &[Node] = &["]
    for n in nodes:
        lines.append(f'    Node {{ id: "{n["id"]}", tree: {n["tree"]}, col: {n["col"]}, row: {n["row"]}, data_kb: {n["data_kb"]}, '
                     f'cycles: {n["cycles"]}, requires: {q(n["requires"])}, icon: "{n["icon"]}", '
                     f'unlocks: {q(n["unlocks"])}, arrives: "{n["arrives"]}" }},')
    lines += ["];", "",
              "/// Every item the research-locked recipes name, so their crafting kind can match them.",
              "pub const RECIPE_ITEMS: &[&str] = &["]
    lines += [f'    "{i}",' for i in recipe_items]
    lines += ["];", ""]
    with open(os.path.join(ROOT, "src", "research_tree.rs"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines))
    print(f"Wrote {len(nodes)} research nodes and {len(researched)} research-locked recipes")


def main():
    if not os.path.isdir(SRC_ASSETS):
        sys.exit(f"No NeoForge resources at {SRC_ASSETS}")
    copy_assets()
    item_files()
    block_files()
    menus_and_tab()
    recipes_loot_tags()
    items = len(all_items() - BLOCKS.keys())
    print(f"Wrote {len(BLOCKS)} blocks and {items} items into {ROOT}")


if __name__ == "__main__":
    main()
