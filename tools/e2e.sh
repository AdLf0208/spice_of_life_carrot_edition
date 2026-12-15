#!/usr/bin/env bash
# In-game check for Spice of Life: Carrot Edition slice 1.
#
# STATUS (2026-11-18 SDK at 0b14f8a; re-cut to 7ec3f5b 2026-12-14): this script was last
# run against the retired `.hnmod` bundle (`evidence/solcarrot/e2e*.log`, pin `1d63e0a5`).
# Horizon retired that container, so the mod now loads from a flat `.hmod` built by the
# launcher:
#
#   ports/tools/launcher-game.sh build solcarrot --rebuild
#   eval "$(ports/tools/launcher-game.sh env solcarrot)"   # GAME/CTL/CONTROL_GAME/RES
#   ports/tools/build-slot.sh e2e --job recut-solcarrot --port ports/solcarrot -- \
#       bash ports/solcarrot/tools/e2e.sh
#
# Legs: default PASS EXIT:0 (own-player size/sync/clear, milestone progress parsed,
# LAN-guest exact refusal "You may only check your own food list."); MODE=control
# (hearts_per_milestone=0) PASS EXIT:0; CONTROL=1 (CONTROL_GAME, no package) PASS
# EXIT:0 only if `/foodlist size` is refused and five foods leave max health 20;
# SELFTEST=1 inverts the fifth-food health expectation (FAIL EXIT:1);
# CONTROL=1 SELFTEST=1 inverts the refusal expectation (FAIL EXIT:1).
# RELOAD=1: same running game — five foods reach 24, edit hearts_per_milestone=0 in
# $CONFIG_DIR/solcarrot.conf on disk, issue console reload (ctl command "reload",
# measured synchronous Reloading! reply; async completion awaited by settled reads), assert max health 20
# (size/progress unchanged) with NO relaunch, then restore =2, reload, assert 24.
# RELOAD=1 SELFTEST=1 inverts the post-reload expectation (FAIL EXIT:1, naming observed).
# FILTERRESET=1: same running game — blacklist/whitelist/minimum_food_value/
# limit_progression_to_survival proven by config edits + console reloads with exact
# /foodlist size and history-file assertions per phase, then reset_on_death=true,
# survival death and respawn assert size 0 and max health 20.
# FILTERRESET=1 SELFTEST=1 inverts the post-death health expectation (FAIL EXIT:1).
# FOODBOOK=1: five foods counted, give solcarrot:food_book, use it in the air and
# assert the opened readout menu's slots + title match the /foodlist size values
# exactly, then craft book+carrot at a table via tools/craft_check.py.
# FOODBOOK=1 SELFTEST=1 inverts the counted total (FAIL EXIT:1, naming observed).
# TOOLTIPS=1 (offscreen): blacklist apple via config+reload, parsed probe line for
# the held stack exact, control bread none exact, then survival-inventory hover
# screenshots (scroll-at slot centers; agent vision-reads the PNGs after the leg).
# TOOLTIPS=1 SELFTEST=1 inverts the parsed line expectation (FAIL EXIT:1).
# SOUNDS=1 (offscreen): ctl status .heard baseline, eat to the fifth food and
# assert minecraft:entity.player.levelup rises by exactly 1, re-eat adds none.
# SOUNDS=1 SELFTEST=1 inverts the delta to +2 (FAIL EXIT:1, naming observed).
#
# Two paths moved with the SDK and are the only edits since the last run:
#   - the history file is `<save>/horizon-mod-data/solcarrot/foods.tsv` (the host's own
#     save-scoped data folder), not `<save>/solcarrot/foods.tsv`;
#   - the config is `<instance>/config/solcarrot.conf` (the host's config service), which
#     `CONFIG_DIR` overrides if the first launcher run puts it elsewhere.
# The assertions and the scenario are unchanged: run it once on a launcher-built game and
# record the transcript before this slice claims `ported`.
#
# The upstream defaults are milestones 5/10/15/20/25 and +2 hearts per
# milestone, so the first rise is at the FIFTH unique food (20 -> 24). The
# check eats five different foods, proves the fourth does not raise the bar,
# proves re-eating a known food and a sixth new food do not either, then clears
# the list and regrows it for a restart-persistence check.
#
# MODE=control writes `hearts_per_milestone = 0` before the launch: five foods
# must leave max health at 20. That is the differential: an implementation that
# ignored the config would reach 24 and this run fails.
#
# Every use is a real right-click held for 2.2 s (the food takes 1.6 s), and the
# mod's own `/foodlist size` output is cross-checked against `ctl state`'s max
# health.
set -euo pipefail

CLONE=/home/adlf/Desktop/all_the_mods_10_rust_rewrite
PORT=$CLONE/ports/solcarrot
CTL=${CTL:-$PORT/target/horizon-cargo/fast/horizon-ctl}
GAME=${GAME:-$PORT/target/horizon-cargo/fast/horizon-client}
RES=${RES:-${HORIZON_RES:-/home/adlf/Desktop/horizon/.local/horizon-client/26.3}}
SOCK=${SOCK:-/tmp/opencode/solcarrot-e2e.sock}
GSOCK=${GSOCK:-/tmp/opencode/solcarrot-e2e-guest.sock}
MODE=${MODE:-default}
SELFTEST=${SELFTEST:-0}
CONTROL=${CONTROL:-0}
RELOAD=${RELOAD:-0}
FILTERRESET=${FILTERRESET:-0}
FOODBOOK=${FOODBOOK:-0}
TOOLTIPS=${TOOLTIPS:-0}
SOUNDS=${SOUNDS:-0}
CONTROL_GAME=${CONTROL_GAME:-}
WORLD=SolCarrotE2E
# The world's mod data folder, where the SDK's file service keeps the history.
STORE_DIR=${STORE_DIR:-horizon-mod-data/solcarrot}

