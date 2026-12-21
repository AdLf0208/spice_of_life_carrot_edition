# Spice of Life: Carrot Edition — Horizon port

A clean-room Rust port of **Spice of Life: Carrot Edition 1.21.1-1.16.6**
(`Cazsius/Spice-of-Life-Carrot-Edition`, LGPL-2.1) to Horizon / Minecraft Java 26.3.

Every player keeps the set of foods they have eaten. Each configured milestone of unique
foods raises their maximum health by `2 * hearts_per_milestone` — with the defaults
(5/10/15/20/25 foods, 2 hearts each) the fifth food takes a player from 20 to 24 health and
the twenty-fifth to 40. A re-eaten food, a filtered food (below `minimum_food_value`,
blacklisted, or outside a non-empty whitelist) and a consumable that is not food do not
count. The crafted Food Book (book + carrot) opens a readout menu of the foods that count;
`/foodlist size|sync|clear [target]` remains the command form, and a filtered food's tooltip
names why it does not count (`/foodlist tooltip` reports the held stack's line, with its
colour); the tooltip can be switched off with `food_tooltip_enabled`, and reaching
a milestone plays the level-up sound. The history is saved in the world file and
mirrored into the player's own saved attachment; the world file stays the durable record.

## The package (flat SDK layout, mod API 0.2)

```text
solcarrot.hmod          the delivered package (built by `cargo horizon-mod build`)
horizon-mod.toml        the manifest and the only identity: id, version, api, [native] pins
Cargo.toml              one crate; its only dependency is the pinned SDK's API crate
src/lib.rs              the one `impl mod_api::Hooks` — the twelve moments, the health write,
                        the three /foodlist usages
src/config.rs           config/solcarrot.conf through the host's own config service
src/store.rs            the history file in the save's mod data folder and the player's
                        saved attachment
src/runtime.rs          the pure rules (food set, filters, milestones, health maths, the
                        config and history formats) with their unit tests
LICENSE                 LGPL-2.1, the upstream licence
LICENSE-NOTICE.md       licence provenance
tools/e2e.sh            the in-game scenario (needs a launcher-built game; see its header)
notes.md                scope, hook table, deviations, gaps, verification
FINDINGS.md             the upstream behaviour and where it was read
```

There is no `compatibility.json`, `mixins/`, `horizon-mixin.toml`, plan/injection schema or
`rust-toolchain.toml`: Horizon's mod-API merge retired the `.hnmod` container, and none of
them is part of an SDK package.

## Building

The build/test pipeline is hosted (GitHub Actions on the author repo's
`test/github-actions-solcarrot` branch); the workflow runs fmt, tests, clippy,
the package build twice (byte-identical) with `check`/`fits`, and the e2e legs:

```sh
ports/tools/gh-slice.sh prepare solcarrot    # test branch + workflow
ports/tools/gh-slice.sh dispatch solcarrot   # prints the run id
ports/tools/gh-slice.sh mirror solcarrot <run-id>  # logs + delivered .hmod
```

`cargo horizon-mod` fetches the pinned SDK into `.horizon/sdk/` (gitignored, never packed).
`build` packs the `.hmod`; `mirror` deploys the hosted artifact to `solcarrot.hmod` here.

## Licence

LGPL-2.1, the same licence as the original: this port may be redistributed and modified under
it, with the complete corresponding source travelling along — that is what this directory is.
Publishing still needs the campaign maintainer's approval.
