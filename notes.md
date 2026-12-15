# Spice of Life: Carrot Edition — port notes

> **Format (2026-11-18): the port is now a flat SDK `.hmod`.** Horizon retired `.hnmod` in the
> mod-API merge (#16941, launcher ≥ 0.2.70); the bundle this file described below (PR #809,
> closed) was migrated to `horizon-mod.toml` + `Cargo.toml` + `src/lib.rs`
> (`impl mod_api::Hooks`) at Horizon **`0b14f8acfd97fa2c750e42795249dcc981178ca4`** /
> horizon-mixins **`e59da9094f0c2fdda6c627fe9eff22dec6a906f0`**, mod API `0.2`. Read
> **`## Migration to the SDK format`** at the end of this file first: it is the current state.
> **Recut 2026-12-14:** the package is now 0.2.2 at Horizon `7ec3f5b46c2cd06bff377e8080bffef3e7edff19`
> (see `## Recut to 7ec3f5b` at the end); the 0b14f8a pin below is the frozen history it crossed.
> Everything above it is the history of the retired bundle (pins `c9d474d`/`83ad384f`/`1d63e0a5`,
> `.hnmod`, `mixins/`, the staging ladder) and is kept as the record, not as instructions —
> `tools/horizon.py`, `compatibility.json`, `mixins/<id>/` and the `.hnmod` no longer exist here.

Ported from **Spice of Life: Carrot Edition 1.21.1-1.16.6**
(`Cazsius/Spice-of-Life-Carrot-Edition`, **LGPL-2.1**) for Minecraft Java 1.21.1
NeoForge. Upstream read at commit `412fa94a07d93f09378fc0e3393de38eb0099824`
(branch `1.21`); full area list and pin evidence in
[`../_shared/upstream/solcarrot/FINDINGS.md`](../_shared/upstream/solcarrot/FINDINGS.md).

Status: **implemented and verified in-game** — 17 runtime tests, staged
`stage → check → test → build`, and the e2e scenarios below. Local-only until
the maintainer approves publication (LGPL-2.1, ARCHITECTURE.md §8).

**Class + tier** (from `ports/ledger.csv`, per `horizon/docs/modpacks.md`):
**content / logic**. The approach is therefore the **logic shape**: a pure
tracking core in `runtime.rs`, `use`/tick/lifecycle hooks in the glue next to it, and
commands. The mod's "carried content" is the food history, not assets: the jar holds no
blocks, items, recipes or tags this slice needs, so the SDK package ships **no `assets/` or
`data/`** either (the retired `.hmod` did not exist for the same reason).

## Behaviour (slice 1)

- **History**: one per player, a set of food **item ids**. A food is recorded
  when it finishes being eaten; re-eating it adds nothing. Filtered foods
  (below the nutrition floor, blacklisted, or outside a non-empty whitelist)
  are still remembered but do not count, exactly as upstream's
  `FoodList.addFood` does.
- **Milestones**: `milestones` (default `5,10,15,20,25`) count unique counted
  foods. Each reached milestone grants `2 * hearts_per_milestone` health points
  on top of vanilla's 20; `base_hearts` other than 10 adds
  `2 * (base_hearts - 10)` to the same modifier. At the default settings:
  5 foods → 24 max health, 10 → 28, 25 → 40.
- **Health update**: the modifier id is `solcarrot:health_gained` and current
  health is scaled by `new_max / old_max`, as upstream. It is reapplied on the
  player's next tick after a respawn or dimension change.
- **Feed back**: the first food of a run and every new milestone stay silent in
  chat except for one action-bar line on a milestone. (Upstream's sounds,
  particles, book and tooltip are not in this slice.)
- **Reset**: `/foodlist clear [target]` (level 2) clears the history and drops
  the bonus; `reset_on_death = true` clears it on death.
- **Status**: `/foodlist size [target]` reports the counted total and the next
  milestone; `/foodlist sync [target]` re-applies the bonus.
- **Creative**: `limit_progression_to_survival = true` skips tracking when the
  eater is in creative (default false, as upstream).

## Config (`config/solcarrot.conf`)

A missing file is written with these defaults:

```
base_hearts = 10
hearts_per_milestone = 2
milestones = 5,10,15,20,25
blacklist =
whitelist =
minimum_food_value = 1
reset_on_death = false
limit_progression_to_survival = false
```

`*` is the only wildcard in the filter lists. An empty `milestones` list means
no bonus (upstream would panic; recorded deviation).

## Persistence

`<world>/solcarrot/foods.tsv`, one line per `(uuid, food id)`:

```
# solcarrot v1
0123456789abcdef0123456789abcdef	minecraft:apple
```

Loaded at `WorldOpenReady`, saved immediately after every new food, on
`server_stopping` and on the final world close (write to `.tmp`, then rename).
The format is the port's own: `83ad384f` now offers `native_attachments`, but
an attachment is online-only (`Holder::Player(uuid)` covers the acting player
and online guests; an offline player is `MissingHolder`), while the world file
keeps `/foodlist size|clear <offline>` working. The attachment was therefore
**not** adopted in the re-pin slice; moving to one is its own job (see the
audit §3.2).

## Hooks

| Hook | Helper | What it does |
|---|---|---|
| `server_about_to_start` (v1, API 44) | `about.rs` | Read/create `config/solcarrot.conf`. |
| `world_lifecycle` (v1, API 44) | `world.rs` | Load at open, save/flush on close. |
| `living_entity_use_item_finish` (v1, API 90) | `finished.rs` | Record a food exactly once when its use completes. |
| `player_tick` (v1, API 31) | `player.rs` | Apply the max-health modifier (respawn, dimension change). |
| `player_died` (v1, API 21) | `dying.rs` | Clear the history when `reset_on_death` is on. |
| `server_stopping` (v1, API 44) | `stopping.rs` | Flush the history file. |
| `register_commands` (v1, API 8) | `register.rs` | Declare `/foodlist size|sync|clear [target]`. |
| `perform_command` (v1, API 8) | `perform.rs` | Run them. |

### Food completion at the re-pin

Slice 1 ran at `c9d474d`, where the finished-use hook existed in the source but
was **not catalogued** in `native-hooks.json`, so a plan could not bind it; the
port sampled `Game::using`/`use_duration` in `player_tick` and inferred
"finished" from "the last tick ran and the use is gone".

At `83ad384f` `living_entity_use_item_finish` is a catalogued v1 hook
(`native_hooks.rs:6597`, `contract: listen`) that fires once, server-side, for
every player when a use ran its time. `on_use_item_finish` records the food
there: the item is `stack.item`, the eater is `native_acting_player().uuid`,
and `info.food` filters out potions, spyglasses and mods' items. The sampling
state (`UseSample`, `use_sample`, the `using`/`use_duration` reads) is gone.

Consequences: a released-early use never fires the hook and is not counted
(proved in the e2e with `use-item --hold 0.6` on a 1.6 s food), a zero-duration
food is counted, and a use replaced by another in the same tick can no longer
be mis-detected. `player_tick` keeps only the max-health reapply.

## Differences from upstream (deliberate)

1. Persistence is a world text file, not a NeoForge player attachment; config
   is a `key = value` file, not a `ModConfigSpec`.
2. `/foodlist clear` is registered at permission level 2 for every target
   (upstream lets a player clear only themselves below level 2).
3. Plain-text feedback; the food book item/recipe/GUI, tooltips, client sync
   packets, sounds and particles are deferred.
4. Target resolution uses `native_server_players()`; in a single-player world
   only the sender's own name is resolvable (the host is not listed).

Skills: superpowers/using-superpowers,verification-before-completion; BeautifulRust/rust-best-practices

## Verification (re-pin `83ad384f`, 2026-11-06; migrated to `1d63e0a5`, 2026-11-10)

### Campaign-pin migration — Horizon `1d63e0a5`, mixins `5a64af93` (2026-11-10)

`compatibility.json` and `mixins/solcarrot/horizon-mixin.toml` now name the
campaign pin `1d63e0a5a37a7a708eb0b32b49bf0dfeb28ed8a9` (`game.rs` SHA-256
`64813cf4…cef80f`) / horizon-mixins `5a64af938ec86b00d53d16a408aabc0038fb3e57`;
`tools/horizon.py` was replaced by the campaign template's wrapper, whose
embedded-test form is `--lib game::solcarrot::`. The full ladder was re-run
through `ports/tools/build-slot.sh` with `CARGO_INCREMENTAL=0`:

| Check | Result |
|---|---|
| `cargo fmt --all --check` + `rustfmt --edition 2024 --check mixins/solcarrot/*.rs` | clean |
| `cargo clippy --all-targets --locked --offline -- -D warnings` | exit 0, **0 warnings** |
| `cargo test --locked --offline` | **17 passed**, 0 failed |
| `tools/horizon.py stage/check/test/build --horizon …/pins/horizon-1d63e0a` | `cargo_exit: 0`, **0 warnings**, 17 embedded tests, fast build |
| `tools/e2e.sh` (default, shared 1d63e0a5 `horizon-ctl`, port game) | **PASS**, `EXIT:0` — `ports/_shared/evidence/solcarrot/e2e.log` |
| `MODE=control tools/e2e.sh` (differential) | **CONTROL PASS**, `EXIT:0` — `e2e-control.log` |
| `tools/package.py` | `.hnmod` **14,811 B**, SHA-256 `a6a96c5f7d40af4b094e52134fa9c8638f949ff39563a0fd6ad22593f40e8d2f`, 12 entries; reproducible |