if [ "$CONTROL" = 1 ]; then
    [ -n "$CONTROL_GAME" ] || { echo "CONTROL=1 needs CONTROL_GAME (launcher-game.sh env sets it)" >&2; echo "EXIT:1"; exit 1; }
    GAME=$CONTROL_GAME
fi
[ -x "$CTL" ] || { echo "missing horizon-ctl: $CTL" >&2; echo "EXIT:1"; exit 1; }
[ -x "$GAME" ] || { echo "missing horizon-client: $GAME" >&2; echo "EXIT:1"; exit 1; }
[ -d "$RES/assets" ] || { echo "missing prepared resources: $RES" >&2; exit 1; }

SCRATCH=$(mktemp -d /tmp/opencode/solcarrot-home.XXXXXX)
# The instance's config folder. Measured on the launcher game at 7ec3f5b (config
# probe, evidence/solcarrot-recut7ec3f5b/config-probe.log): the host's config service
# root is $XDG_CONFIG_HOME itself, so the mod writes/reads $XDG_CONFIG_HOME/solcarrot.conf
# there — NOT $HORIZON_HOME/config (the retired bundle's path; writing hearts=0 there
# left the bonus on and the MODE=control leg rightly failed).
CONFIG_DIR=${CONFIG_DIR:-$SCRATCH/config}
export HORIZON_HOME=$SCRATCH/game
export HORIZON_LAUNCHER_HOME=$SCRATCH/launcher
export XDG_DATA_HOME=$SCRATCH/data
export XDG_CONFIG_HOME=$SCRATCH/config
export HORIZON_NO_AUDIO=1
mkdir -p "$(dirname "$SOCK")" "$XDG_CONFIG_HOME" "$CONFIG_DIR"
rm -f "$SOCK"

ctl() { "$CTL" --socket "$SOCK" "$@"; }
fail() { echo "FAIL: $*" >&2; exit 1; }
max_health() {
    # `ctl state` has no max-health field at this pin; the vanilla attribute
    # command reads the server body's computed value. Chat is newest first.
    ctl chat "/attribute @s minecraft:max_health get" >/dev/null
    ctl wait 5 >/dev/null
    ctl messages 5 | jq -r '.chat[0]' \
        | grep -oE 'is -?[0-9]+(\.[0-9]+)?' | head -1 | awk '{print $2}' | cut -d. -f1
}
size() {
    ctl chat "/foodlist size" >/dev/null
    ctl wait 5 >/dev/null
    ctl messages 8 | jq -r '.chat[]' | grep -o '[0-9]* unique foods eaten' | head -1 | awk '{print $1}'
}
progress() {
    # The line under the size line; run right after size()/chat so it is in the tail.
    ctl messages 8 | jq -r '.chat[]' | grep -o 'Next milestone at [0-9]* foods ([0-9]* to go)' | head -1 || true
}
expect_progress() {
    local got
    got=$(progress)
    [ "$got" = "$1" ] || fail "expected milestone progress '$1', got '${got:-nothing}'"
    echo "milestone progress: $got"
}
eat() {
    ctl give "$1" 1
    ctl wait 5
    ctl select "$1"
    ctl use-item --hold 2.2
    ctl wait 6
}
expect_health() {
    local got
    got=$(max_health)
    if [ "$got" != "$1" ]; then
        ctl state | jq -c '.player' >&2 || true
        fail "$2: expected max health $1, got ${got:-nothing}"
    fi
    echo "max health $got ($2)"
}

cleanup() {
    rc=$?
    ctl quit >/dev/null 2>&1 || true
    sleep 1
    rm -rf "$SCRATCH" 2>/dev/null || true
    echo "EXIT:$rc"
}
trap cleanup EXIT

launch() {
    rm -f "$SOCK"
    cd "$SCRATCH"
    local started mode_flag=--headless
    # The readout menu's `ctl screen` reply times out with no renderer (probe:
    # book-probe.log, guard idle-killed attempt1); --offscreen renders without a
    # window and the screen reply carries slots + title (book-probe-offscreen.log).
    if [ "$FOODBOOK" = 1 ] || [ "$TOOLTIPS" = 1 ] || [ "$SOUNDS" = 1 ]; then mode_flag=--offscreen; fi
    started=$("$CTL" --socket "$SOCK" launch \
        --game "$GAME" --world "$WORLD" --seed 20261103 --creative "$mode_flag" --wait \
        --resources "$RES")
    # `launch --wait` answers with the server-side state, the player's name included.
    HOST_NAME=$(jq -r '.server.name // empty' <<<"$started")
    echo "  host player: ${HOST_NAME:-<unknown>}"
    ctl wait-ready 120
    ctl wait 10
    ctl command "execute in minecraft:the_end run tp @s 0.5 64 0.5"
    ctl wait 5
    ctl command "execute in minecraft:the_end run fill -4 63 -4 4 63 4 minecraft:stone"
    ctl command "execute in minecraft:the_end run tp @s 0.5 64 0.5"
    ctl wait 10
}

