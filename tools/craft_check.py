#!/usr/bin/env python3
"""Craft solcarrot:food_book (shapeless book + carrot) in a real table.

Called by tools/e2e.sh with the open game's control socket, modelled on
ports/bhc/tools/craft_check.py: the harness crafting grid is slots 100-108
row-major with result 200 in `ctl screen`. Cases, in order:

1. negative control: only a book in the grid -> no result (the grid is live,
   so an empty result is the recipe's answer, not a closed menu);
2. book + carrot -> exactly one solcarrot:food_book, and taking it leaves
   zero books and zero carrots in the inventory (ingredients consumed exact).

Exits 1 naming the observed result on the first mismatch.
"""
import json
import subprocess
import sys

sock, ctl, x, y, z = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5]


def run(*args):
    out = subprocess.run(
        [ctl, "--socket", sock, "--timeout", "30", *args],
        text=True,
        capture_output=True,
    )
    try:
        return json.loads(out.stdout)
    except json.JSONDecodeError:
        raise SystemExit(f"ctl {' '.join(args)}: {out.stdout}{out.stderr}")


def wait(ticks=4):
    run("wait", str(ticks))


def slots():
    screen = run("screen")
    if "slots" not in screen:
        raise SystemExit(f"no menu is open: {screen}")
    return screen["slots"]


def find(item):
    for slot in slots():
        if slot.get("item") == item:
            return slot["slot"]
    raise SystemExit(f"missing ingredient {item} in the inventory")


def result():
    stack = [s for s in slots() if s["slot"] == 200]
    if not stack or not stack[0].get("item"):
        return None
    return stack[0]


def place(item, target):
    slot = find(item)
    run("click-slot", str(slot))
    wait(1)
    run("click-slot", str(target), "right")
    wait(1)
    run("click-slot", str(slot))
    wait(2)


def setup(items):
    try:
        run("close")
    except SystemExit:
        pass
    wait(5)
    run("setblock", x, y, z, "minecraft:air")
    run("setblock", x, y, z, "minecraft:crafting_table")
    wait(2)
    run("command", f"tp @s {float(x) - 0.5} {y} {float(z) + 0.5}")
    wait(3)
    run("command", "clear @s")
    for item in items:
        run("give", item, "1")
    wait(3)
    reply = run("interact", x, y, z)
    print("debug interact:", reply)
    wait(5)
    for _ in range(10):
        if "slots" in run("screen"):
            return
        wait(2)
    raise SystemExit("the crafting table did not open a menu")


def counts():
    return run("inventory").get("counts", {})


failures = []

# 1. Negative control: a book alone crafts nothing.
setup(["minecraft:book"])
place("minecraft:book", 100)
got = result()
print("book alone ->", json.dumps(got))
if got is not None:
    failures.append(f"control crafted {got.get('count')} {got.get('item')} from a book alone")

# 2. The jar recipe: book + carrot -> one food book, ingredients consumed.
setup(["minecraft:book", "minecraft:carrot"])
place("minecraft:book", 100)
place("minecraft:carrot", 101)
got = result()
print("book + carrot ->", json.dumps(got))
if not got or got.get("item") != "solcarrot:food_book" or got.get("count") != 1:
    failures.append(f"expected 1 solcarrot:food_book, got {got}")
else:
    run("click-slot", "200", "shift")
    wait(3)
    run("close")
    wait(3)
    got_counts = counts()
    print("inventory after taking it ->", json.dumps(got_counts))
    if got_counts.get("solcarrot:food_book", 0) != 1:
        failures.append(
            f"inventory holds {got_counts.get('solcarrot:food_book', 0)} solcarrot:food_book, expected 1"
        )
    for item in ["minecraft:book", "minecraft:carrot"]:
        if got_counts.get(item, 0) != 0:
            failures.append(f"{got_counts.get(item, 0)} {item} left, so the grid was not consumed")

if failures:
    for failure in failures:
        print("FAIL:", failure)
    sys.exit(1)
print("CRAFT PASS: shapeless book + carrot -> 1 solcarrot:food_book, ingredients consumed")