The e2e log ends with `EXIT:0` (the script now prints it from its cleanup trap),
and `python3 ports/tools/check-e2e-logs.py solcarrot --strict` is green.

Staged at Horizon `83ad384f48d0742746d518737511882680aab5b7` / horizon-mixins
`e8cd0aa38cffef49cb2e088ef716baa107148c02`, via
`ports/tools/build-slot.sh` with `CARGO_INCREMENTAL=0`, the slot stage/target
and `/home` temp dirs.

| Command | Evidence |
|---|---|
| `python3 tools/horizon.py check --horizon <pin>` | `cargo_exit: 0`, `stage_changed: false`; `grep -c warning: target/horizon-check.log` → **0** |
| `python3 tools/horizon.py test --horizon <pin>` | `cargo_exit: 0`; `test result: ok. 17 passed; 0 failed; 0 ignored; 913 filtered out`; 0 warnings |
| `python3 tools/horizon.py build --horizon <pin>` | exit 0; fast build finished; `target/horizon-cargo/fast/horizon-client` |
| `cargo build -p horizon-client-lib --bin horizon-ctl` | exit 0; `target/horizon-cargo/fast/horizon-ctl` |
| `tools/e2e.sh` (default) | exit 0, `PASS` (below), log `target/G9-e2e.log` |
| `MODE=control tools/e2e.sh` | exit 0, `CONTROL PASS` (below), log `target/G9-e2e-control.log` |
| `python3 tools/package.py` | `.hnmod` **14,814 B**, SHA-256 `061e8fc828329bd7f815450b75e593a35bbb5cfa625c596349ae2cfde792f73b` |

The release-early phase (`use-item --hold 0.6` on a 1.6 s golden carrot) is a
new assertion only the finished-use hook can satisfy: the e2e requires
`/foodlist size` to stay **0** and max health **20**, and it passed:

```
== a use released before it finishes is not counted ==
max health 20 (released early)
```

Default run (`target/G9-e2e.log`), 8 assertions:

```
max health 20 (baseline)
max health 20 (released early)
max health 20 (four foods: below the first milestone)
max health 24 (five foods: first milestone (+2 hearts))
max health 24 (re-eating a known food)
max health 24 (sixth new food below the next milestone)
max health 20 (clear drops the bonus)
max health 24 (regrown five foods)
max health 24 (history reloaded after restart)
PASS: 4 foods stayed 20, 5 reached 24, a re-eat and a sixth stayed 24, a potion was ignored, clear returned to 20, and 24 survived a restart
```

Control run (`target/G9-e2e-control.log`, `hearts_per_milestone = 0`):

```
max health 20 (baseline)
max health 20 (released early)
max health 20 (four foods: below the first milestone)
max health 20 (control: config turns the bonus off)
max health 20 (re-eating a known food)
max health 20 (sixth new food below the next milestone)
max health 20 (clear drops the bonus)
CONTROL PASS: five foods, a re-eat and a sixth food stayed at 20 max health with hearts_per_milestone=0
```

That is the differential: the identical scenario with the default config reaches
24, so a broken/ignored health path fails the default run, and a broken config
path fails the control. The in-game run does not exercise survival hunger, the
blacklist/whitelist filters or `reset_on_death`; those stay covered by the
runtime tests.

## Review repairs (PR #576, 2026-11-11)

Review: `ports/_shared/horizon-mods/reviews/pr-576-solcarrot.md` (CHANGES_REQUESTED, 2 items).

| Reviewer's item | This job |
|---|---|
| 1. artifact not staged | **orchestrator** (no write access) |
| 2. relative link; milestones text ends at "base_hearts other than 10 adds"; "Not yet ported: nothing recorded yet" hides the first-slice gaps | **fixed**: link was already absolute; the description now completes the milestone arithmetic and lists the real gaps (the food book and its screen, the client sync packet, sounds/particles, the attachment-vs-file trade-off) |

The reviewer could not read LGPL source; the port is LGPL-2.1-only like the original with
the licence and the complete corresponding source in the archive.

Artifact: `solcarrot.hnmod` **24,321 B** `dae8511db6b2a92a0f52f5aa00982bc58eb23451f20ac7248992b060c84e3fcd`.

## Migration to the SDK format (2026-11-18, SDK `0b14f8a`)

Horizon's mod-API merge (#16941, launcher ≥ 0.2.70, registry PR #17992) retired the `.hnmod`
container, and the registry closed this port's submission (**PR #809**) with *"republish this
as a native `.hmod` with the SDK from the next Nightly"*. The port is now one flat package,
following the verified recipe in `ports/imfast/notes.md` (§"Migration to the SDK format") and
`ports/repeatable_trial_vaults/notes.md` (the second migration's trap list).

- **Pin:** Horizon **`0b14f8acfd97fa2c750e42795249dcc981178ca4`** (nightly 2026-11-18),
  horizon-mixins **`e59da9094f0c2fdda6c627fe9eff22dec6a906f0`**, mod API **`0.2`**, package
  format **6**, surface `72aaa95c…` (749 hooks / 215 traits, cached at
  `ports/_shared/sdk/0b14f8a/`). The SDK is fetched into `.horizon/sdk/` by
  `cargo horizon-mod` and never packed.
- **Version:** the port's own **0.2.0** (the retired bundle was 0.1.0; a resubmission is always
  a new version).
- **Class + tier unchanged:** class **content**, tier **logic** — nine server-side moments
  over the same pure runtime. No machine, deep or client feature is added.

### File map — created, deleted, where the evidence went

| Created | What it holds |
|---|---|
| `horizon-mod.toml` | the only manifest: `id = "solcarrot"`, `version = "0.2.0"`, `api = "0.2"`, `side = "both"`, the required `capabilities = ["registries"]`, `[native]` with the exact `game`/`horizon`/`mixins` |
| `Cargo.toml` | one crate, edition 2024 (`license = "LGPL-2.1"`, no `rust-version`); its only dependency is `horizon-mod-api` from `.horizon/sdk/` |
| `src/lib.rs` | the one `#[mod_api::horizon_mod] impl Hooks`: the nine moments, the session state, the max-health write, the `/foodlist` usages, and 3 glue tests |
| `src/runtime.rs` | the retired `mixins/solcarrot/runtime.rs`, **byte-identical** (sha256 `526cbcc2…8216e`, 717 lines, 17 tests) — `cmp` clean before the old tree was deleted, and the same file inside the package |
| `src/config.rs` | `config/solcarrot.conf` through the host's own checked config service (new file: the retired `support.rs` used `Game::native_config_dir()` + `std::fs`) |
| `src/store.rs` | the history file through the host's save-scoped data service (new file: the retired `support.rs` wrote the path itself) |
| `LICENSE`, `LICENSE-NOTICE.md` | the LGPL-2.1 text and its provenance, **inside** the package |
| `README.md`, `AGENTS.md` | rewritten for the flat layout (the old ones named `compatibility.json` and the mixin plan) |
| `.gitignore` | `/target`, `/.horizon`, `/Cargo.lock` |

| Deleted | Why | Where it went |
|---|---|---|
| `mixins/solcarrot/` (`horizon-mixin.toml`, `runtime.rs`, `support.rs`, `about.rs`, `world.rs`, `player.rs`, `finished.rs`, `dying.rs`, `stopping.rs`, `register.rs`, `perform.rs`) | the plan/injection schema and the one-helper-per-file layout are not part of any SDK package | `runtime.rs` → `src/`; `support.rs` → `src/lib.rs` + `src/config.rs` + `src/store.rs`; the eight hook files → `impl Hooks` methods |
| `solcarrot.hnmod` (24,321 B) | unloadable on launcher ≥ 0.2.70 | `ports/_shared/evidence/solcarrot/retired-hnmod-0.1.0/` |
| `compatibility.json`, `rust-toolchain.toml` | the pin is `[native]` in the manifest; "not part of any new package" | same folder |
| `tools/horizon.py`, `package.py`, `package.sh`, `notice.py`, `test_stage.py`, `test_template.py`, `audit/` | the staged mixin ladder and `.hnmod` packaging are gone; there is no stage, plan or module-check step | same folder (`tools/`) |
| `Cargo.toml`, `Cargo.lock` (the old crate) | replaced by the SDK crate; a packed lock changes the artifact | old `Cargo.toml` kept as evidence, the lock not kept |

Kept on purpose: `tools/e2e.sh` (the scenario and its assertions are format-independent; its
header now says what a launcher-built game is needed for and the two paths the SDK moved),
`FINDINGS.md`, `VALIDATION.md`, `REPIN-AUDIT.md`, `README.md`, `notes.md`, `LICENSE`.