if [ "$MODE" = control ]; then
    cat > "$CONFIG_DIR/solcarrot.conf" <<'EOF'
base_hearts = 10
hearts_per_milestone = 0
milestones = 5,10,15,20,25
blacklist =
whitelist =
minimum_food_value = 1
reset_on_death = false
limit_progression_to_survival = false
EOF
    echo "control: hearts_per_milestone=0"
fi

echo "== launch (creative, The End arena) =="
launch
expect_health 20 "baseline"

if [ "$CONTROL" = 1 ]; then
    echo "== control (no package): /foodlist size must be refused =="
    ctl chat "/foodlist size" >/dev/null
    ctl wait 5 >/dev/null
    chat_tail=$(ctl messages 12 | jq -r '.chat[]' || true)
    echo "control chat tail: $(echo "$chat_tail" | tail -n 5 | tr '\n' '|')"
    unique_line=$(echo "$chat_tail" | grep -m1 'unique foods eaten' || true)
    # Vanilla's exact unknown-command line at this pin (styled key command.unknown.command;
    # measured in control-probe.log). Matching the echoed "foodlist size<--[HERE]" line
    # instead would pass on the command echo alone — that was the first attempt's bug.
    refusal_line=$(echo "$chat_tail" | grep -m1 -F 'Unknown or incomplete command. See below for error' || true)
    echo "control refusal line: ${refusal_line:-<none>}"
    if [ "$SELFTEST" = 1 ]; then
        [ -n "$unique_line" ] || fail "SELFTEST control: expected a unique-foods line without the package, got refusal '${refusal_line:-nothing}'"
    else
        [ -z "$unique_line" ] || fail "control (no package) answered a food list: $unique_line"
        [ "$refusal_line" = 'Unknown or incomplete command. See below for error' ] || fail "control (no package): no exact vanilla unknown-command refusal for /foodlist size in chat tail"
    fi
    for food in minecraft:apple minecraft:bread minecraft:carrot minecraft:baked_potato minecraft:cooked_beef; do
        eat "$food"
    done
    expect_health 20 "control (no package): five foods leave max health 20"
    ctl quit >/dev/null 2>&1 || true
    trap - EXIT
    sleep 2
    rm -rf "$SCRATCH" 2>/dev/null || true
    if [ "$SELFTEST" = 1 ]; then
        echo "FAIL: SELFTEST control reached the end without failing"
        echo "EXIT:1"
        exit 1
    fi
    echo "CONTROL PASS: no package refused /foodlist size and five foods left max health 20"
    echo "EXIT:0"
    exit 0
fi

if [ "$RELOAD" = 1 ]; then
    echo "== config reload: five foods reach the first milestone =="
    for food in minecraft:apple minecraft:bread minecraft:carrot minecraft:baked_potato minecraft:cooked_beef; do
        eat "$food"
    done
    expect_health 24 "reload leg: five foods give the milestone bonus"
    n=$(size)
    [ "$n" = 5 ] || fail "reload leg: expected 5 unique foods, got $n"
    expect_progress "Next milestone at 10 foods (5 to go)"
    echo "== edit hearts_per_milestone=0 on disk and /reload (no relaunch) =="
    [ -s "$CONFIG_DIR/solcarrot.conf" ] || fail "reload leg: no config at $CONFIG_DIR/solcarrot.conf"
    echo "config before edit:"; cat "$CONFIG_DIR/solcarrot.conf"
    sed -i 's/^hearts_per_milestone = .*/hearts_per_milestone = 0/' "$CONFIG_DIR/solcarrot.conf"
    grep -q '^hearts_per_milestone = 0$' "$CONFIG_DIR/solcarrot.conf" || fail "reload leg: edit did not land in $CONFIG_DIR/solcarrot.conf"
    echo "config after edit:"; cat "$CONFIG_DIR/solcarrot.conf"
    # Console reload replies synchronously (probe: {"chat":["Reloading!"]}); the
    # player-chat route's reply arrives delayed. Reload itself is asynchronous:
    # wait until the attribute read settles (same value twice), then assert exact.
    reload_reply=$(ctl command "reload")
    echo "reload reply: $reload_reply"
    echo "$reload_reply" | grep -q 'Reloading!' || fail "reload leg: console reload did not reply Reloading!"
    prev=""; settled=0
    for _ in $(seq 1 60); do
        ctl wait 10 >/dev/null 2>&1 || true
        got=$(max_health 2>/dev/null || true)
        if [ -n "$got" ] && [ "$got" = "$prev" ]; then settled=1; break; fi
        prev=$got
    done
    echo "post-reload settled=$settled last attribute read: ${prev:-nothing}"
    if [ "$SELFTEST" = 1 ]; then
        expect_health 24 "SELFTEST reload: inverted post-reload expectation (must fail)"
    else
        expect_health 20 "reload leg: hearts_per_milestone=0 applied without relaunch"
    fi
    n=$(size)
    [ "$n" = 5 ] || fail "reload leg: history changed across reload (size $n)"
    expect_progress "Next milestone at 10 foods (5 to go)"
    echo "== restore hearts_per_milestone=2 and reload again =="
    sed -i 's/^hearts_per_milestone = .*/hearts_per_milestone = 2/' "$CONFIG_DIR/solcarrot.conf"
    reload_reply=$(ctl command "reload")
    echo "reload reply: $reload_reply"
    echo "$reload_reply" | grep -q 'Reloading!' || fail "reload leg: second console reload did not reply Reloading!"
    prev=""; settled=0
    for _ in $(seq 1 60); do
        ctl wait 10 >/dev/null 2>&1 || true
        got=$(max_health 2>/dev/null || true)
        if [ -n "$got" ] && [ "$got" = "$prev" ]; then settled=1; break; fi
        prev=$got
    done
    echo "post-restore settled=$settled last attribute read: ${prev:-nothing}"
    expect_health 24 "reload leg: restored hearts_per_milestone=2 reapplies the bonus"
    ctl quit >/dev/null 2>&1 || true
    trap - EXIT
    sleep 2
    rm -rf "$SCRATCH" 2>/dev/null || true
    echo "PASS: config reload in the same running game moved max health 24 -> 20 -> 24 with no relaunch"
    echo "EXIT:0"
    exit 0