### Hook → `impl Hooks` mapping

| Retired | SDK (0.2) | Notes |
|---|---|---|
| `server_about_to_start` + `creates the config` helper | `fn server_about_to_start(&self, host, _: &mut ServerAboutToStartEvent)` | `config::load(&*host)`; `ConfigHost::config_files()` gives the mod its own `config/solcarrot.conf` |
| `world_lifecycle` (open) | **`fn server_started(&self, host, _: &mut ServerStartedEvent)`** | `WorldPhase::WorldOpenReady` **no longer exists**: the SDK's own migration note says a mod matching it implements `server_started`, fired at the same moment |
| `world_lifecycle` (close phases) | `fn world_lifecycle(&self, host, event: &mut WorldLifecycleEvent<'_>)` | `event.phase` is `WorldPhase`; only `WorldCloseFinal`/`WorldCloseFailed`/`WorldOpenFailed` exist |
| `server_stopping` | `fn server_stopping(&self, host, _: &mut ServerStoppingEvent)` | the worlds are still open, so the save still works there |
| `living_entity_use_item_finish` + `stack` binding | `fn living_entity_use_item_finish(&self, host: HostSide<'_>, event: &mut LivingEntityUseItemFinishEvent<'_>)` | the hook fires on **both** sides and hands `HostSide`; only `HostSide::Server` writes. `event.stack` is the finished stack, and `host.players().acting_player()` is the eater (as the old `native_acting_player()` was) |
| `player_tick` | **`fn player_tick_post(&self, host: HostSide<'_>, event: &mut PlayerTickPostEvent)`** | also both sides; `event.player` names the ticked player, so no acting-player read is needed |
| `player_died` + `player` binding | `fn player_died(&self, host, event: &mut PlayerDiedEvent<'_>)` | `event.player` is the UUID |
| `register_commands` + `&mut Vec<NativeCommand>` | `fn register_commands(&self, _host, event: &mut RegisterCommandsEvent<'_>)` | `event.commands: &mut Vec<mod_api::Command>`; `Command::new(usage)` / `Command::op(usage, 2)` are the old `NativeCommand::new/op` |
| `perform_command` + a raw line | `fn run_mod_command(&self, host, event: &mut RunModCommandEvent<'_>) -> Flow` | the dispatcher parses: `event.command.literals` is `["foodlist", "size"]`, `event.command.argument("target")` is a typed `CommandArgumentValue::Player`; answering is `Flow::Cancel` |
| `game.native_feedback(Text)` | `host.commands().feedback(Text)` | routed to the command's source with vanilla's silence/track-output rules |
| `game.native_action_bar(uuid, Text)` | `player.action_bar(&mut *host, Text)` | the milestone line |
| `game.native_tell(uuid, Text)` | `player.tell(&mut *host, Text)` | "Your food list was cleared" |
| `game.items().get(id).food` | `host.item_default_component(key, "minecraft:food")` | read `nutrition` out of the component (Int/Long/Double); there is **no** nutrition accessor in the SDK |
| `stack.item` (`&str` id) | `stack.item().id(&*host)` | `ItemKey` is an opaque u32 slot; `ItemKey::id(host)` is the canonical id |
| `player.set_modifier(... "add_value", true)` | `living.replace_attribute_modifier(host, "minecraft:max_health", AttributeModifier::new(id, amount, AttributeOperation::AddValue), ModifierLifetime::Transient)` | read back through `living.attribute_modifiers`, scale health with `living.set_health` |
| `static CORE: Mutex<Option<Core>>` in `support.rs` | the same `static` in `src/lib.rs` | `Hooks: Any + Send + Sync`; the macro boxes one `Default` instance for the session |

`runtime.rs` is untouched: `parse_config`/`format_config`, `should_count`, `counted_foods`,
`milestones_achieved`, `health_modifier_amount`, `progress`, `FoodHistory`, `format_store`/
`parse_store`, `format_uuid_hex`, the `Command` enum and its constants are called exactly as
before. `parse_command` stays as the record of the three usages (the dispatcher now supplies
the same information parsed); the new glue only converts between the SDK's types and theirs.

### Build and check (verbatim)

```sh
# runtime + glue tests (the runtime's 17 ran green before any glue existed)
ports/tools/build-slot.sh run --job sdk-solcarrot --port ports/solcarrot --step test \
    -- bash -c 'cd ports/solcarrot && cargo test'
# → test result: ok. 20 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

ports/tools/build-slot.sh run --job sdk-solcarrot --port ports/solcarrot --step lint \
    -- bash -c 'cd ports/solcarrot && cargo fmt --check &&
        cargo clippy --all-targets --offline -- -D warnings'
# → FMT_EXIT:0, Finished `dev` profile (0 warnings, 0 errors), CLIPPY_EXIT:0

ports/tools/build-slot.sh run --job sdk-solcarrot --port ports/solcarrot --step build \
    -- bash -c 'cd ports/solcarrot && rm -f Cargo.lock && cargo horizon-mod build'
# → SDK 0b14f8a (build 0b14f8acfd97fa2c750e42795249dcc981178ca4) in ./.horizon/sdk
# → Built ./target/horizon-mod/solcarrot.hmod

ports/tools/build-slot.sh run --job sdk-solcarrot --port ports/solcarrot --step check \
    -- bash -c 'cd ports/solcarrot && cargo horizon-mod check solcarrot.hmod &&
        cargo horizon-mod fits solcarrot.hmod --build nightly'
# → solcarrot 0.2.0 (native-mod, format native-1/0b14f8ac…/e59da909…, for 26.3)
# →   32704 bytes, SHA-256 e73918dc…8754, unsigned          CHECK_EXIT:0
# → Spice of Life: Carrot Edition: / 0b14f8a  made for        FITS_EXIT:0
```

`BUILD_LOCAL=1` on every step: the automatic forward to the second machine failed with
`bash: line 1: cd: ports/solcarrot: No such file or directory` (that box has no copy of the
port), so each step ran locally in a lease (`CARGO_INCREMENTAL=0`, released by the runner).

### Traps this migration cost (the next port must know)

1. **`WorldPhase::WorldOpenReady` is gone.** `world_lifecycle` now carries only the three
   close/failure phases; the open-ready moment is the **`server_started` hook**. The SDK's own
   `hooks/notes.rs` says so explicitly (`WorldOpenReady` → `server_started`, same moment).
2. **Two hooks hand `HostSide`, not a server host.** `living_entity_use_item_finish` and
   `player_tick_post` fire on **both** logical sides, so their `host` is
   `HostSide<'_>` (`Server(&mut dyn ServerHost) | Client(&mut dyn ClientHost)`, exhaustive).
   `let HostSide::Server(host) = host else { return }` is the only correct gate before a write.
3. **`server_about_to_start`/`world_lifecycle`/`server_stopping` hand `&mut dyn ServerHost`
   directly** — do not add a `HostSide` gate there; it does not compile.
4. **`item_key_id` is not a `ServerHost` method.** `ItemKey` is an opaque u32 slot; the id comes
   from the handle method `stack.item().id(&*host)` (`ItemKey::id(host)`, `&dyn Host`).
   `host.item_key(&Identifier)` is the other direction.
5. **There is no nutrition/food accessor.** `host.item_default_component(key, "minecraft:food")`
   returns the component as a `Tag`; read `nutrition` yourself (`Tag::Int`, and `Long`/`Double`
   because the manifest JSON may give a number in any of the three; `Tag::Double` holds
   `f64` **bits**).
6. **`CommandInvocation` is typed, not a line.** `event.command.literals` is a `Vec<String>` of
   the path and `argument(name)` returns a `CommandArgumentValue`; there is no raw command text
   in `run_mod_command` (that is `player_command`, a different, cancel-only hook).
7. **`CommandSource` is not `Copy`** and is `#[non_exhaustive]`: match `event.source` with a
   `_ => …` arm and copy the `PlayerRef` out.
8. **`host.commands()` returns `&mut dyn Commands`** (the route that honours silence and
   track-output), while `host.messages()` is read-only — `feedback` lives on `Commands`.
9. **`AttributeModifier` is a struct, not five arguments.** `AttributeModifier::new(id, amount,
   AttributeOperation::AddValue)` plus `ModifierLifetime::{Transient, Permanent}`; the old
   `set_modifier(...)` call has no equivalent. Read the current amount back through
   `living.attribute_modifiers(host, "minecraft:max_health")` before writing, or the modifier is
   rewritten (and health rescaled) every tick.
10. **`Hooks::command` appears in `uses.json`** even though this mod implements
    `run_mod_command`; the scanner maps `event.command`, so do not read that entry as a hook the
    port declared.
11. **`capabilities` is a required manifest field** (`missing field capabilities`) even though
    this mod registers nothing: the check report's own `capabilities` is `[]`. It is a
    permission, not a claim.
12. **Do not declare `rust-version`** (the box's rustc 1.97.0 must build the crate; the
    scaffold declares none) and **do not keep a `Cargo.lock`**: `cargo test` writes one, and a
    packed lock changes the artifact (imfast: 7,570 B → 23,133 B). `rm -f Cargo.lock` right
    before `cargo horizon-mod build`, and `/Cargo.lock` in `.gitignore`.
13. **`cargo fmt --all --check` reports the SDK's own files** (`.horizon/sdk` is a path
    dependency). Use `cargo fmt --check`; never "fix" the fetched SDK.
14. **`build-slot.sh` does not `cd` into the port** and its automatic forward fails while the
    second machine has no copy: `--port` is a label, so wrap every command as
    `bash -c 'cd ports/<id> && …'` and pass `BUILD_LOCAL=1`.
15. **The packer includes root files by name**: `LICENSE`, `LICENSE-NOTICE.md` and `README.md`
    travel inside the `.hmod` (10 entries here); `notes.md`/`FINDINGS.md`/`VALIDATION.md` do not.
    That is what makes an LGPL package licence-compliant (source + notice + licence in the
    archive).
16. **Two paths moved with the SDK, and the e2e's assertions depend on one of them**: the
    history is now `<save>/horizon-mod-data/solcarrot/foods.tsv`
    (`ConfigServerHost::world_data_files()`, written atomically and carried with the save) and
    the settings `config/solcarrot.conf` (`ConfigHost::config_files()`), not
    `<save>/solcarrot/foods.tsv` and `XDG_CONFIG_HOME/solcarrot.conf`. `tools/e2e.sh` takes
    `CONFIG_DIR`/`STORE_DIR` overrides for the first launcher run.
17. **No log service in the SDK.** The retired `support.rs` logged the config it read and the
    file it wrote (`log::info!`); the port now says nothing. The state is observable through
    `/foodlist size` and the file itself, which is what the e2e asserts.

### Verification (SDK `0b14f8a`)

Skills: superpowers/using-superpowers,writing-plans,test-driven-development,systematic-debugging,verification-before-completion; BeautifulRust/rust-best-practices

| Check | Command | Result |
|---|---|---|
| Runtime tests before glue | `cargo test` with only `pub mod runtime;` | **17 passed**, 0 failed |
| Runtime + glue tests | `cargo test` | **20 passed** (17 runtime + 3 glue), 0 failed (`evidence/solcarrot/sdk-0b14f8a/unit.log`) |
| Formatting | `cargo fmt --check` | clean, `FMT_EXIT:0` (`fmt.log`) |
| Lints | `cargo clippy --all-targets -- -D warnings` | exit 0, 0 warnings (`clippy.log`) |
| Package | `cargo horizon-mod build` | `BUILD_EXIT:0`, **32,704 B**, 10 entries (`build.log`, `package-entries.log`) |
| Registry check | `cargo horizon-mod check solcarrot.hmod` | `solcarrot 0.2.0 (native-mod, format native-1/0b14f8ac…/e59da909…, for 26.3)`, sha256 `e73918dc…8754`, **CHECK_EXIT:0** (`check.log`, `check-json.log`) |
| Fits the pinned build | `cargo horizon-mod fits solcarrot.hmod --build nightly` | `0b14f8a  made for`, **FITS_EXIT:0** (`fits.log`) |
| `runtime.rs` untouched | `unzip -p solcarrot.hmod src/runtime.rs \| sha256sum` + `cmp` | `526cbcc2…8216e` = the retired file, **byte for byte** (`runtime-carry.log`) |
| Reproducible | second `cargo horizon-mod build` | same 32,704 B, same sha256 |
| Symbols line | `python3 ports/tools/check-skills.py --notes ports/solcarrot` | see the job report |

The package's own `uses.json` (210 entries) names the nine hooks the port implements —
`server_about_to_start`, `server_started`, `world_lifecycle`, `server_stopping`,
`living_entity_use_item_finish`, `player_tick_post`, `player_died`, `register_commands`,
`run_mod_command` — plus `ConfigHost::config_files`, `ConfigServerHost::world_data_files`,
`ItemsHost::item_default_component`, `LivingRef::replace_attribute_modifier`,
`Commands::feedback` and `AttributeModifier`, so the checker read the glue as intended.

### Gaps after the migration

1. **No in-game run at `0b14f8a`.** `horizon-launcher` is not installed here and no game build
   exists at this pin (the shared binaries are at `1d63e0a5`/`41f822b6`), so the behaviour
   claims in this section are the *mapping* (each retired hook to a typed method at the same
   call site), the type-checked glue and the carried rules — not a gameplay run. The last
   in-game evidence is the retired bundle's (`evidence/solcarrot/e2e.log`, `e2e-control.log`,
   `EXIT:0` both, `check-e2e-logs.py --strict` green): the scenario, the foods and the
   assertion are unchanged, but the transport is not. The next slice is exactly that: build
   the game with the launcher, run `tools/e2e.sh` with `GAME=` pointed at it, record the
   transcript, then claim `ported`.
2. **The stderr log line is gone** (no log service in the SDK; trap 17). The e2e never
   asserted it, so nothing is lost there.
3. **The config is read once**, at `server_about_to_start`, as upstream's server config was;
   a later edit needs a restart. No reload hook is used (`add_server_reload_listeners` exists
   and could pick it up — a small next-slice improvement, not a gap against upstream).
4. **No nutrition accessor in the SDK** (trap 5): the port reads the `minecraft:food`
   component per stored food id. Costly for a long history on a 25-milestone player, but
   correct; a `item_food(id) -> Option<Food>` host method is the issue-shaped ask.
5. **`/foodlist <sub> <target>` now takes a vanilla `player` argument**, so an unknown name is
   refused by the dispatcher with vanilla's own message instead of the port's
   `No player named …`, and an offline player still cannot be targeted (the retired
   `native_server_players()` resolution could not either).
6. Still deferred from slice 1 (unchanged): the food book item/recipe/GUI, tooltips, client
   sync packets, milestone sounds and particles, exact self-clear permission parity, and the
   attachment-vs-file trade-off (the file keeps `/foodlist size|clear <offline>` readable;
   `PlayerRef::persistent_data`/attachments are online-only).

### Changelog for the resubmission

> Supersedes #809, closed because Horizon retired `.hnmod` (#17992). Changes: flat SDK package
> with `api = "0.2"` and `[native]` pinned to `0b14f8a` / `e59da90`; the eight retired
> injections are now `impl mod_api::Hooks` methods against typed hosts and events (the
> world-open phase moved to `server_started`, the two both-sides hooks gate on `HostSide`), the
> command line's raw text is replaced by the dispatcher's typed `literals`/`arguments`, the max
> health write goes through `LivingRef::replace_attribute_modifier` instead of a pin-internal
> attribute map, and the history/config files go through the host's own save/config services
> (`<save>/horizon-mod-data/solcarrot/foods.tsv`, `config/solcarrot.conf`). `runtime.rs` and
> its 17 tests are unchanged, byte for byte; 3 glue tests are added. Version 0.2.0.

## Review fixes (2026-11-18, PR #1182)

The reviewer found `/foodlist size <target>` accepted another player: it used that player's UUID
and returned their unique-food count and milestone progress without a self or operator check.

- **Fix.** `may_query_other` allows the sender's own UUID, or a non-player source (console,
  command block, function); one player asking about another is refused with
  `You may only check your own food list.` `sync` and `clear` already acted only on the sender.