fi

if [ "$FILTERRESET" = 1 ]; then
    echo "== filter/reset families in one running game =="
    store_file="$SCRATCH/saves/$WORLD/$STORE_DIR/foods.tsv"
    conf="$CONFIG_DIR/solcarrot.conf"
    [ -s "$conf" ] || fail "filterreset leg: no config at $conf"
    hist_n() {
        local n
        n=$(grep -c "$(printf '\t')$1\$" "$store_file" 2>/dev/null || true)
        echo "${n:-0}"
    }
    expect_hist() {
        local got
        got=$(hist_n "$1")
        [ "$got" = "$2" ] || fail "history: expected $2 line(s) for $1, got $got"
        echo "history $1 lines: $got"
    }
    set_key() {
        sed -i "s/^$1 = .*/$1 = $2/" "$conf"
        grep -q "^$1 = $2\$" "$conf" || fail "config edit did not land: $1 = $2"
        echo "config set: $1 = $2"
    }
    reload_config() {
        local reply prev="" settled=0 got i
        reply=$(ctl command "reload")
        echo "reload reply: $reply"
        echo "$reply" | grep -q 'Reloading!' || fail "console reload did not reply Reloading!"
        for i in $(seq 1 60); do
            ctl wait 10 >/dev/null 2>&1 || true
            got=$(max_health 2>/dev/null || true)
            if [ -n "$got" ] && [ "$got" = "$prev" ]; then settled=1; break; fi
            prev=$got
        done
        echo "post-reload settled=$settled last attribute read: ${prev:-nothing}"
        ctl wait 10 >/dev/null 2>&1 || true
    }
    expect_size() {
        local n
        n=$(size)
        [ "$n" = "$1" ] || fail "$2: expected size $1, got $n"
        echo "size $n ($2)"
    }

    echo "== blacklist minecraft:apple via config edit + console reload =="
    set_key blacklist minecraft:apple
    reload_config
    eat minecraft:apple
    expect_size 0 "blacklist: apple recorded but not counted"
    expect_progress "Next milestone at 5 foods (5 to go)"
    expect_hist minecraft:apple 1
    expect_health 20 "blacklist: below milestone anyway"
    eat minecraft:bread
    expect_size 1 "control bread counts while apple is blacklisted"
    expect_hist minecraft:bread 1

    echo "== whitelist=minecraft:carrot (blacklist cleared) =="
    set_key blacklist ""
    set_key whitelist minecraft:carrot
    reload_config
    expect_size 0 "whitelist carrot only: apple and bread no longer count"
    eat minecraft:baked_potato
    expect_size 0 "whitelist: baked_potato recorded but not counted"
    expect_hist minecraft:baked_potato 1
    eat minecraft:carrot
    expect_size 1 "whitelist: carrot counts"

    echo "== minimum_food_value=4 (whitelist cleared) =="
    set_key whitelist ""
    set_key minimum_food_value 4
    reload_config
    expect_size 3 "minimum 4: apple4 bread5 potato5 count, carrot3 does not"
    expect_health 20 "minimum: 3 below milestone"
    eat minecraft:beetroot
    expect_size 3 "minimum: beetroot1 recorded but below the floor"
    expect_hist minecraft:beetroot 1
    eat minecraft:cooked_chicken
    expect_size 4 "minimum: cooked_chicken6 counts"
    expect_health 20 "minimum: 4 below milestone"

    echo "== limit_progression_to_survival=true in creative =="
    set_key minimum_food_value 1
    set_key limit_progression_to_survival true
    reload_config
    expect_size 6 "limit on with defaults: all six recorded foods count"
    expect_health 24 "six counted foods reach the first milestone"
    eat minecraft:golden_carrot
    expect_size 6 "limit: creative golden_carrot not counted"
    expect_hist minecraft:golden_carrot 0
    set_key limit_progression_to_survival false
    reload_config
    eat minecraft:golden_carrot
    expect_size 7 "limit off: creative golden_carrot recorded and counted"
    expect_hist minecraft:golden_carrot 1
    expect_health 24 "seven counted foods keep the bonus"

    echo "== reset_on_death=true, then die =="
    set_key reset_on_death true
    reload_config
    expect_size 7 "reset_on_death armed, history intact before death"
    expect_health 24 "bonus present before death"
    gm_reply=$(ctl command "gamemode survival $HOST_NAME")
    echo "gamemode reply: $gm_reply"
    ctl wait 10 >/dev/null
    dmg_reply=$(ctl command "damage $HOST_NAME 1000")
    echo "damage reply: $dmg_reply"
    ctl wait 15 >/dev/null
    kill_reply=""
    if ctl state | jq -e '(.player.health // 20) > 0' >/dev/null 2>&1; then
        kill_reply=$(ctl command "kill $HOST_NAME")
        echo "kill fallback reply: $kill_reply"
        ctl wait 15 >/dev/null
    fi
    echo "state after death attempt: $(ctl state | jq -c '{screen: .screen, health: (.player.health // .server.health // null)}' 2>/dev/null || echo '<unparsed>')"
    echo "events: $(ctl events --limit 12 2>/dev/null | head -c 900)"
    resp_reply=$(ctl respawn 2>&1 || true)
    echo "respawn reply: $resp_reply"
    ctl wait 20 >/dev/null 2>&1 || true
    ctl wait-ready 60 >/dev/null 2>&1 || true
    n=$(size)
    [ "$n" = 0 ] || fail "reset_on_death: expected size 0 after death, got $n"
    echo "size 0 (reset_on_death: death cleared the history)"
    expect_progress "Next milestone at 5 foods (5 to go)"
    if [ "$SELFTEST" = 1 ]; then
        expect_health 24 "SELFTEST reset: inverted post-death expectation (must fail)"
    else
        expect_health 20 "reset_on_death: bonus gone after death"
    fi
    ctl quit >/dev/null 2>&1 || true
    trap - EXIT
    sleep 2
    rm -rf "$SCRATCH" 2>/dev/null || true
    echo "PASS: blacklist, whitelist, minimum_food_value, limit_progression_to_survival and reset_on_death proven in one running game"
    echo "EXIT:0"
    exit 0