- **Test.** `another_players_history_is_not_a_players_to_read` (no command level reads another
  player's history; the console does).
- **In-game.** A LAN guest asks for the host's list and is refused; the host's own reads and the
  rest of the scenario pass. Evidence: `../_shared/evidence/solcarrot-e2e/e2e-launcher.log`
  (`PASS` + `EXIT:0`) and `e2e-launcher-control.log` (`EXIT:1`); checker green.
- **Package.** `solcarrot.hmod`, **0.2.1**, 33,424 B, sha256
  `96c605904a0b40bad0b4b5f9a1b7384512a6ac85cce315d4f5732ecd90ca7ab6`; two builds byte-identical,
  `check` and `fits --build 0b14f8a` exit 0.

Skills: superpowers/using-superpowers, brainstorming, writing-plans, test-driven-development, systematic-debugging, verification-before-completion; BeautifulRust/rust-best-practices, rust-port, rust-review

## Recut to 7ec3f5b (2026-12-14)

The frozen 0.2.1 package (33,424 B, sha256 `96c605904a0b40bad0b4b5f9a1b7384512a6ac85cce315d4f5732ecd90ca7ab6`,
at retired pin `0b14f8acfd97fa2c750e42795249dcc981178ca4`) was re-cut to Horizon
`7ec3f5b46c2cd06bff377e8080bffef3e7edff19` + horizon-mixins `e59da9094f0c2fdda6c627fe9eff22dec6a906f0`,
launcher 0.2.109, as version **0.2.2**. Registry main entry verified first (GitLab raw
`mods/solcarrot.toml`: sole version 0.2.1 with the frozen sha256 above, owners AdLf0208), so
0.2.2 was unused and this is an Update, not a first publication. No publishing in this slice.

Skills: superpowers/using-superpowers,writing-plans,test-driven-development,systematic-debugging,verification-before-completion; BeautifulRust/rust-best-practices,rust-review,rust-port

### Repin audit (logged first, before the manifest flip)

Full log: `../_shared/evidence/solcarrot-recut7ec3f5b/audit.log` (copy in `repin-7ec3f5b/audit.log`).
Manifest sha256 before `1cd177e13ecaa1e207222da16328aa716a0c248962e90f57506e7f7f7c5fa08f`,
after `82fea202cc499cf02072f631c17fc3db7dc9e77defdb6206d56e654306c23c4b`.

Per-surface verdicts, recursive id+hash comparison of the frozen package `uses.json`
(222 entries, made_for 0b14f8a) against the 7ec3f5b `surface.json`:

| surface section | entries used | verdict |
|---|---:|---|
| capability | 1 | present, hash identical |
| handle | 52 | present, hash identical |
| hook | 19 | present, hash identical |
| macro | 1 | present, hash identical |
| method | 25 | present, hash identical |
| part | 2 | present, hash identical |
| trait | 15 | present, hash identical |
| type | 107 | present, hash identical |

Total: **222/222 present with identical hashes, 0 missing, 0 changed.** The two pin steps
separately: 0b14f8a to 11cd443 was strictly additive (0 removals, 0 changed signatures,
ARCHITECTURE section 5); 11cd443 to 7ec3f5b was name-additive with zero removals whose only
new breaking subset (`entity_inside` both-sides, `living_breathe` gains air pair,
`server_list_ping` gains address, `Block.scaffolding_collision`, `GeneralEntityCategory`
variants, `SceneBlock.light`, `SpecialModelPart.item_transform`) is used **nowhere** in this
port (checked against `uses.json`). The sdk.json breaking list intersects used ids only at
`trait:Host`, `trait:ServerHost`, `trait:ClientHost` and `type:Command`, all cumulative
since f1bb66f and already present at 11cd443 (member additions, `Command.denied` field);
no used member signature changed (hashes identical), and this port's exhaustive matches are
`HostSide` (variants unchanged) and `CommandSource` (has a wildcard arm). New package
`uses.json` has 224 entries, made_for 7ec3f5b.

### Adaptations (recorded deviations; no behaviour change, no scope growth)

Product code: **none.** `src/runtime.rs`, `src/lib.rs`, `src/config.rs` and `src/store.rs`
are unchanged (runtime byte-identical, verified by verify-sdk-package: `526cbcc29138`).
The only product edits are the manifest pin flip (`horizon` 0b14f8a to 7ec3f5b, mixins
unchanged) and the version bump 0.2.1 to 0.2.2 in `horizon-mod.toml` and `Cargo.toml`.

Harness-only deviations in `tools/e2e.sh` (not packed in the package):

1. Launcher legs added: `CONTROL=1` runs the same Nightly via `CONTROL_GAME` with no
   package; `SELFTEST=1` inverts the fifth-food health expectation; `CONTROL=1 SELFTEST=1`
   inverts the no-package refusal expectation. Own-player `sync` is now exercised (exact
   reply `Food list synced`), milestone progress lines are parsed exactly at counts
   0/4/5/6/clear/restart, and the LAN-guest refusal is asserted as the exact sentence
   `You may only check your own food list.`
2. `CONFIG_DIR` default corrected to the measured launcher-game config root
   (`$XDG_CONFIG_HOME/solcarrot.conf`, config probe log). The first MODE=control attempt
   wrote `hearts_per_milestone = 0` to the retired bundle path and rightly failed
   (24 not 20); that attempt log is kept.
3. The no-package refusal assertion was tightened after its first attempt matched the
   echoed command line: it now requires vanilla exact line
   `Unknown or incomplete command. See below for error` (control probe log).
4. Launcher build route at this pin: released launcher 0.2.109 refuses the SDK `calls`
   asset (exit 10, forwarded attempt logged), and the remote has no 7ec3f5b Nightly or
   exported game (forwarded e2e logged). The game was therefore built with `horizon-launcher`
   compiled from the 7ec3f5b pin checkout (forwarded build failed at link on the remote,
   missing xkbcommon; scoped-local build then succeeded), giving
   `native-7ec3f5b-20b21268672d` whose record names solcarrot 0.2.2 on 7ec3f5b with
   left_out empty. Export replicated launcher-game.sh export_version exactly. This is
   upstream version skew (pin checkout knows Kind::Calls, released launcher does not),
   not a port change; the package bytes are the normal cargo horizon-mod build.

### Ladder (forwarded first per step, BUILD_LOCAL unset for compile steps)

Queue state at slice start and at each scoped-local step: local slots 5/5 running with a
non-trivial waiting list (17 at first check), so unit/clippy/fmt/build/check/fits all ran
forwarded on the remote (bare `cargo horizon-mod` via PATH). Scoped-local used only for:
the pin-launcher build (fresh forwarded link failure of that exact step), the launcher
native-build (forwarded attempts logged exit 127/7 then released-launcher exit 10), and
the e2e legs (fresh forwarded e2e failure logged; launcher legs stay local by design).

| check | result | log |
|---|---|---|
| unit (forwarded) | 21 passed (17 runtime + 4 glue), TEST_EXIT:0 | sdk-test.log |
| clippy (forwarded) | 0 warnings, CLIPPY_EXIT:0 | sdk-clippy.log |
| fmt (forwarded) | clean, FMT_EXIT:0 | sdk-fmt.log |
| build x2 (forwarded) | byte-identical, BUILD_EXIT:0 both | sdk-build1.log, sdk-build2.log |
| check (forwarded) | 0.2.2 native-1/7ec3f5b/e59da909, CHECK_EXIT:0 | sdk-check.log |
| fits (forwarded) | 7ec3f5b made for, FITS_EXIT:0 | sdk-fits.log |
| verify-sdk-package | 1/1 verified, exit 0 | verify-sdk-package.log |

Package: `solcarrot.hmod` **0.2.2, 33,471 B, sha256 b042ffc970ab5442822ea013fad3cdda10fbb6c5b971311851c2ed249ed607ec**,
10 entries (was 33,424 B, 96c60590… at 0.2.1).

### Coverage rows (behaviour unchanged, re-proven on the new bytes)

| family | verdict |
|---|---|
| food history recording (released-early use not counted, potion not food) | tested (default leg) |
| milestones and max-health bonus (20 to 24 at five foods, re-eat/sixth unchanged) | tested (default leg) |
| milestone progress text at counts 0/4/5/6, after clear and after restart | tested (parsed exact lines) |
| `/foodlist size` own player | tested (parsed counts 0/4/5/6) |
| `/foodlist sync` own player | tested (exact reply, health and count kept) |
| `/foodlist clear` own player | tested (count 0, health 20) |
| restart persistence (`foods.tsv`, 24 and count 5 after relaunch) | tested (default leg) |
| other-player read refusal (LAN guest) | tested (exact sentence) |
| config differential `hearts_per_milestone = 0` | tested (MODE=control PASS) |
| no-package control | tested (exact vanilla unknown-command refusal; five foods keep 20) |
| SELFTEST inversions | tested (FAIL + EXIT:1 on both games) |
| food book item/GUI, client sync packet, sounds/particles, attachment store | not ported (unchanged gaps from slice 1) |

In-game legs (evidence/solcarrot/repin-7ec3f5b/): e2e-default.log PASS + EXIT:0;
e2e-control-config.log CONTROL PASS + EXIT:0; e2e-control-nopackage.log CONTROL PASS +
EXIT:0 with exact refusal line printed; e2e-selftest.log FAIL + EXIT:1;
e2e-control-selftest.log FAIL + EXIT:1. No screenshot is claimed: the scenario is
headless with no rendered output, so no visual check was made.

### Changelog for the resubmission

Recut from retired pin 0b14f8a to 7ec3f5b (mixins unchanged) as version 0.2.2. No behaviour
change: runtime and glue are byte-identical, the repin audit found every used surface
present with identical hashes across both retired pins, and the full food-list scenario was
re-proven in game on the new bytes including the exact other-player refusal, the sync reply,
parsed milestone progress, the config-off differential and the no-package control.

## Config reload — gap 3 closed (2026-12-14, version 0.2.3)

Skills: superpowers/using-superpowers,writing-plans,test-driven-development,systematic-debugging,verification-before-completion; BeautifulRust/rust-best-practices,rust-review,rust-port

**Gate (logged first):** `Hooks::add_server_reload_listeners` is present at pin
`7ec3f5b46c2cd06bff377e8080bffef3e7edff19` (surface hook 69dfd5d2, method 48c52fe4;
`evidence/solcarrot-configreload/gate.log`). Registration runs on world open, `/reload`
and datapack changes. The listener phases only see the datapack view and cannot read
the config folder, so the design is: the listener apply sets a static request flag,
`player_tick_post` consumes it exactly once, re-reads through the existing config
service (`src/config.rs`, host config files, measured live path
`$XDG_CONFIG_HOME/solcarrot.conf`), swaps the active settings, and the existing tick
health reapply publishes the new bonus. Running-game trigger feasibility was measured
in `evidence/solcarrot-configreload/reload-probe.log`: player-chat `/reload` is
acknowledged and the console route replies synchronously with `Reloading!`; the
first in-game attempt on the chat route died at the reload step
(`e2e-reload-attempt1-chat-route.log`, EXIT:1, kept) and the console route is what the
harness now uses. No blocked symbol.

**Implementation:** `ConfigReloadListener` in `src/lib.rs` — prepare returns a
`ReloadApply` that only records the request; `add_server_reload_listeners` registers
`solcarrot:config_reload` with a json converter for the `solcarrot` directory;
`player_tick_post` consumes the flag and calls `config::load` before its health
reapply. Two new glue tests (request consumed exactly once; namespaced listener id),
21 baseline tests to 23. Version 0.2.2 to 0.2.3 in both manifests (0.2.3 was unused;
the published head is 0.2.2). `runtime.rs` is byte-unchanged. Respawn-time edits were
doc-only: the stale "a later edit needs a restart" comment in `src/config.rs` and the
hook list in `src/lib.rs`, after which the package and game were rebuilt.

**Adopted vs redone:** adopted from the predecessor agents — the gate log, TDD
red/green logs, the reload probe, the 19:12 RELOAD pass on the predecessor bytes
(`e2e-reload.log`, 34820 B, sha256 ddfa530f…) and its kept failed first attempt.
Redone on the final bytes (34872 B) — the full forwarded ladder, the launcher game
build (forwarded attempt exit 7, then the pin-built launcher override,
`native-7ec3f5b-a3e093220578`), and all four in-game legs below in one combined lease.
A fresh forwarded e2e attempt failed first on the remote (no 7ec3f5b Nightly or
exported game there, EXIT:1, `e2e-forwarded-attempt2.txt`), which is what justified
the scoped-local proof legs.

**In-game proof (same running game, new bytes):** five foods reach max health 24
(attribute parsed), `/foodlist size` asserts 5 and the progress line
`Next milestone at 10 foods (5 to go)`; edit `hearts_per_milestone = 0` on disk in
`solcarrot.conf`; console reload replies `Reloading!`; settled attribute read is 20
and size/progress are unchanged at 5 — with no relaunch (one launch, one host player,
the whole sequence inside `launch()`…reload…restore…reload…quit). Restoring
`hearts_per_milestone = 2` and reloading again returns max health to 24. Exact lines:

```
max health 24 (reload leg: five foods give the milestone bonus)
reload reply: {"chat":["Reloading!"],"ok":true}
post-reload settled=1 last attribute read: 20
max health 20 (reload leg: hearts_per_milestone=0 applied without relaunch)
milestone progress: Next milestone at 10 foods (5 to go)
max health 24 (reload leg: restored hearts_per_milestone=2 reapplies the bonus)
PASS: config reload in the same running game moved max health 24 -> 20 -> 24 with no relaunch
```

SELFTEST leg (same harness, inverted post-reload expectation):

```
FAIL: SELFTEST reload: inverted post-reload expectation (must fail): expected max health 24, got 20
EXIT:1
```

Default and control legs green in the same combined lease: default PASS + EXIT:0
(full scenario incl. sync reply `Food list synced`, restart persistence, exact guest
refusal) and MODE=control CONTROL PASS + EXIT:0 (five foods stay 20 with
`hearts_per_milestone = 0` written before launch). Logs:
`e2e-configreload-reload.log`, `e2e-reload-selftest.log`,
`e2e-configreload-default.log`, `e2e-configreload-control.log` in
`evidence/solcarrot/repin-7ec3f5b/`; combined console in
`evidence/solcarrot-configreload/legs-console.log`. No screenshot is claimed: the
scenario is headless with no rendered output, so no visual check was made.

**Ladder (forwarded first, BUILD_LOCAL unset; local slots were saturated at the
first respawn check):** unit 23 passed; clippy 0 warnings; fmt clean; build ×2
byte-identical; `cargo horizon-mod check` 0.2.3 native-1/7ec3f5b/e59da909 EXIT 0;
`fits --build 7ec3f5b46c…` made-for EXIT 0 (the `--build nightly` form fails with
FITS_EXIT:2 because that nightly name has no SDK entry; the full pin id is the
working form). Package: `solcarrot.hmod` **0.2.3, 34872 B, sha256
3fba5c6ca9c2212632f1958957925cec466fbfab0bab16760759516f7f36aa78**, 10 entries.

| family | verdict |
|---|---|
| config reload of `hearts_per_milestone` in a running game (24 to 20 to 24, size/progress kept) | tested (reload leg + SELFTEST inversion) |
| food history, milestones, size/sync/clear, restart persistence, guest refusal | tested (default leg, new bytes) |
| config differential `hearts_per_milestone = 0` from launch | tested (MODE=control leg, new bytes) |
| editing other keys (`milestones`, `base_hearts`, filters) across a reload | not ported as a separate leg (same re-read swaps the whole config; filter/reset behaviour in game is the next slice) |
| food book item/GUI, client sync packet, sounds/particles, attachment store | not ported (unchanged gaps from slice 1) |

**Changelog for 0.2.3:** Config edits now apply without a restart. A server reload
listener registered through add_server_reload_listeners requests a config re-read on
the next player tick, reusing the existing config service, so changing
hearts_per_milestone in solcarrot.conf and reloading a running game recomputes the
max-health bonus immediately (five foods drop from 24 to 20 max health when the
value is set to 0, and return to 24 when it is restored). Two new unit tests pin the
once-only consumption and the listener id; the pure runtime is unchanged.

## Filter/reset families in game (2026-12-15, evidence-only on 0.2.3)

Skills: superpowers/using-superpowers,writing-plans,test-driven-development,systematic-debugging,verification-before-completion; BeautifulRust/rust-best-practices,rust-review,rust-port

**Gate (logged first):** `evidence/solcarrot-filterreset/gate.log`. Per key, the port
already implements and unit-covers the upstream semantics, so this slice needed no
product change and no TDD red (count-only legs; the two host-dependent glue rules are
exactly what the in-game leg asserts):

| key | upstream cite | port read path | verdict |
|---|---|---|---|
| `blacklist` | `SOLCarrotConfig.java:279-320` (FINDINGS.md:29) | parse runtime.rs:106; `should_count` :218-219 | expressible, tested in game |
| `whitelist` | same (non-empty whitelist wins) | parse :107; `should_count` :220-221 | expressible, tested in game |
| `minimum_food_value` | nutrition >= minimum (FINDINGS.md:29) | parse :108-112; `should_count` :215-216 | expressible, tested in game |
| `limit_progression_to_survival` | `FoodTracker.java:29` (FINDINGS.md:20) | parse :118-122; glue `lib.rs:410-412` skips recording in creative | expressible, tested in game |
| `reset_on_death` | `FoodList.java:86-89` (FINDINGS.md:25) | parse :113-117; glue `player_died` `lib.rs:204-215` | expressible, tested in game |

Defaults match upstream (`Config::default` runtime.rs:56-68). Filtered foods are
still recorded (runtime.rs:316-322, FINDINGS.md:22), and counting recomputes over
the whole history under the current config (`counted_foods` :227-235), so each
phase below asserts the retroactive count exactly. The reload route is the proven
configreload one (console reload, `Reloading!` parsed every time).

**In-game proof (one running game, FILTERRESET leg):** edit config on disk, console
reload, eat, assert `/foodlist size` (ctl chat) and the history file exact per phase:

```
config set: blacklist = minecraft:apple
size 0 (blacklist: apple recorded but not counted)
history minecraft:apple lines: 1
size 1 (control bread counts while apple is blacklisted)
config set: whitelist = minecraft:carrot
size 0 (whitelist carrot only: apple and bread no longer count)
size 0 (whitelist: baked_potato recorded but not counted)
size 1 (whitelist: carrot counts)
config set: minimum_food_value = 4
size 3 (minimum 4: apple4 bread5 potato5 count, carrot3 does not)
size 3 (minimum: beetroot1 recorded but below the floor)
history minecraft:beetroot lines: 1
size 4 (minimum: cooked_chicken6 counts)
config set: limit_progression_to_survival = true
size 6 (limit on with defaults: all six recorded foods count)
max health 24 (six counted foods reach the first milestone)
size 6 (limit: creative golden_carrot not counted)
history minecraft:golden_carrot lines: 0
config set: limit_progression_to_survival = false
size 7 (limit off: creative golden_carrot recorded and counted)
history minecraft:golden_carrot lines: 1
config set: reset_on_death = true
gamemode reply: {"chat":["Set own game mode to Survival Mode"],"ok":true}
damage reply: {"chat":["Applied 1000.0 damage to Player28901"],"ok":true}
respawn reply: {"ok":true}
size 0 (reset_on_death: death cleared the history)
max health 20 (reset_on_death: bonus gone after death)
PASS: blacklist, whitelist, minimum_food_value, limit_progression_to_survival and reset_on_death proven in one running game
```

SELFTEST leg inverts only the post-death health expectation:
`FAIL: SELFTEST reset: inverted post-death expectation (must fail): expected max health 24, got 20`
+ EXIT:1. Default, MODE=control and configreload (24 to 20 to 24 live reload) legs
green in the same run (second combined lease; reload SELFTEST FAIL + EXIT:1 kept).
Logs in `evidence/solcarrot/repin-7ec3f5b/`: `e2e-filterreset.log`,
`e2e-filterreset-selftest.log`, `e2e-filterreset-reload.log`,
`e2e-filterreset-reload-selftest.log`, `e2e-filterreset-default.log`,
`e2e-filterreset-control.log`. Headless scenario: no screenshot, no visual check.

**Evidence-only:** no product bytes changed (only `tools/e2e.sh` gained the
FILTERRESET leg). Package unchanged: **0.2.3, 34872 B, sha256
3fba5c6ca9c2212632f1958957925cec466fbfab0bab16760759516f7f36aa78** — proven by two
fresh forwarded builds byte-identical to the delivered package plus check/fits/
verify on those bytes. No 0.2.4 bump (nothing to publish); publishable for this
slice is **no**, the unchanged 0.2.3 bytes already shipped.

| family | verdict |
|---|---|
| blacklist (recorded, not counted; control counts) | tested (FILTERRESET leg) |
| whitelist overrides blacklist, retroactive recount | tested (FILTERRESET leg) |
| minimum_food_value floor (below-floor recorded, not counted) | tested (FILTERRESET leg) |
| limit_progression_to_survival in creative (not recorded) | tested (FILTERRESET leg) |
| reset_on_death (death clears, bonus gone) | tested (FILTERRESET leg + SELFTEST inversion) |
| food book item/GUI, client sync packet, sounds/particles, attachment store | not ported (unchanged gaps from slice 1) |

## Food book (2026-12-15, version 0.2.4)

Skills: superpowers/using-superpowers,writing-plans,test-driven-development,systematic-debugging,verification-before-completion; BeautifulRust/rust-best-practices,rust-review,rust-port

**Gate (logged first):** `evidence/solcarrot-foodbook/gate.log` (plus probe addendum).
From the jar (`solcarrot-1.21.1-1.16.6.jar`): item `solcarrot:food_book`, shapeless
recipe book + carrot, advancement unlock, and a client `FoodBookScreen` whose stats
readout is the ProgressInfo data (counted foods, next milestone) the port already
computes. Per sub-family at pin 7ec3f5b:

| sub-family | verdict |
|---|---|
| book item registration | expressible — content item on the vanilla `minecraft:book` template + lang name (deviation: vanilla book texture, the jar custom texture is not carried) |
| recipe carry | expressible — shapeless JSON; 26.3 ingredients are plain strings (the jar `{"item":…}` objects are dropped as malformed; attempt2 kept). Advancement unlock not carried (minimal item+recipe) |
| bespoke multi-page screen | `blocked(custom_screen_registrar)` — no registrar for a mod-owned Screen class at this pin |
| readout menu (landed scope) | expressible — `right_click_item` opens a chest menu via `host.open_menu`; title carries counted foods + next milestone, slots carry one stack per counted food (cap 54) |
| readout parse route | `ctl screen` under `--offscreen`: `.title[].text` exact + container slots 300+. Headless `ctl screen`/`ui` time out with a mod menu open (attempt1 kept, guard-killed); parsed-only claim, no screenshot |

**Implementation:** TDD red first (forwarded E0425 for the new glue helper), then the
minimal glue in `src/lib.rs` — `counted_food_ids` (sorted counted list twin of the
runtime count; `runtime.rs` byte-unchanged) with 3 new tests (23 to 26) and the
`right_click_item` hook opening the menu. Content minimum: item JSON, recipe JSON,
one lang line. Version 0.2.3 to 0.2.4 (unused; published head is 0.2.3).

**In-game proof (same build, FOODBOOK leg):**

```
readout title exact via ctl screen .title: Food Book: 5 unique foods tasted, next milestone at 10 (5 to go)
readout slots exact (5): minecraft:apple,minecraft:baked_potato,minecraft:bread,minecraft:carrot,minecraft:cooked_beef
book + carrot -> {"count": 1, "item": "solcarrot:food_book", "slot": 200}
inventory after taking it -> {"solcarrot:food_book": 1}
CRAFT PASS: shapeless book + carrot -> 1 solcarrot:food_book, ingredients consumed
PASS: food book readout matches /foodlist size (5 foods, next milestone 10 with 5 to go) and book + carrot crafts solcarrot:food_book with ingredients consumed
```

Crafting negative control: a book alone leaves the result slot empty. SELFTEST
inverts the counted total: `FAIL: SELFTEST foodbook: expected counted 4 …, observed
slot_count=5 items=[…] title='Food Book: 5 unique foods tasted, …'` + EXIT:1.
Senior legs green same run (filter/reset, configreload 24 to 20 to 24, default,
MODE=control). Kept failures, named: attempt1 headless screen timeout (guard
EXIT:124), attempt2 malformed-ingredient recipe, attempt3 harness `rm` race after
CRAFT PASS (fixed in the harness), one launcher shared-cache race (exit 10, retry
green). Logs in `evidence/solcarrot/repin-7ec3f5b/` (`e2e-foodbook*.log`).

**Ladder (forwarded first):** unit 26 passed; clippy 0 warnings (after fixing
field-reassign-with-default in the new tests); fmt clean; build ×2 byte-identical;
check 0.2.4 native-1/7ec3f5b EXIT 0; fits made-for EXIT 0; verify-sdk-package 1/1.
Package: `solcarrot.hmod` **0.2.4, 37897 B, sha256
e03f076bef02e326a942e6df6acfae0b7fe08857c8aec7c7474b3d481f9cdeb5**, 13 entries.
Launcher: forwarded attempt exit 7 logged, then pin-built override scoped-local
(`native-7ec3f5b-cbffb3e142e2`); e2e forwarded attempts logged per leg (EXIT:1
remote nightly), proof legs scoped-local. Publishable: **yes** for 0.2.4 (not
published by this slice).

| family | verdict |
|---|---|
| food book item (give, name from lang) | tested (FOODBOOK leg) |
| book recipe (shapeless, output + consumed ingredients, negative control) | tested (craft helper) |
| readout menu (title + counted slots match `/foodlist size`) | tested (FOODBOOK leg + SELFTEST inversion) |
| bespoke multi-page GUI screen | blocked(custom_screen_registrar) |
| recipe advancement unlock, custom book texture | not carried (recorded deviations) |
| tooltips, milestone sounds/particles, attachment store | not ported (unchanged gaps) |

**Changelog for 0.2.4:** The Food Book is carried: a shapeless book and carrot
recipe crafts solcarrot:food_book from the vanilla book template, and right-clicking
with it opens a readout menu whose title states the counted unique foods and the
next milestone and whose slots show one stack per counted food, matching
/foodlist size exactly. Three new unit tests pin the counted-ids filtering; the
pure runtime is unchanged. The jar multi-page screen has no pin registrar and stays
blocked.

## Tooltips (2026-12-15, version 0.2.5)

Skills: superpowers/using-superpowers,writing-plans,test-driven-development,systematic-debugging,verification-before-completion; BeautifulRust/rust-best-practices,rust-review,rust-port

**Gate (logged first):** `evidence/solcarrot-tooltips/gate.log` (plus probe addendum).
Jar line inventory (`tooltip.solcarrot.*` in `en_us.json`): `hearty.not_eaten`,
`hearty.eaten`, `cheap.eaten`, `cheap`, `disabled.blacklist`, `disabled.whitelist`,
`disabled.eaten`, plus the upstream toggle `config.solcarrot.is_food_tooltip_enabled`.
Handler: `client/TooltipHandler.class`. Landed scope this slice is the minimal
first-line subset: the two disabled lines. The hearty/cheap/eaten-variant lines and
the upstream enable toggle are not carried (table below).

| route / line | verdict |
|---|---|
| `item_tooltip` global client hook (append route) | expressible — `event.lines.push((Text, u32::MAX))`, betteradvancedtooltips precedent |
| `screen_tooltip` Part hook | wrong route — block-entity-scoped over no item |
| ctl hover positioning | measured — survival inventory + `scroll-at <slot center> 1` hovers (vision: tooltips drawn); `mouse-move` refuses in open screens |
| ctl tooltip text readback | `blocked(ctl_screen_tooltip_field)` — `screen`/`state`/`ui`/`events` expose no tooltip text while hovering (probe4); no tesseract on the box |
| parsed proof route (landed) | `/foodlist tooltip` probe usage reports the held stack's line into chat (betteradvancedtooltips precedent), SELFTEST-invertible; the drawn line itself is proven by screenshot + vision read |

**Implementation:** TDD red first (forwarded E0425), then glue in `src/lib.rs`:
`disabled_tooltip` (blacklist line, whitelist line, whitelist-overrides-blacklist,
glob patterns; 3 new tests, 26 to 29; `runtime.rs` byte-unchanged), the client
`item_tooltip` hook appending the line for food stacks the lists disable, and the
`/foodlist tooltip` probe usage over the held stack. Version 0.2.4 to 0.2.5
(unused; published head is 0.2.4).

**In-game proof (offscreen, TOOLTIPS leg):** blacklist apple via config edit +
console reload (`Reloading!` parsed), give apple+bread:

```
probe apple new chat: This food is in the blacklist and thus cannot improve your health.|
parsed tooltip line (apple, blacklisted): This food is in the blacklist and thus cannot improve your health.
probe bread new chat: Food Book tooltip: none|
parsed tooltip control (bread): Food Book tooltip: none
PASS: blacklisted apple parsed tooltip line exact, control bread none exact, hover screenshots taken (vision read in report)
```

Vision (agent read-opened both PNGs, `evidence/solcarrot-tooltips/screenshots/`):
`tooltip-blacklist.png` shows the survival inventory with the apple hovered and the
tooltip box reading “Apple” / “This food is in the blacklist and thus cannot improve
your health.”; `tooltip-control.png` shows bread hovered with the tooltip reading
only “Bread”. Vision and parsed probe agree; no discrepancy. SELFTEST inverts the
parsed expectation (whitelist line expected, blacklist observed) FAIL + EXIT:1.
Senior legs green same run (foodbook readout/craft, filter/reset, configreload,
default, MODE=control). Kept failures named: attempt1 tail-window harness bug
(stale line re-matched), attempt2 server select-lag (fixed with settle waits),
probe1–4 route measurements. Logs in `evidence/solcarrot/repin-7ec3f5b/`
(`e2e-tooltips*.log`).

**Ladder (forwarded first; released launcher 0.2.110 primary logged):** unit 29
passed; clippy 0 warnings (after borrow-deref fixes); fmt clean; build ×2
byte-identical; check 0.2.5 native-1/7ec3f5b EXIT 0; fits made-for EXIT 0;
verify-sdk-package 1/1. Launcher: forwarded released attempt exit 7 (far-side
nightly, logged), local released build succeeded directly
(`native-7ec3f5b-24a96b7e72fe`, no override needed); e2e forwarded attempts per
leg logged EXIT:1, proof legs scoped-local offscreen. Package: `solcarrot.hmod`
**0.2.5, 39487 B, sha256
910d580eca2f0eaba766cb0bb5ff1eaa7f5f098d72a97d9e9f3a08cd2fc5ee9e**, 13 entries.
Publishable: **yes** for 0.2.5 (not published by this slice).

| tooltip line | verdict |
|---|---|
| `disabled.blacklist` | tested (parsed probe exact + vision draw) |
| `disabled.whitelist` | tested (unit rules; same code path — in-game hover leg covers blacklist only) |
| `hearty.not_eaten`, `hearty.eaten` | not carried |
| `cheap`, `cheap.eaten`, `disabled.eaten` | not carried |
| upstream enable toggle (`is_food_tooltip_enabled`) | not carried (port config has no such key) |
| ctl tooltip text readback field | blocked(ctl_screen_tooltip_field) |

**Changelog for 0.2.5:** Foods the filter lists disable now say why in their
tooltip: the client item_tooltip hook appends the jar blacklist or whitelist line
for a filtered food stack, with the same whitelist-over-blacklist precedence as
counting. A /foodlist tooltip usage reports the held stack's line (or the none
marker) into chat. Three new unit tests pin the rule; the pure runtime is
unchanged. The hearty, cheap and eaten-variant lines are not carried.

## Milestone sounds (2026-12-15, version 0.2.6)

Skills: superpowers/using-superpowers,writing-plans,test-driven-development,systematic-debugging,verification-before-completion; BeautifulRust/rust-best-practices,rust-review,rust-port

**Gate (logged first):** `evidence/solcarrot-milestonesounds/gate.log` (plus addendum).
Upstream trigger (`FoodTracker.java:38-70` in the 1.21 clone): after `addFood`, when
`MaxHealthHandler.updateFoodHPModifier` reports a new milestone, the client plays
`SoundEvents.PLAYER_LEVELUP` (`minecraft:entity.player.levelup`, source PLAYERS,
volume/pitch 1.0, lines 44-52) gated by the client toggle
`shouldPlayMilestoneSounds` (default true); HEART x12 particles (+ HAPPY_VILLAGER
x16 at max) behind `shouldSpawnMilestoneParticles` (default true); END_ROD x12
intermediate particles behind `shouldSpawnIntermediateParticles` (default true).
`.heard` semantics re-derived from pin source: `audio.heard` is a cumulative
per-sound-id `BTreeMap<String,u32>` incremented in every audio play path
(`horizon-client-render` audio.rs `record_heard`), exposed whole by `ctl status`;
the subtitle-listening bool gates engine notifications, not these increments.
Our server `level.play_sound` broadcasts to the integrated client, which registers
exactly once (proven below, not assumed).