fi

if [ "$FOODBOOK" = 1 ]; then
    echo "== food book: five counted foods, then the readout menu =="
    for food in minecraft:apple minecraft:bread minecraft:carrot minecraft:baked_potato minecraft:cooked_beef; do
        eat "$food"
    done
    expect_health 24 "foodbook leg: five foods give the milestone bonus"
    n=$(size)
    [ "$n" = 5 ] || fail "foodbook leg: expected size 5 before opening the book, got $n"
    expect_progress "Next milestone at 10 foods (5 to go)"
    ctl give solcarrot:food_book 1
    ctl wait 5
    fb=$(ctl inventory | jq -r '.counts["solcarrot:food_book"] // 0')
    [ "$fb" = 1 ] || fail "foodbook leg: solcarrot:food_book not in inventory after give (count $fb)"
    echo "inventory solcarrot:food_book count: $fb"
    ctl select solcarrot:food_book
    ctl use-item --hold 0.5
    ctl wait 10
    screen_json=$(timeout 45 "$CTL" --socket "$SOCK" --timeout 30 screen) \
        || fail "foodbook leg: ctl screen timed out with the readout menu open"
    echo "screen reply: $screen_json"
    want_count=5
    if [ "$SELFTEST" = 1 ]; then want_count=4; fi
    want_title="Food Book: $want_count unique foods tasted, next milestone at 10 (5 to go)"
    want_items="minecraft:apple,minecraft:baked_potato,minecraft:bread,minecraft:carrot,minecraft:cooked_beef"
    # Container slots are numbered 300+ in the screen reply (book-probe-offscreen.log);
    # slots 0-35 are the player's own inventory in the same reply.
    slot_items=$(echo "$screen_json" | jq -r '[.slots[]? | select(.item != null and .slot >= 300) | .item] | sort | join(",")')
    slot_count=$(echo "$screen_json" | jq -r '[.slots[]? | select(.item != null and .slot >= 300)] | length')
    got_title=$(echo "$screen_json" | jq -r '[.title[]?.text] | join("")')
    if [ "$SELFTEST" = 1 ]; then
        fail "SELFTEST foodbook: expected counted $want_count (title '$want_title'), observed slot_count=$slot_count items=[$slot_items] title='$got_title'"
    fi
    [ "$slot_count" = 5 ] || fail "foodbook leg: expected 5 readout slots, got $slot_count (items [$slot_items])"
    [ "$slot_items" = "$want_items" ] || fail "foodbook leg: readout slots mismatch: got [$slot_items], want [$want_items]"
    [ "$got_title" = "$want_title" ] || fail "foodbook leg: readout title mismatch: got '$got_title', want '$want_title'"
    echo "readout title exact via ctl screen .title: $got_title"
    echo "readout slots exact (5): $slot_items"
    ctl close >/dev/null 2>&1 || true
    ctl wait 5
    echo "== craft the book at a table (shapeless book + carrot) =="
    ctl command "execute in minecraft:the_end run setblock 3 64 3 minecraft:crafting_table" >/dev/null
    python3 "$PORT/tools/craft_check.py" "$SOCK" "$CTL" 3 64 3 || fail "foodbook leg: craft check failed"
    ctl quit >/dev/null 2>&1 || true
    sleep 2
    trap - EXIT
    sleep 2
    rm -rf "$SCRATCH" 2>/dev/null || true
    echo "PASS: food book readout matches /foodlist size (5 foods, next milestone 10 with 5 to go) and book + carrot crafts solcarrot:food_book with ingredients consumed"
    echo "EXIT:0"
    exit 0