| family | verdict |
|---|---|
| milestone level-up sound | expressible — server `level.play_sound` at the existing milestone branch (same condition as the action-bar line); tested in game |
| milestone/intermediate particles | `blocked(particles_cumulative_readback)` — spawn surface exists (`send_particles`) but `ParticleEngine::made` has no increment site at this pin, so no cumulative ctl readback exists |
| client toggles (`should_play_milestone_sounds` etc.) | not carried (upstream client config; port config is the server file — deviation recorded) |
| action-bar milestone line readback | not claimed — no ctl readback field for action-bar text at this pin (conditional clause) |

**Implementation:** TDD red first (forwarded E0425), then glue in `src/lib.rs`:
`milestone_sound(before, after, config)` pure rule (3 new tests incl re-eat and
configured-milestone edges, 29 to 32; `runtime.rs` byte-unchanged) shared by the
action-bar line and the new server play at the eater's position
(`minecraft:entity.player.levelup`, PLAYERS, 1.0/1.0 — volume/pitch/category match
upstream; the jar plays client-side, the port plays server-side at the same
trigger, deviation recorded). Version 0.2.5 to 0.2.6 (unused; published head 0.2.5).

**In-game proof (offscreen SOUNDS leg):**

```
heard minecraft:entity.player.levelup baseline: 0
heard minecraft:entity.player.levelup after four foods: 0
heard minecraft:entity.player.levelup after fifth food: 1 (baseline 0)
heard levelup delta at milestone: 1
heard minecraft:entity.player.levelup after re-eat: 1
PASS: milestone levelup heard count rose by exactly 1 at the fifth food and a re-eat added none (action-bar line not ctl-readable, not claimed)
```

SELFTEST expects delta 2 and fails naming observed (baseline 0, after 1).
Senior legs green same run (foodbook readout/craft, tooltips, filter/reset,
configreload, default, MODE=control); the tooltip screenshots were re-taken this
run and re-read (vision: blacklist line drawn, control clean — agree). Kept
failures named: one mistyped pin hash in a fits attempt (corrected, FITS_EXIT:2 then
green), one forwarded-as-local launcher attempt (exit 127, re-run local released
green). Logs in `evidence/solcarrot/repin-7ec3f5b/` (`e2e-milestonesounds*.log`).

**Ladder (forwarded first; released launcher 0.2.110 primary logged):** unit 32
passed; clippy 0 warnings; fmt clean; build ×2 byte-identical; check 0.2.6
native-1/7ec3f5b EXIT 0; fits made-for EXIT 0; verify-sdk-package 1/1. Launcher:
forwarded released attempt exit 7 (far-side nightly, logged), local released build
succeeded directly (`native-7ec3f5b-765368bd99bb`, no override); e2e forwarded
attempts per leg EXIT:1, proof legs scoped-local offscreen. Package:
`solcarrot.hmod` **0.2.6, 40784 B, sha256
fd88d5b9bd3b056078b5988ff62bf319912e46a8945d7764bcdc3c350b4cba1b**, 13 entries.
Publishable: **yes** for 0.2.6 (not published by this slice).

| family | verdict |
|---|---|
| milestone sound (levelup, delta exactly 1, re-eat none) | tested (SOUNDS leg + SELFTEST inversion) |
| milestone particles (HEART / HAPPY_VILLAGER) | blocked(particles_cumulative_readback) |
| intermediate END_ROD particles | blocked(particles_cumulative_readback) |
| client milestone toggles | not carried (deviation recorded) |
| attachment-vs-file store trade-off | not ported (unchanged) |

**Changelog for 0.2.6:** Reaching a milestone now plays the vanilla level-up sound
at the eater, matching the jar trigger, volume, pitch and sound category. The
pure milestone-crossing rule is unit-tested including re-eat and configured
milestone edges; the pure runtime is unchanged. Milestone particles stay blocked:
the pin has a particle spawn surface but no cumulative particle readback.

## Next slice

Nothing presentation-shaped remains from slice 1 except the blocked items
recorded above (bespoke screen, particles, hearty/cheap tooltip lines, client
toggles). The next honest slice is a re-verification pass at the next pin: when
the pin moves, re-run the full ladder plus FOODBOOK/SOUNDS/TOOLTIPS/FILTERRESET
legs on the new bytes before anything else. Until then the port is feature-complete
against its gap list except the named blocked symbols: `custom_screen_registrar`,
`particles_cumulative_readback`, `ctl_screen_tooltip_field`.