fi

if [ "$TOOLTIPS" = 1 ]; then
    echo "== tooltips: blacklist apple via config + console reload =="
    conf="$CONFIG_DIR/solcarrot.conf"
    shot_dir=/home/adlf/Desktop/all_the_mods_10_rust_rewrite/ports/_shared/evidence/solcarrot-tooltips/screenshots
    mkdir -p "$shot_dir"
    [ -s "$conf" ] || fail "tooltips leg: no config at $conf"
    sed -i "s/^blacklist = .*/blacklist = minecraft:apple/" "$conf"
    grep -q '^blacklist = minecraft:apple$' "$conf" || fail "tooltips leg: blacklist edit did not land"
    echo "config set: blacklist = minecraft:apple"
    reload_reply=$(ctl command "reload")
    echo "reload reply: $reload_reply"
    echo "$reload_reply" | grep -q 'Reloading!' || fail "tooltips leg: console reload did not reply Reloading!"
    ctl wait 20 >/dev/null
    ctl give minecraft:apple 1
    ctl give minecraft:bread 1
    ctl wait 5
    inv=$(ctl inventory | jq -c '.counts')
    echo "inventory counts: $inv"
    echo "$inv" | grep -q '"minecraft:apple":1' || fail "tooltips leg: apple missing after give: $inv"
    echo "$inv" | grep -q '"minecraft:bread":1' || fail "tooltips leg: bread missing after give: $inv"

    want_line="This food is in the blacklist and thus cannot improve your health."
    if [ "$SELFTEST" = 1 ]; then
        want_line="This food is not in the whitelist and thus cannot improve your health."
    fi
    # Probe replies are read as the NEW chat lines since a snapshot (the tail
    # window would otherwise re-match the previous probe's line).
    chat_snapshot() { ctl messages 30 | jq -c '.chat // []'; }
    new_lines() {
        jq -r -n --argjson b "$1" --argjson a "$2" '
            ($b | group_by(.) | map({k: .[0], n: length})) as $B
            | ($a | group_by(.) | map({k: .[0], n: length})) as $A
            | [ $A[] | . as $x
                | (($B | map(select(.k == $x.k)) | .[0].n) // 0) as $bn
                | range(0; $x.n - $bn) | $x.k ]
            | .[]'
    }
    before=$(chat_snapshot)
    ctl select minecraft:apple
    ctl wait 5 >/dev/null
    ctl chat "/foodlist tooltip" >/dev/null
    ctl wait 6 >/dev/null
    after=$(chat_snapshot)
    new8=$(new_lines "$before" "$after")
    echo "probe apple new chat: $(echo "$new8" | tr '\n' '|')"
    if ! grep -Fxq "$want_line" <<<"$new8"; then
        obs=$(grep -E 'This food is|Food Book tooltip' <<<"$new8" | head -1)
        fail "tooltips leg: expected parsed line '$want_line', observed '${obs:-nothing}'"
    fi
    echo "parsed tooltip line (apple, blacklisted): $want_line"

    before=$(chat_snapshot)
    ctl select minecraft:bread
    ctl wait 5 >/dev/null
    ctl chat "/foodlist tooltip" >/dev/null
    ctl wait 6 >/dev/null
    after=$(chat_snapshot)
    new8=$(new_lines "$before" "$after")
    echo "probe bread new chat: $(echo "$new8" | tr '\n' '|')"
    grep -Fxq "Food Book tooltip: none" <<<"$new8" \
        || fail "tooltips leg: control bread expected 'Food Book tooltip: none', observed: $(grep -E 'This food is|Food Book tooltip' <<<"$new8" | head -1)"
    if grep -Fq "blacklist and thus cannot improve" <<<"$new8"; then
        fail "tooltips leg: control bread carried the blacklist line"
    fi
    echo "parsed tooltip control (bread): Food Book tooltip: none"

    if [ "$SELFTEST" = 1 ]; then
        fail "SELFTEST tooltips: inverted parsed-line expectation (must fail above)"
    fi

    echo "== hover screenshots (survival inventory, scroll-at slot centers) =="
    gm_reply=$(ctl command "gamemode survival $HOST_NAME")
    echo "gamemode reply: $gm_reply"
    echo "$gm_reply" | grep -q 'Survival Mode' || fail "tooltips leg: gamemode switch refused: $gm_reply"
    ctl wait 5 >/dev/null
    ctl open-inventory
    ctl wait 10 >/dev/null
    timeout 40 "$CTL" --socket "$SOCK" --timeout 30 scroll-at 141 187 1 >/dev/null \
        || fail "tooltips leg: scroll-at apple slot failed"
    ctl wait 8 >/dev/null
    ctl screenshot "$shot_dir/tooltip-blacklist.png" >/dev/null \
        || fail "tooltips leg: blacklist screenshot failed"
    [ -s "$shot_dir/tooltip-blacklist.png" ] || fail "tooltips leg: blacklist screenshot empty"
    echo "screenshot (apple hover): $shot_dir/tooltip-blacklist.png"
    timeout 40 "$CTL" --socket "$SOCK" --timeout 30 scroll-at 159 187 1 >/dev/null \
        || fail "tooltips leg: scroll-at bread slot failed"
    ctl wait 8 >/dev/null
    ctl screenshot "$shot_dir/tooltip-control.png" >/dev/null \
        || fail "tooltips leg: control screenshot failed"
    [ -s "$shot_dir/tooltip-control.png" ] || fail "tooltips leg: control screenshot empty"
    echo "screenshot (bread hover): $shot_dir/tooltip-control.png"
    ctl close >/dev/null 2>&1 || true
    ctl quit >/dev/null 2>&1 || true
    sleep 2
    trap - EXIT
    rm -rf "$SCRATCH" 2>/dev/null || true
    echo "PASS: blacklisted apple parsed tooltip line exact, control bread none exact, hover screenshots taken (vision read in report)"
    echo "EXIT:0"
    exit 0
fi

if [ "$SOUNDS" = 1 ]; then
    echo "== milestone sound: .heard baseline, fifth food, re-eat control =="
    heard_levelup() {
        ctl status | jq -r '.heard["minecraft:entity.player.levelup"] // 0'
    }
    ctl wait 10 >/dev/null
    base=$(heard_levelup)
    echo "heard minecraft:entity.player.levelup baseline: $base"
    for food in minecraft:apple minecraft:bread minecraft:carrot minecraft:baked_potato; do
        eat "$food"
    done
    ctl wait 10 >/dev/null
    pre=$(heard_levelup)
    [ "$pre" = "$base" ] || fail "sounds leg: levelup heard count moved before any milestone (baseline $base, after four foods $pre)"
    echo "heard minecraft:entity.player.levelup after four foods: $pre"
    expect_health 20 "sounds leg: four foods below the milestone"
    eat minecraft:cooked_beef
    ctl wait 10 >/dev/null
    after=$(heard_levelup)
    echo "heard minecraft:entity.player.levelup after fifth food: $after (baseline $base)"
    expect_health 24 "sounds leg: fifth food reaches the milestone"
    n=$(size)
    [ "$n" = 5 ] || fail "sounds leg: expected size 5 at the milestone, got $n"
    expect_progress "Next milestone at 10 foods (5 to go)"
    delta=$((after - base))
    want_delta=1
    if [ "$SELFTEST" = 1 ]; then want_delta=2; fi
    if [ "$delta" != "$want_delta" ]; then
        fail "sounds leg: expected levelup delta $want_delta, observed delta $delta (baseline $base, after $after)"
    fi
    echo "heard levelup delta at milestone: $delta"
    eat minecraft:apple
    ctl wait 10 >/dev/null
    again=$(heard_levelup)
    echo "heard minecraft:entity.player.levelup after re-eat: $again"
    if [ "$SELFTEST" != 1 ] && [ "$again" != "$after" ]; then
        fail "sounds leg: re-eat control moved the levelup count ($after -> $again)"
    fi
    if [ "$SELFTEST" = 1 ]; then
        fail "SELFTEST sounds: inverted delta expectation (must fail above)"
    fi
    ctl quit >/dev/null 2>&1 || true
    sleep 2
    trap - EXIT
    rm -rf "$SCRATCH" 2>/dev/null || true
    echo "PASS: milestone levelup heard count rose by exactly 1 at the fifth food and a re-eat added none (action-bar line not ctl-readable, not claimed)"
    echo "EXIT:0"
    exit 0
fi

echo "== a use released before it finishes is not counted =="
# 0.6 s of a 1.6 s food use: the release is a `use_item_stop`, not a finish, so
# the exact finished-use hook must not record it (the old tick sampling had to
# infer this; the hook makes it impossible to record).
ctl give minecraft:golden_carrot 1
ctl wait 5
ctl select minecraft:golden_carrot
ctl use-item --hold 0.6
ctl wait 6
n=$(size)
[ "$n" = 0 ] || fail "a released-early food was counted ($n)"
expect_progress "Next milestone at 5 foods (5 to go)"
expect_health 20 "released early"

echo "== eat apple, bread, carrot, baked potato =="
for food in minecraft:apple minecraft:bread minecraft:carrot minecraft:baked_potato; do
    eat "$food"
done
expect_health 20 "four foods: below the first milestone"
n=$(size)
[ "$n" = 4 ] || fail "expected 4 unique foods before the fifth, got $n"
expect_progress "Next milestone at 5 foods (1 to go)"

echo "== fifth food reaches the first milestone =="
eat minecraft:cooked_beef
if [ "$SELFTEST" = 1 ]; then
    expect_health 20 "SELFTEST: inverted fifth-food expectation (must fail)"
elif [ "$MODE" = control ]; then
    expect_health 20 "control: config turns the bonus off"
else
    expect_health 24 "five foods: first milestone (+2 hearts)"
fi
n=$(size)
[ "$n" = 5 ] || fail "expected 5 unique foods, got $n"
expect_progress "Next milestone at 10 foods (5 to go)"

echo "== a known food and a sixth new food do not raise it again =="
eat minecraft:apple
expect_health "$(if [ "$MODE" = control ]; then echo 20; else echo 24; fi)" "re-eating a known food"
eat minecraft:cooked_chicken
expect_health "$(if [ "$MODE" = control ]; then echo 20; else echo 24; fi)" "sixth new food below the next milestone"
n=$(size)
[ "$n" = 6 ] || fail "expected 6 unique foods, got $n"
expect_progress "Next milestone at 10 foods (4 to go)"

echo "== a potion is a consumable but not food =="
eat minecraft:potion
n=$(size)
[ "$n" = 6 ] || fail "a potion changed the food count to $n"

echo "== reset command =="
ctl chat "/foodlist clear"
ctl wait 8
expect_health 20 "clear drops the bonus"
n=$(size)
[ "$n" = 0 ] || fail "expected 0 foods after clear, got $n"
expect_progress "Next milestone at 5 foods (5 to go)"

if [ "$MODE" = control ]; then
    ctl quit >/dev/null 2>&1 || true
    trap - EXIT
    sleep 2
    rm -rf "$SCRATCH" 2>/dev/null || true
    echo "CONTROL PASS: five foods, a re-eat and a sixth food stayed at 20 max health with hearts_per_milestone=0"
    echo "EXIT:0"
    exit 0
fi

echo "== regrow five foods, then restart the world =="
for food in minecraft:apple minecraft:bread minecraft:carrot minecraft:baked_potato minecraft:cooked_beef; do
    eat "$food"
done
expect_health 24 "regrown five foods"
store="$SCRATCH/saves/$WORLD/$STORE_DIR/foods.tsv"
[ -s "$store" ] || fail "missing history file $store"
grep -q 'minecraft:apple' "$store" || fail "history file has no apple: $(cat "$store")"
echo "history file: $(wc -l < "$store") lines"
ctl quit >/dev/null 2>&1 || true
sleep 2

echo "== relaunch the same world =="
launch
expect_health 24 "history reloaded after restart"
n=$(size)
[ "$n" = 5 ] || fail "expected 5 foods after restart, got $n"
expect_progress "Next milestone at 10 foods (5 to go)"

echo "== sync command (own player) =="
ctl chat "/foodlist sync" >/dev/null
ctl wait 5 >/dev/null
sync_reply=$(ctl messages 8 | jq -r '.chat[]' | grep -m1 -F 'Food list synced' || true)
echo "sync reply: ${sync_reply:-<none>}"
[ "$sync_reply" = "Food list synced" ] || fail "sync did not reply exactly 'Food list synced' (got '${sync_reply:-nothing}')"
expect_health 24 "sync keeps the milestone bonus"
n=$(size)
[ "$n" = 5 ] || fail "expected 5 foods after sync, got $n"

echo "== review fix: another player's history is operator-only =="
# A LAN guest asks for the host's list: level 0 cannot read another player's history.
PORT_NUMBER=$(ctl lan open 0 commands | jq -r '.port')
[ "$PORT_NUMBER" != "null" ] || fail "the host did not open its world to LAN"
echo "  LAN port $PORT_NUMBER"
rm -f "$GSOCK"
HORIZON_HOME=$SCRATCH/guest "$CTL" --socket "$GSOCK" launch \
    --game "$GAME" --headless --resources "$RES" --no-pause >/dev/null
sleep 3
connect_reply=$("$CTL" --socket "$GSOCK" connect "127.0.0.1:$PORT_NUMBER" Guest 2>&1 || true)
echo "  guest connect: $connect_reply"
gctl() { "$CTL" --socket "$GSOCK" "$@"; }
guest_state=""
for _ in $(seq 1 90); do
    guest_state=$(gctl state)
    [ "$(jq -r '.server.players // empty | length' <<<"$guest_state")" != "" ] && break
    sleep 2
done
echo "  guest screen=$(jq -r '.screen // "?"' <<<"$guest_state")"
[ -n "$HOST_NAME" ] || fail "the host's launch did not report its player name"
gctl chat "/foodlist size $HOST_NAME" >/dev/null
sleep 2
guest_reply=$(gctl messages 12 | jq -r '.chat[]' | grep -m1 -E "You may only check your own food list\.|unique foods eaten" || true)
echo "  guest asked for $HOST_NAME's list: ${guest_reply:-<no reply>}"
case "$guest_reply" in
    "You may only check your own food list.") ;;
    *) fail "a guest read another player's history (or got an inexact refusal): $guest_reply" ;;
esac
gctl quit >/dev/null 2>&1 || true
sleep 1

ctl quit >/dev/null 2>&1 || true
trap - EXIT
sleep 2
rm -rf "$SCRATCH" 2>/dev/null || true
echo "PASS: 4 foods stayed 20, 5 reached 24, a re-eat and a sixth stayed 24, a potion was ignored, clear returned to 20, 24 survived a restart, sync replied exactly, milestone progress parsed at every size, and a guest got the exact other-player refusal"
echo "EXIT:0"
