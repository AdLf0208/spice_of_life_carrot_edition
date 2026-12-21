//! Spice of Life: Carrot Edition for Horizon.
//!
//! Ported from Spice of Life: Carrot Edition 1.21.1-1.16.6
//! (`Cazsius/Spice-of-Life-Carrot-Edition`, LGPL-2.1) for Minecraft Java 1.21.1 NeoForge;
//! see `notes.md` and `FINDINGS.md` for the behaviour and its evidence.
//!
//! The pure rules live in [`runtime`] and are unit-tested by `cargo test`; this file is the
//! glue only — the one `impl Hooks`, the per-player state, the max-health write and the three
//! `/foodlist` usages. Twelve moments:
//!
//! - `server_about_to_start`: read `config/solcarrot.conf` (writing the defaults).
//! - `add_server_reload_listeners`: request a config re-read after a server data reload.
//! - `right_click_item`: open the food book readout menu with the book in hand.
//! - `item_tooltip`: append the jar's food tooltip lines (disabled, hearty, cheap).
//! - `server_started`: load the world's history file.
//! - `world_lifecycle`/`server_stopping`: flush it when the world or server closes.
//! - `living_entity_use_item_finish`: record a food when its use ran its time.
//! - `player_tick_post`: keep the max-health modifier in step (respawn, dimension change).
//! - `player_died`: honour `reset_on_death`.
//! - `register_commands`/`run_mod_command`: `/foodlist size|sync|clear [target]`.
//!
//! The jar's content is the food history itself, so nothing is carried: the package has no
//! `assets/` or `data/` and registers no id of its own.

pub mod config;
pub mod runtime;
pub mod store;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use mod_api::{
    self, AddServerReloadListenersEvent, AttributeModifier, AttributeOperation, ClientHost,
    Command, CommandArgumentValue, CommandSource, FileToIdConverter, Flow, GameMode, Hooks, Host,
    HostSide, Identifier, InteractionResult, ItemStack, ItemTooltipEvent,
    LivingEntityUseItemFinishEvent, MenuReplace, ModifierLifetime, PayloadCodec,
    PayloadDecodeError, PayloadId, PayloadReader, PayloadWriter, PlayerDiedEvent,
    PlayerLoggedInEvent, PlayerRef, PlayerTickPostEvent, RegisterCommandsEvent, Registrar,
    RegistrationContext, ReloadApply, ReloadResourceError, RightClickItemEvent, RunModCommandEvent,
    ServerAboutToStartEvent, ServerHost, ServerReloadContext, ServerReloadListener,
    ServerStartedEvent, ServerStoppingEvent, SoundSource, Text, ToClient, WorldLifecycleEvent,
    WorldPhase, payload_schema_leaf,
};

use crate::config::Settings;
use crate::runtime::{
    Command as FoodCommand, Config, FoodHistory, HEALTH_MODIFIER_ID, format_uuid_hex, glob_matches,
    health_modifier_amount, milestones_achieved, progress, should_count,
};

/// The attribute this mod adds to (`MaxHealthHandler.java:21`).
const MAX_HEALTH: &str = "minecraft:max_health";

/// Vanilla's max health, the divisor the health scale uses when the read fails.
const VANILLA_MAX_HEALTH: f32 = 20.0;

/// The item component that makes an item food (`ItemInfo.food`'s source).
const FOOD_COMPONENT: &str = "minecraft:food";

/// The nutrition field inside `minecraft:food`, in half drumsticks.
const NUTRITION: &str = "nutrition";

/// The crafted book item whose use opens the readout menu (`solcarrot:food_book`).
const FOOD_BOOK_ID: &str = "solcarrot:food_book";

/// The vanilla sound played when a milestone is reached (`SoundEvents.PLAYER_LEVELUP`
/// at `FoodTracker.java:49`, volume and pitch 1.0, source PLAYERS).
const MILESTONE_SOUND_ID: &str = "minecraft:entity.player.levelup";

/// One player's unique-food history.
#[derive(Default)]
struct PlayerState {
    history: FoodHistory,
}

/// Everything the hooks share: the settings in force and every loaded history.
#[derive(Default)]
struct Core {
    config: Settings,
    players: BTreeMap<u128, PlayerState>,
    /// Players whose saved attachment owes a write on their next tick.
    pending_writes: BTreeSet<u128>,
    /// Players whose saved attachment was already read this world: the first tick of a
    /// player merges it (the host never gets a `player_logged_in`, only network guests do).
    merged_players: BTreeSet<u128>,
}

/// The session state. `Hooks: Send + Sync`, so it is a `Mutex`, and the macro boxes one
/// `Default` instance for the session, so the state survives across calls.
static CORE: Mutex<Option<Core>> = Mutex::new(None);

/// Client sync (0.2.8): one player's eaten-food ids, server to that
/// player's client. The jar's sync packet, over the pin's typed
/// clientbound payload channel: the server sends the acting player's
/// full history on join, on a newly recorded food, on `/foodlist sync`
/// and after a clear/death-clear; the client applies it wholesale
/// (server-authoritative) so `item_tooltip` draws the eaten variants
/// on a non-integrated (LAN guest) client too.
#[derive(Debug, Clone, PartialEq)]
struct SyncPacket {
    /// The owning player, as 32 hex digits (the store file's spelling).
    player: String,
    /// The eaten food ids, in history (sorted) order.
    foods: Vec<String>,
}

impl PayloadCodec for SyncPacket {
    fn encode(&self, out: &mut PayloadWriter) {
        out.string(&self.player);
        out.var_int(self.foods.len() as i32);
        for food in &self.foods {
            out.string(food);
        }
    }

    fn decode(input: &mut PayloadReader<'_>) -> Result<Self, PayloadDecodeError> {
        let player = input.string()?;
        let count = input.var_int()?;
        if count < 0 {
            return Err(PayloadDecodeError::NegativeLength { length: count });
        }
        let mut foods = Vec::with_capacity(count as usize);
        for _ in 0..count {
            foods.push(input.string()?);
        }
        Ok(Self { player, foods })
    }

    fn schema(_: &mut Vec<std::any::TypeId>) -> u64 {
        payload_schema_leaf("solcarrot:food_sync/1")
    }
}

/// The downlink token handed out by the registrar at `register`.
static SYNC_DOWNLINK: OnceLock<ToClient<SyncPacket>> = OnceLock::new();

/// The packet carrying `uuid`'s history to that player's client.
fn sync_packet_for(uuid: u128, history: &FoodHistory) -> SyncPacket {
    SyncPacket {
        player: format_uuid_hex(uuid),
        foods: history.iter().map(ToOwned::to_owned).collect(),
    }
}

/// Parse the store file's 32-hex-digit uuid spelling.
fn parse_uuid_hex(text: &str) -> Option<u128> {
    if text.len() != 32 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(text, 16).ok()
}

/// Apply one received sync packet: replace the named player's local
/// history wholesale (the server is authoritative, so a stale local
/// extra id disappears). `false` — and no change — for a malformed
/// player field.
fn apply_client_sync(players: &mut BTreeMap<u128, PlayerState>, packet: &SyncPacket) -> bool {
    let Some(uuid) = parse_uuid_hex(&packet.player) else {
        return false;
    };
    players.entry(uuid).or_default().history = FoodHistory::from_ids(packet.foods.iter().cloned());
    true
}

/// Send `player`'s current history to that player's client, when the
/// transport was registered. A peer without the channel just receives
/// nothing (the declaration is `optional()`).
fn send_sync(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(token) = SYNC_DOWNLINK.get() else {
        return;
    };
    let uuid = player.uuid();
    let packet = {
        let guard = core();
        let history = guard
            .as_ref()
            .and_then(|core| core.players.get(&uuid))
            .map(|state| state.history.clone())
            .unwrap_or_default();
        sync_packet_for(uuid, &history)
    };
    let _ = token.send(host, player, &packet);
}

fn core() -> std::sync::MutexGuard<'static, Option<Core>> {
    CORE.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// A server data reload completed its apply phase and the config file must be
/// re-read on the next player tick (the first moment a server host with the
/// config service is in hand; the reload listener's own phases only ever see
/// the datapack view, never the config folder).
static CONFIG_RELOAD_PENDING: AtomicBool = AtomicBool::new(false);

/// Mark that the next server tick must re-read `config/solcarrot.conf`.
fn request_config_reload() {
    CONFIG_RELOAD_PENDING.store(true, Ordering::SeqCst);
}

/// Take the pending reload request, if any: exactly one tick re-reads the file.
fn consume_config_reload_request() -> bool {
    CONFIG_RELOAD_PENDING.swap(false, Ordering::SeqCst)
}

/// Ask for the player's saved attachment to be rewritten from the history on their next tick.
fn request_attachment_write(uuid: u128) {
    let mut guard = core();
    let core = guard.get_or_insert_with(Core::default);
    core.pending_writes.insert(uuid);
}

/// Reconcile a player's saved attachment, on that player's own tick: the pin's attachment
/// store is per online holder, and a ticking player is the one whose state acts.
///
/// The first successful access of a session merges the saved copy with the history (a lost
/// world file leaves the attachment; a lost player-data file leaves the world file) and
/// writes the result back. A pending write replaces the saved copy with the history (a
/// clear must reach it, or the next login would merge the cleared foods back).
fn reconcile_attachment(host: &mut dyn ServerHost, uuid: u128) {
    let (merge_due, pending_write) = {
        let mut guard = core();
        let Some(core) = guard.as_mut() else {
            return;
        };
        let merge_due = !core.merged_players.contains(&uuid);
        let pending_write = core.pending_writes.remove(&uuid);
        (merge_due, pending_write)
    };
    if !merge_due && !pending_write {
        return;
    }
    let history = {
        let guard = core();
        let history = guard
            .as_ref()
            .and_then(|core| core.players.get(&uuid))
            .map(|state| state.history.clone());
        history.unwrap_or_default()
    };
    if !merge_due {
        if store::save_attachment(host, uuid, &history).is_err() {
            request_attachment_write(uuid);
        }
        return;
    }
    // A failed access is retried on the next tick: the holder may not be resolvable yet
    // on the very first tick after a join, and the merge is never lost.
    let Ok(saved) = store::attachment(host, uuid) else {
        if pending_write {
            request_attachment_write(uuid);
        }
        return;
    };
    let merged = match saved {
        Some(saved) => store::merge_histories(&history, &saved),
        None => history.clone(),
    };
    if (merged != history || !merged.is_empty())
        && store::save_attachment(host, uuid, &merged).is_err()
    {
        if pending_write {
            request_attachment_write(uuid);
        }
        return;
    }
    {
        let mut guard = core();
        let core = guard.get_or_insert_with(Core::default);
        core.merged_players.insert(uuid);
    }
    if merged != history {
        core()
            .get_or_insert_with(Core::default)
            .players
            .entry(uuid)
            .or_default()
            .history = merged;
        if let Some(player) = host
            .players()
            .server_players()
            .into_iter()
            .find(|player| player.uuid() == uuid)
        {
            // The join sync ran before this merge; a guest's client learns the
            // attachment-only foods now instead of at its next history change.
            send_sync(host, player);
        }
    }
}

/// The listener's registered name.
fn config_reload_listener_id() -> Option<Identifier> {
    Identifier::parse("solcarrot:config_reload").ok()
}

/// The reload listener: its prepare phase reads no datapack files (the preset
/// is the config file, which the pack view cannot see), and its apply phase
/// only records the request the tick hook consumes.
struct ConfigReloadListener;

impl ServerReloadListener for ConfigReloadListener {
    fn prepare(
        &self,
        _context: &ServerReloadContext,
    ) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        Ok(<dyn ReloadApply>::new(request_config_reload))
    }
}

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    /// Declare the clientbound sync channel (0.2.8): one typed
    /// `SyncPacket` per player, applied on the client by the handler
    /// below. `optional()` — a peer without the channel receives
    /// nothing and the server probe stays authoritative.
    fn register(&self, r: &mut dyn Registrar, _context: &RegistrationContext) {
        let mut payloads = r.payload_handlers();
        let mut view = payloads.registrar("1");
        let _ = &mut view;
        let token = view.optional().play_to_client_typed::<SyncPacket>(
            PayloadId("solcarrot:food_sync".to_owned()),
            |packet, _context| {
                let mut guard = core();
                let core = guard.get_or_insert_with(Core::default);
                apply_client_sync(&mut core.players, &packet);
                Ok(())
            },
        );
        let _ = SYNC_DOWNLINK.set(token);
    }

    /// A player joined: sync their history to their client at once, so
    /// a LAN guest's tooltips draw the eaten variants from the first
    /// hover. Their saved attachment is merged on their first tick (the
    /// store is per online holder, and a tick is where the player acts).
    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        if let Some(player) = host
            .players()
            .server_players()
            .into_iter()
            .find(|player| player.uuid() == event.player)
        {
            send_sync(host, player);
        }
    }

    /// Before the server opens anything: read or create `config/solcarrot.conf`.
    fn server_about_to_start(
        &self,
        host: &mut dyn ServerHost,
        _event: &mut ServerAboutToStartEvent,
    ) {
        let config = config::load(&*host);
        let mut guard = core();
        guard.get_or_insert_with(Core::default).config = config;
    }

    /// The worlds are open and the tick loop has not run: load this world's history file.
    fn server_started(&self, host: &mut dyn ServerHost, _event: &mut ServerStartedEvent) {
        let players = store::load(&*host);
        let mut guard = core();
        let core = guard.get_or_insert_with(Core::default);
        core.players.clear();
        core.players.extend(
            players
                .into_iter()
                .map(|(uuid, history)| (uuid, PlayerState { history })),
        );
    }

    /// A world closed (finally, or with a failed save): flush the history file.
    fn world_lifecycle(&self, host: &mut dyn ServerHost, event: &mut WorldLifecycleEvent<'_>) {
        match event.phase {
            WorldPhase::WorldCloseFinal | WorldPhase::WorldCloseFailed => {
                let mut guard = core();
                let Some(core) = guard.as_mut() else {
                    return;
                };
                save(&*host, core);
                core.players.clear();
                core.pending_writes.clear();
                core.merged_players.clear();
            }
            WorldPhase::WorldOpenFailed => {
                let mut guard = core();
                if let Some(core) = guard.as_mut() {
                    core.players.clear();
                    core.pending_writes.clear();
                    core.merged_players.clear();
                }
            }
            _ => {}
        }
    }

    /// The server begins teardown: flush the history file (the worlds are still open).
    fn server_stopping(&self, host: &mut dyn ServerHost, _event: &mut ServerStoppingEvent) {
        let mut guard = core();
        let Some(core) = guard.as_mut() else {
            return;
        };
        save(&*host, core);
    }

    /// A use ran its time (`LivingEntityUseItemEvent.Finish`): the moment upstream's
    /// `FoodList` records a food. A use released early never fires it, so it is not counted.
    fn living_entity_use_item_finish(
        &self,
        host: HostSide<'_>,
        event: &mut LivingEntityUseItemFinishEvent<'_>,
    ) {
        // Fired on both sides; only the server writes the history.
        let HostSide::Server(host) = host else {
            return;
        };
        record_food(host, event.stack);
    }

    /// The end of a player's tick: keep the max-health modifier in step with the history (a
    /// respawn or a dimension change re-applies it here).
    fn player_tick_post(&self, host: HostSide<'_>, event: &mut PlayerTickPostEvent) {
        let HostSide::Server(host) = host else {
            return;
        };
        if consume_config_reload_request() {
            let fresh = config::load(&*host);
            core().get_or_insert_with(Core::default).config = fresh;
        }
        reconcile_attachment(host, event.player.uuid());
        let config = config_snapshot().unwrap_or_default().config;
        apply_health(host, event.player, &config);
    }

    /// A player died: upstream clears the list when `resetOnDeath` is on.
    fn player_died(&self, host: &mut dyn ServerHost, event: &mut PlayerDiedEvent<'_>) {
        let cleared = {
            let mut guard = core();
            let Some(core) = guard.as_mut() else {
                return;
            };
            if !core.config.config.reset_on_death {
                return;
            }
            if let Some(state) = core.players.get_mut(&event.player) {
                state.history.clear();
            }
            save(&*host, core);
            true
        };
        if cleared
            && let Some(player) = host
                .players()
                .server_players()
                .into_iter()
                .find(|player| player.uuid() == event.player)
        {
            send_sync(host, player);
        }
        if cleared {
            // The clear reaches the saved attachment on the player's next tick too.
            request_attachment_write(event.player);
        }
    }

    /// Register the config reload listener: every server data load (world
    /// open, `/reload`, datapack changes) re-reads `config/solcarrot.conf` on
    /// the next tick, so an edited file applies without a restart.
    fn add_server_reload_listeners(
        &self,
        _host: &dyn Host,
        event: &mut AddServerReloadListenersEvent<'_>,
    ) {
        let Some(id) = config_reload_listener_id() else {
            return;
        };
        let Ok(converter) = FileToIdConverter::json("solcarrot") else {
            return;
        };
        let _ = event
            .listeners
            .add_listener(id, converter, Arc::new(ConfigReloadListener));
    }

    /// Right-clicking with the food book in hand opens its readout menu (the jar's
    /// client GUI, `FoodBookScreen`): a chest menu whose title carries the counted
    /// total and next milestone and whose slots carry one stack per counted food.
    /// The pin has no registrar for a mod-owned screen class, so the menu is the
    /// readout surface; clicks move nothing (the SDK hears them, the stacks stay).
    fn right_click_item(&self, host: HostSide<'_>, event: &mut RightClickItemEvent<'_>) -> Flow {
        let HostSide::Server(host) = host else {
            return Flow::Continue;
        };
        if event.click.stack.item().id(&*host) != FOOD_BOOK_ID {
            return Flow::Continue;
        }
        let uuid = event.click.player;
        let (ids, count, config) = {
            let guard = core();
            let Some(core) = guard.as_ref() else {
                return Flow::Continue;
            };
            (
                counted_ids_in(core, &*host, uuid),
                counted_in(core, &*host, uuid),
                core.config.config.clone(),
            )
        };
        let progress = progress(count, &config);
        let title = match (progress.has_reached_max, progress.next_milestone) {
            (true, _) => {
                format!("Food Book: {count} unique foods tasted, every milestone reached")
            }
            (false, Some(next)) => format!(
                "Food Book: {count} unique foods tasted, next milestone at {next} ({} to go)",
                progress.foods_until_next.unwrap_or(0)
            ),
            (false, None) => format!("Food Book: {count} unique foods tasted"),
        };
        let rows = u8::try_from(ids.len().div_ceil(9)).unwrap_or(6).clamp(1, 6);
        let items: Vec<Option<ItemStack>> = ids
            .iter()
            .take(54)
            .filter_map(|id| {
                host.item_key(&Identifier::parse(id).ok()?)
                    .map(ItemStack::of)
            })
            .map(Some)
            .collect();
        if host
            .open_menu(
                uuid,
                rows,
                Text::literal(title),
                items,
                MenuReplace::CloseFirst,
            )
            .is_ok_and(|window| window.is_some())
        {
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    /// A food stack's tooltip carries the jar's lines (`TooltipHandler`): the
    /// disabled, hearty or cheap line for the stack, with an eaten variant
    /// first where upstream adds one. Eating state is read from the shared
    /// history: an integrated game populates it directly, and a
    /// non-integrated client receives it over the sync packet (0.2.8:
    /// on join, on each newly recorded food, and on `/foodlist sync`),
    /// so its drawn eaten variants follow the server's history while
    /// the server probe stays authoritative.
    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        let id = event.stack.item().id(host);
        // Only foods carry a line; a stack with no food component is skipped.
        let Some(nutrition) = nutrition_of(host, &id) else {
            return;
        };
        let settings = config_snapshot().unwrap_or_else(|| config::load(host));
        let guard = core();
        let eaten = guard.as_ref().is_some_and(|core| {
            core.players
                .get(&event.player)
                .is_some_and(|state| state.history.contains(&id))
        });
        for line in tooltip_lines(&id, Some(nutrition), eaten, &settings) {
            event.lines.push((tooltip_text(line), u32::MAX));
        }
    }

    /// Declare `/foodlist size|sync|clear [target]` (`FoodListCommand.java:49-55`)
    /// and the `tooltip` probe usage below.
    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        for usage in [
            "foodlist size [target:player]",
            "foodlist sync [target:player]",
            "foodlist tooltip",
        ] {
            event.commands.push(Command::new(usage));
        }
        event
            .commands
            .push(Command::op("foodlist clear [target:player]", 2));
    }

    /// Run one of them. The dispatcher has already parsed the usage and resolved the target,
    /// so this reads typed values instead of a line; the acting player's state is swapped
    /// in, so a self-targeted health change applies immediately.
    fn run_mod_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RunModCommandEvent<'_>,
    ) -> Flow {
        let sender = match event.source {
            CommandSource::Player { player, .. } => Some(*player),
            _ => None,
        };
        // A command that reads the history first reconciles the sender's saved copy: the
        // sender's state is the one acting here, so this is the reliable second moment
        // (the first tick of a join is the other).
        if let Some(sender) = sender {
            reconcile_attachment(&mut *host, sender.uuid());
        }
        // The tooltip probe: report the held stack's tooltip lines (the same
        // rule the client hook appends), or the none marker. There is no ctl
        // readback field for a hovered tooltip's text at this pin (measured), so
        // this is the parsed route; the drawn line itself is proven by screenshot.
        if event.command.literals.len() == 2
            && event.command.literals[0] == "foodlist"
            && event.command.literals[1] == "tooltip"
        {
            let Some(player) = sender else {
                let _ = host
                    .commands()
                    .feedback(Text::literal("A player, or a player target, is needed"));
                return Flow::Cancel;
            };
            let reply = held_tooltip_line(&*host, player);
            let _ = host.commands().feedback(Text::literal(reply));
            return Flow::Cancel;
        }
        let Some((command, target)) =
            requested(&event.command.literals, event.command.argument("target"))
        else {
            return Flow::Continue;
        };
        let permission = match event.source {
            CommandSource::Player { permission, .. } => Some(*permission),
            _ => None,
        };
        let Some(target) = target.or(sender) else {
            let _ = host
                .commands()
                .feedback(Text::literal("A player, or a player target, is needed"));
            return Flow::Cancel;
        };
        // Another player's food history is their own: `size` names only the sender's own state,
        // or any player when the console (a non-player source) runs it. `sync` and `clear` already
        // only act on the sender's own state; this closes the one read that could name anyone.
        let is_self = sender.map(PlayerRef::uuid) == Some(target.uuid());
        if !may_query_other(is_self, permission) {
            let _ = host
                .commands()
                .feedback(Text::literal("You may only check your own food list."));
            return Flow::Cancel;
        }
        let uuid = target.uuid();
        match command {
            FoodCommand::Size(_) => {
                let (count, config) = counted(&*host, uuid);
                let progress = progress(count, &config);
                let name = target
                    .name(&*host)
                    .unwrap_or_else(|| format!("player {}", format_uuid_hex(uuid)));
                let mut lines = vec![format!("{name}: {count} unique foods eaten")];
                match (progress.has_reached_max, progress.next_milestone) {
                    (true, _) => lines.push("Every milestone has been reached".to_owned()),
                    (false, Some(next)) => lines.push(format!(
                        "Next milestone at {next} foods ({} to go)",
                        progress.foods_until_next.unwrap_or(0)
                    )),
                    (false, None) => {}
                }
                for line in lines {
                    let _ = host.commands().feedback(Text::literal(line));
                }
            }
            FoodCommand::Sync(_) => {
                if sender.map(PlayerRef::uuid) == Some(uuid) {
                    let (_, config) = counted(&*host, uuid);
                    apply_health(&mut *host, target, &config);
                    send_sync(&mut *host, target);
                }
                let _ = host
                    .commands()
                    .feedback(Text::literal("Food list synced".to_owned()));
            }
            FoodCommand::Clear(_) => {
                let config = {
                    let mut guard = core();
                    let core = guard.get_or_insert_with(Core::default);
                    if let Some(state) = core.players.get_mut(&uuid) {
                        state.history.clear();
                    }
                    save(&*host, core);
                    core.config.config.clone()
                };
                // The cleared history must reach the saved attachment (next tick of the
                // target), or the next login would merge the cleared foods back.
                request_attachment_write(uuid);
                if sender.map(PlayerRef::uuid) == Some(uuid) {
                    apply_health(&mut *host, target, &config);
                }
                send_sync(&mut *host, target);
                let _ = host
                    .commands()
                    .feedback(Text::literal("Food list cleared".to_owned()));
                if sender.map(PlayerRef::uuid) != Some(uuid) {
                    let _ = target.tell(&mut *host, Text::literal("Your food list was cleared"));
                }
            }
            FoodCommand::Unknown => return Flow::Continue,
        }
        Flow::Cancel
    }
}

/// Whether a source may read `target`'s food history: the player themselves, or a non-player
/// source (the console, a command block, a function) — never one player asking about another.
fn may_query_other(is_self: bool, permission: Option<mod_api::PermissionLevel>) -> bool {
    is_self || permission.is_none()
}

/// The `/foodlist` usage the dispatcher parsed, with its typed target: the variant names the
/// subcommand (the runtime's own vocabulary) and the target is the resolved `player` argument.
/// `None` for a line this mod does not serve.
fn requested(
    literals: &[String],
    target: Option<&CommandArgumentValue>,
) -> Option<(FoodCommand, Option<PlayerRef>)> {
    let [root, sub] = literals else {
        return None;
    };
    if root != "foodlist" {
        return None;
    }
    let target = match target {
        Some(CommandArgumentValue::Player(player)) => Some(*player),
        Some(_) => return None,
        None => None,
    };
    let command = match sub.as_str() {
        "size" => FoodCommand::Size(None),
        "sync" => FoodCommand::Sync(None),
        "clear" => FoodCommand::Clear(None),
        _ => return None,
    };
    Some((command, target))
}

/// The settings in force, or `None` before the server start read them.
fn config_snapshot() -> Option<Settings> {
    core().as_ref().map(|core| core.config.clone())
}

/// The nutrition (half drumsticks) of an item id, `None` for anything that is not a food.
fn nutrition_of(host: &dyn Host, id: &str) -> Option<i32> {
    let key = host.item_key(&Identifier::parse(id).ok()?)?;
    let food = host.item_default_component(key, FOOD_COMPONENT)?;
    match food.get(NUTRITION)? {
        mod_api::Tag::Int(nutrition) => Some(*nutrition),
        mod_api::Tag::Long(nutrition) => i32::try_from(*nutrition).ok(),
        mod_api::Tag::Double(bits) => Some(f64::from_bits(*bits) as i32),
        _ => None,
    }
}

/// Record one finished food for the acting player, save the file and answer the milestone
/// line.
///
/// The hook fires for every player of the world with that player's state swapped in, so the
/// acting player is the eater. It also fires for potions, spyglasses and mods' items: a stack
/// without a `minecraft:food` component is not a food and is skipped.
fn record_food(host: &mut dyn ServerHost, stack: &ItemStack) {
    let acting = host.players().acting_player();
    let Some(player) = acting else {
        return;
    };
    let uuid = player.uuid();
    let item = stack.item().id(&*host);
    let Some(nutrition) = nutrition_of(&*host, &item) else {
        return;
    };
    let config = config_snapshot().unwrap_or_default().config;
    if config.limit_progression_to_survival && player.game_mode(&*host) == Some(GameMode::Creative)
    {
        return;
    }
    let (message, milestone, newly_added, history) = {
        let mut guard = core();
        let core = guard.get_or_insert_with(Core::default);
        let before = counted_in(core, &*host, uuid);
        let added = {
            let state = core.players.entry(uuid).or_default();
            state.history.record(&item, nutrition, &config)
        };
        let after = counted_in(core, &*host, uuid);
        if !added.newly_added {
            (None, false, false, FoodHistory::default())
        } else {
            save(&*host, core);
            let milestone = milestone_sound(before, after, &config);
            let reached = milestones_achieved(after, &config);
            let state = core.players.get(&uuid);
            let history = state.map(|state| state.history.clone()).unwrap_or_default();
            (
                milestone.then(|| {
                    format!(
                        "Milestone {reached} reached: {after} foods eaten (+{} hearts)",
                        config.hearts_per_milestone
                    )
                }),
                milestone,
                true,
                history,
            )
        }
    };
    if let Some(message) = message {
        let _ = player.action_bar(&mut *host, Text::literal(message));
    }
    if milestone {
        // The jar's level-up ding at the milestone (FoodTracker.java:44-52). The
        // jar plays it client-side; here the server plays it at the eater, which
        // broadcasts to nearby players including the eater.
        if let (Some(level), Some(at)) = (
            host.level(host.dimension()),
            player.entity().position(&*host),
        ) {
            let _ = level.play_sound(host, MILESTONE_SOUND_ID, at, SoundSource::Players, 1.0, 1.0);
        }
    }
    apply_health(host, player, &config);
    if newly_added {
        // The eater is the acting player in this hook, so the saved copy is written now;
        // a refused write is retried on the player's next tick.
        if store::save_attachment(&mut *host, uuid, &history).is_err() {
            request_attachment_write(uuid);
        }
        // 0.2.8: the eater's client learns the new history at once, so
        // its drawn tooltip flips to the eaten variant (LAN guest too).
        send_sync(host, player);
    }
}

/// The stored counted-food total and the active settings.
fn counted(host: &dyn Host, uuid: u128) -> (usize, Config) {
    let guard = core();
    let Some(core) = guard.as_ref() else {
        return (0, Config::default());
    };
    (counted_in(core, host, uuid), core.config.config.clone())
}

/// The jar's disabled-by-blacklist tooltip line (`tooltip.solcarrot.disabled.blacklist`).
const TOOLTIP_BLACKLIST_LINE: &str =
    "This food is in the blacklist and thus cannot improve your health.";

/// The jar's disabled-by-whitelist tooltip line (`tooltip.solcarrot.disabled.whitelist`).
const TOOLTIP_WHITELIST_LINE: &str =
    "This food is not in the whitelist and thus cannot improve your health.";

/// The jar's disabled-eaten line (`tooltip.solcarrot.disabled.eaten`), drawn
/// ahead of the disabled line when a disabled food was already eaten.
const TOOLTIP_DISABLED_EATEN_LINE: &str = "Eaten: No noticeable effect";

/// The jar's hearty-eaten line (`tooltip.solcarrot.hearty.eaten`).
const TOOLTIP_HEARTY_EATEN_LINE: &str = "Eaten: Assisted in adding hearts";

/// The jar's hearty-not-eaten line (`tooltip.solcarrot.hearty.not_eaten`).
const TOOLTIP_HEARTY_NOT_EATEN_LINE: &str = "Not yet eaten! What does it taste like?";

/// The jar's cheap line (`tooltip.solcarrot.cheap`).
const TOOLTIP_CHEAP_LINE: &str = "This food is not nourishing enough to improve your health.";

/// The jar's cheap-eaten line (`tooltip.solcarrot.cheap.eaten`), drawn ahead
/// of the cheap line when a cheap food was already eaten.
const TOOLTIP_CHEAP_EATEN_LINE: &str = "Eaten: No noticeable effect";

/// The tooltip line naming why `id` cannot count under the filter lists, or `None`
/// when the lists do not disable it. Precedence mirrors `should_count`: a non-empty
/// whitelist decides alone (the blacklist is ignored there); with no whitelist the
/// blacklist decides. Nutrition plays no part in either disabled line.
fn disabled_tooltip(id: &str, config: &Config) -> Option<&'static str> {
    if config.whitelist.is_empty() {
        config
            .blacklist
            .iter()
            .any(|pattern| glob_matches(pattern, id))
            .then_some(TOOLTIP_BLACKLIST_LINE)
    } else if config.whitelist.iter().any(|p| glob_matches(p, id)) {
        None
    } else {
        Some(TOOLTIP_WHITELIST_LINE)
    }
}

/// A tooltip line's colour, from the jar's `TooltipHandler.java:40-54`
/// (`Component` styles): the eaten variants and the cheap/disabled lines are
/// darker than the plain ones. The names are vanilla's chat-format colour names.
#[expect(
    clippy::enum_variant_names,
    reason = "the jar's colours are vanilla's dark_* chat colours; the prefix is the meaning"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineColor {
    DarkRed,
    DarkGray,
    DarkGreen,
    DarkAqua,
}

impl LineColor {
    /// The vanilla chat-format name `TextStyle.color` takes.
    fn name(self) -> &'static str {
        match self {
            Self::DarkRed => "dark_red",
            Self::DarkGray => "dark_gray",
            Self::DarkGreen => "dark_green",
            Self::DarkAqua => "dark_aqua",
        }
    }
}

/// One tooltip line: its text and the jar's colour for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TooltipLine {
    text: &'static str,
    color: LineColor,
}

/// The drawn form of one line: literal text carrying the jar's colour.
fn tooltip_text(line: TooltipLine) -> Text {
    // TextStyle is #[non_exhaustive] outside its crate: start from the
    // default and set the one field this mod styles.
    let mut style = mod_api::text::TextStyle::default();
    let color = line.color.name();
    style.color = Some(color.to_owned());
    Text::literal(line.text).with_style(style)
}

/// The probe's spelling of a line set: each line as `<text> [<colour>]`,
/// joined with `|`, or the none marker. It is the same rule the client hook
/// draws, so the parsed probe and the screenshot can be compared line by line.
fn format_tooltip_lines(lines: &[TooltipLine]) -> String {
    if lines.is_empty() {
        return "Food Book tooltip: none".to_owned();
    }
    lines
        .iter()
        .map(|line| format!("{} [{}]", line.text, line.color.name()))
        .collect::<Vec<_>>()
        .join("|")
}

/// The jar's full tooltip line set for one food (`TooltipHandler` branch
/// order): a disabled food takes its eaten variant (when eaten) plus the
/// blacklist or whitelist line; an allowed hearty food (nutrition at or
/// above the configured minimum) takes the hearty eaten/not-eaten line; an
/// allowed cheap food takes its eaten variant (when eaten) plus the cheap
/// line. A non-food (`nutrition` is `None`) carries no lines, and the
/// upstream enable toggle hides every line when it is off.
fn tooltip_lines(
    id: &str,
    nutrition: Option<i32>,
    eaten: bool,
    settings: &Settings,
) -> Vec<TooltipLine> {
    if !settings.food_tooltip_enabled {
        return Vec::new();
    }
    let config = &settings.config;
    let Some(nutrition) = nutrition else {
        return Vec::new();
    };
    if let Some(line) = disabled_tooltip(id, config) {
        let mut lines = Vec::new();
        if eaten {
            lines.push(TooltipLine {
                text: TOOLTIP_DISABLED_EATEN_LINE,
                color: LineColor::DarkRed,
            });
        }
        lines.push(TooltipLine {
            text: line,
            color: LineColor::DarkGray,
        });
        return lines;
    }
    if nutrition >= config.minimum_food_value {
        return vec![if eaten {
            TooltipLine {
                text: TOOLTIP_HEARTY_EATEN_LINE,
                color: LineColor::DarkGreen,
            }
        } else {
            TooltipLine {
                text: TOOLTIP_HEARTY_NOT_EATEN_LINE,
                color: LineColor::DarkAqua,
            }
        }];
    }
    let mut lines = Vec::new();
    if eaten {
        lines.push(TooltipLine {
            text: TOOLTIP_CHEAP_EATEN_LINE,
            color: LineColor::DarkRed,
        });
    }
    lines.push(TooltipLine {
        text: TOOLTIP_CHEAP_LINE,
        color: LineColor::DarkGray,
    });
    lines
}

/// The probe usage's answer for a player's main-hand stack: its tooltip
/// lines joined with `|`, or the none marker (also for a non-food or empty
/// hand).
fn held_tooltip_line(host: &dyn ServerHost, player: PlayerRef) -> String {
    let none = || "Food Book tooltip: none".to_owned();
    let Some(slot) = player
        .selected_slot(host)
        .and_then(|selected| u32::try_from(selected).ok())
    else {
        return none();
    };
    let Some(stack) = player.inventory_slots(host).and_then(|slots| {
        slots
            .into_iter()
            .find(|(at, _)| *at == slot)
            .map(|(_, s)| s)
    }) else {
        return none();
    };
    let id = stack.item().id(host);
    let nutrition = nutrition_of(host, &id);
    let settings = config_snapshot().unwrap_or_default();
    let uuid = player.uuid();
    let guard = core();
    let eaten = guard.as_ref().is_some_and(|core| {
        core.players
            .get(&uuid)
            .is_some_and(|state| state.history.contains(&id))
    });
    format_tooltip_lines(&tooltip_lines(&id, nutrition, eaten, &settings))
}

/// Whether the counted total crossing from `before` to `after` reaches a new
/// milestone: the one condition the action-bar line and the level-up sound share
/// (a re-eat leaves the count unchanged, so it never fires).
fn milestone_sound(before: usize, after: usize, config: &Config) -> bool {
    milestones_achieved(after, config) > milestones_achieved(before, config)
}

/// The counted food ids of a history under `config`, sorted and deduplicated: the
/// list twin of the runtime's `counted_foods` count, for the food book menu's slots.
/// The runtime itself stays byte-identical, so the filtering lives here in the glue.
fn counted_food_ids<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    nutrition_of: impl Fn(&str) -> Option<i32>,
    config: &Config,
) -> Vec<String> {
    let mut counted: Vec<String> = ids
        .into_iter()
        .filter(|id| nutrition_of(id).is_some_and(|n| should_count(id, n, config)))
        .map(str::to_owned)
        .collect();
    counted.sort();
    counted.dedup();
    counted
}

/// The same list against an already locked core (a hook that also writes must not lock
/// twice).
fn counted_ids_in(core: &Core, host: &dyn Host, uuid: u128) -> Vec<String> {
    core.players.get(&uuid).map_or_else(Vec::new, |state| {
        counted_food_ids(
            state.history.iter(),
            |id| nutrition_of(host, id),
            &core.config.config,
        )
    })
}

/// The same count against an already locked core (a hook that also writes must not lock
/// twice).
fn counted_in(core: &Core, host: &dyn Host, uuid: u128) -> usize {
    core.players.get(&uuid).map_or(0, |state| {
        state
            .history
            .counted(|id| nutrition_of(host, id), &core.config.config)
    })
}

/// Apply (or update) this mod's max-health modifier and scale current health by the ratio of
/// the new maximum to the old, as upstream's `MaxHealthHandler` does.
///
/// The modifier is transient: the history file is authoritative and the next tick after a
/// respawn or a dimension change reapplies it, so nothing is saved twice.
fn apply_health(host: &mut dyn ServerHost, player: PlayerRef, config: &Config) {
    let (count, _) = counted(&*host, player.uuid());
    let desired = f64::from(health_modifier_amount(count, config));
    let Ok(identifier) = Identifier::parse(HEALTH_MODIFIER_ID) else {
        return;
    };
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    let current = living
        .attribute_modifiers(&*host, MAX_HEALTH)
        .unwrap_or_default()
        .into_iter()
        .find(|modifier| modifier.id == identifier)
        .map_or(0.0, |modifier| modifier.amount);
    if (current - desired).abs() < f64::EPSILON {
        return;
    }
    let old_max = living.max_health(&*host).unwrap_or(VANILLA_MAX_HEALTH);
    let old_health = living.health(&*host).unwrap_or(old_max);
    let modifier = AttributeModifier::new(identifier, desired, AttributeOperation::AddValue);
    if !living.replace_attribute_modifier(
        &mut *host,
        MAX_HEALTH,
        modifier,
        ModifierLifetime::Transient,
    ) {
        return;
    }
    let new_max = living.max_health(&*host).unwrap_or(old_max);
    let new_health = if old_max > 0.0 {
        old_health * new_max / old_max
    } else {
        old_health
    };
    let _ = living.set_health(&mut *host, new_health.clamp(0.0, new_max));
}

/// Write the history file with every non-empty player's foods.
fn save(host: &dyn ServerHost, core: &Core) {
    let players: BTreeMap<u128, FoodHistory> = core
        .players
        .iter()
        .filter(|(_, state)| !state.history.is_empty())
        .map(|(uuid, state)| (*uuid, state.history.clone()))
        .collect();
    store::save(host, &players);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn texts(lines: &[TooltipLine]) -> Vec<&'static str> {
        lines.iter().map(|line| line.text).collect()
    }

    fn settings(config: Config) -> Settings {
        Settings {
            config,
            ..Settings::default()
        }
    }

    #[test]
    fn the_three_usages_map_to_their_variants() {
        assert_eq!(
            requested(&words("foodlist size"), None).map(|(command, _)| command),
            Some(FoodCommand::Size(None))
        );
        assert_eq!(
            requested(&words("foodlist sync"), None).map(|(command, _)| command),
            Some(FoodCommand::Sync(None))
        );
        assert_eq!(
            requested(&words("foodlist clear"), None).map(|(command, _)| command),
            Some(FoodCommand::Clear(None))
        );
        assert_eq!(
            requested(&words("foodlist size"), None).map(|(_, target)| target),
            Some(None)
        );
    }

    #[test]
    fn other_lines_are_left_to_the_game() {
        for line in [
            "",
            "foodlist",
            "foodlist nope",
            "foodlist size extra",
            "food list size",
            "list",
        ] {
            assert_eq!(requested(&words(line), None), None, "{line}");
        }
    }

    #[test]
    fn an_argument_that_is_not_a_player_is_refused() {
        let argument = CommandArgumentValue::String("Alex".to_owned());
        assert_eq!(requested(&words("foodlist size"), Some(&argument)), None);
    }

    #[test]
    fn a_reload_request_is_consumed_exactly_once() {
        request_config_reload();
        assert!(
            consume_config_reload_request(),
            "the first tick after a reload applies the new config"
        );
        assert!(
            !consume_config_reload_request(),
            "later ticks do not re-read the config file"
        );
    }

    #[test]
    fn the_reload_listener_has_a_namespaced_id() {
        assert_eq!(
            config_reload_listener_id().map(|id| id.to_string()),
            Some("solcarrot:config_reload".to_owned())
        );
    }

    #[test]
    fn another_players_history_is_not_a_players_to_read() {
        use mod_api::PermissionLevel::{Admins, All, Gamemasters, Moderators, Owners};
        assert!(
            may_query_other(true, Some(All)),
            "your own history is yours"
        );
        for level in [All, Moderators, Gamemasters, Admins, Owners] {
            assert!(
                !may_query_other(false, Some(level)),
                "no player's command level reads another player's history"
            );
        }
        assert!(may_query_other(false, None), "the console may");
    }

    #[test]
    fn counted_food_ids_filters_and_sorts() {
        let config = Config {
            blacklist: vec!["minecraft:apple".to_owned()],
            minimum_food_value: 4,
            ..Config::default()
        };
        let nutrition = |id: &str| match id {
            "minecraft:apple" => Some(4),
            "minecraft:bread" => Some(5),
            "minecraft:carrot" => Some(3),
            "minecraft:baked_potato" => Some(5),
            _ => None,
        };
        let ids = counted_food_ids(
            [
                "minecraft:carrot",
                "minecraft:apple",
                "minecraft:bread",
                "minecraft:baked_potato",
                "gone:stew",
            ],
            nutrition,
            &config,
        );
        assert_eq!(ids, vec!["minecraft:baked_potato", "minecraft:bread"]);
    }

    #[test]
    fn counted_food_ids_whitelist_overrides_blacklist() {
        let config = Config {
            blacklist: vec!["minecraft:carrot".to_owned()],
            whitelist: vec!["minecraft:carrot".to_owned()],
            ..Config::default()
        };
        let ids = counted_food_ids(
            ["minecraft:carrot", "minecraft:bread"],
            |_| Some(5),
            &config,
        );
        assert_eq!(ids, vec!["minecraft:carrot"]);
    }

    #[test]
    fn counted_food_ids_floor_still_applies_under_a_whitelist() {
        let config = Config {
            whitelist: vec!["minecraft:carrot".to_owned(), "minecraft:bread".to_owned()],
            minimum_food_value: 4,
            ..Config::default()
        };
        let ids = counted_food_ids(
            ["minecraft:carrot", "minecraft:bread"],
            |id| match id {
                "minecraft:carrot" => Some(3),
                _ => Some(5),
            },
            &config,
        );
        assert_eq!(ids, vec!["minecraft:bread"]);
    }

    #[test]
    fn tooltip_line_names_the_blacklist() {
        let config = Config {
            blacklist: vec!["minecraft:apple".to_owned()],
            ..Config::default()
        };
        assert_eq!(
            disabled_tooltip("minecraft:apple", &config),
            Some("This food is in the blacklist and thus cannot improve your health.")
        );
        assert_eq!(disabled_tooltip("minecraft:bread", &config), None);
    }

    #[test]
    fn tooltip_line_whitelist_miss_and_override() {
        let config = Config {
            blacklist: vec!["minecraft:carrot".to_owned()],
            whitelist: vec!["minecraft:carrot".to_owned()],
            ..Config::default()
        };
        // Whitelisted wins over the blacklist, as in counting.
        assert_eq!(disabled_tooltip("minecraft:carrot", &config), None);
        assert_eq!(
            disabled_tooltip("minecraft:bread", &config),
            Some("This food is not in the whitelist and thus cannot improve your health.")
        );
    }

    #[test]
    fn tooltip_line_blacklist_glob_matches() {
        let config = Config {
            blacklist: vec!["minecraft:*".to_owned()],
            ..Config::default()
        };
        assert_eq!(
            disabled_tooltip("minecraft:apple", &config),
            Some("This food is in the blacklist and thus cannot improve your health.")
        );
        assert_eq!(disabled_tooltip("other:apple", &config), None);
    }

    #[test]
    fn tooltip_lines_hearty_eaten_and_not_eaten() {
        let settings = Settings::default();
        assert_eq!(
            texts(&tooltip_lines("minecraft:bread", Some(5), false, &settings)),
            vec!["Not yet eaten! What does it taste like?"]
        );
        assert_eq!(
            texts(&tooltip_lines("minecraft:bread", Some(5), true, &settings)),
            vec!["Eaten: Assisted in adding hearts"]
        );
    }

    #[test]
    fn tooltip_lines_cheap_eaten_and_not_eaten() {
        let settings = settings(Config {
            minimum_food_value: 4,
            ..Config::default()
        });
        assert_eq!(
            texts(&tooltip_lines(
                "minecraft:carrot",
                Some(3),
                false,
                &settings
            )),
            vec!["This food is not nourishing enough to improve your health."]
        );
        assert_eq!(
            texts(&tooltip_lines("minecraft:carrot", Some(3), true, &settings)),
            vec![
                "Eaten: No noticeable effect",
                "This food is not nourishing enough to improve your health."
            ]
        );
    }

    #[test]
    fn tooltip_lines_disabled_eaten_prepends() {
        let blacklisted = settings(Config {
            blacklist: vec!["minecraft:apple".to_owned()],
            ..Config::default()
        });
        assert_eq!(
            texts(&tooltip_lines(
                "minecraft:apple",
                Some(4),
                false,
                &blacklisted
            )),
            vec!["This food is in the blacklist and thus cannot improve your health."]
        );
        assert_eq!(
            texts(&tooltip_lines(
                "minecraft:apple",
                Some(4),
                true,
                &blacklisted
            )),
            vec![
                "Eaten: No noticeable effect",
                "This food is in the blacklist and thus cannot improve your health."
            ]
        );
        let whitelisted = settings(Config {
            whitelist: vec!["minecraft:carrot".to_owned()],
            ..Config::default()
        });
        assert_eq!(
            texts(&tooltip_lines(
                "minecraft:bread",
                Some(5),
                true,
                &whitelisted
            )),
            vec![
                "Eaten: No noticeable effect",
                "This food is not in the whitelist and thus cannot improve your health."
            ]
        );
    }

    #[test]
    fn tooltip_lines_non_food_and_whitelisted_booleans() {
        let default = Settings::default();
        assert!(
            tooltip_lines("minecraft:stick", None, false, &default).is_empty(),
            "a non-food carries no line"
        );
        // A whitelisted food stays hearty even when also blacklisted.
        let whitelisted = settings(Config {
            blacklist: vec!["minecraft:carrot".to_owned()],
            whitelist: vec!["minecraft:carrot".to_owned()],
            ..Config::default()
        });
        assert_eq!(
            texts(&tooltip_lines(
                "minecraft:carrot",
                Some(3),
                false,
                &whitelisted
            )),
            vec!["Not yet eaten! What does it taste like?"]
        );
    }

    #[test]
    fn milestone_sound_fires_only_on_crossing() {
        let config = Config::default();
        assert!(
            milestone_sound(4, 5, &config),
            "4 -> 5 crosses the first milestone"
        );
        assert!(!milestone_sound(5, 6, &config), "5 -> 6 crosses nothing");
        assert!(!milestone_sound(5, 5, &config), "a re-eat changes no count");
        assert!(!milestone_sound(0, 4, &config), "below the first milestone");
        assert!(
            milestone_sound(9, 10, &config),
            "9 -> 10 crosses the second"
        );
    }

    #[test]
    fn milestone_sound_follows_configured_milestones() {
        let config = Config {
            milestones: vec![3, 5],
            ..Config::default()
        };
        assert!(milestone_sound(2, 3, &config));
        assert!(!milestone_sound(3, 4, &config));
        assert!(milestone_sound(4, 5, &config));
        assert!(!milestone_sound(5, 6, &config));
    }

    #[test]
    fn the_milestone_sound_is_the_vanilla_levelup() {
        assert_eq!(MILESTONE_SOUND_ID, "minecraft:entity.player.levelup");
    }

    #[test]
    fn sync_packet_roundtrips_and_applies_wholesale() {
        // Client sync (0.2.8): the packet a guest client applies is
        // exactly the server player's history, server-authoritative:
        // a stale local extra id is removed by the apply.
        let uuid: u128 = 0x0123_4567_89ab_cdef_0123_4567_89ab_cdef;
        let history = FoodHistory::from_ids(["minecraft:bread".to_owned()]);
        let packet = sync_packet_for(uuid, &history);
        assert_eq!(packet.player, format_uuid_hex(uuid));
        assert_eq!(packet.foods, ["minecraft:bread"]);
        let body = mod_api::encode_payload(&packet, 1 << 20).expect("packet encodes");
        let decoded: SyncPacket = mod_api::decode_payload(&body).expect("packet decodes");
        assert_eq!(decoded, packet);
        let mut players: BTreeMap<u128, PlayerState> = BTreeMap::new();
        players.insert(
            uuid,
            PlayerState {
                history: FoodHistory::from_ids([
                    "minecraft:bread".to_owned(),
                    "minecraft:stale_local_only".to_owned(),
                ]),
            },
        );
        assert!(apply_client_sync(&mut players, &decoded));
        let applied = &players[&uuid].history;
        assert!(applied.contains("minecraft:bread"));
        assert!(
            !applied.contains("minecraft:stale_local_only"),
            "server-authoritative: the stale local id is gone"
        );
    }

    #[test]
    fn sync_packet_edges_other_player_empty_and_malformed() {
        // A packet for another player never touches this player's
        // local history; an empty packet clears; a malformed uuid
        // applies nothing.
        let mine: u128 = 1;
        let theirs: u128 = 2;
        let mut players: BTreeMap<u128, PlayerState> = BTreeMap::new();
        players.insert(
            mine,
            PlayerState {
                history: FoodHistory::from_ids(["minecraft:apple".to_owned()]),
            },
        );
        let other = sync_packet_for(
            theirs,
            &FoodHistory::from_ids(["minecraft:bread".to_owned()]),
        );
        assert!(apply_client_sync(&mut players, &other));
        assert!(players[&mine].history.contains("minecraft:apple"));
        assert!(players[&theirs].history.contains("minecraft:bread"));
        let empty = sync_packet_for(theirs, &FoodHistory::default());
        assert!(apply_client_sync(&mut players, &empty));
        assert!(players[&theirs].history.is_empty());
        let malformed = SyncPacket {
            player: "not-hex".to_owned(),
            foods: vec!["minecraft:bread".to_owned()],
        };
        assert!(!apply_client_sync(&mut players, &malformed));
        assert!(players[&mine].history.contains("minecraft:apple"));
        assert_eq!(parse_uuid_hex(&format_uuid_hex(mine)), Some(mine));
        assert_eq!(parse_uuid_hex("xyz"), None);
        assert_eq!(parse_uuid_hex(""), None);
    }

    #[test]
    fn tooltip_lines_carry_the_jars_colours() {
        // `TooltipHandler.java:40-54`: disabled.eaten and cheap.eaten are
        // DARK_RED, the blacklist/whitelist and cheap lines DARK_GRAY,
        // hearty.eaten DARK_GREEN and hearty.not_eaten DARK_AQUA.
        let blacklisted = Settings {
            config: Config {
                blacklist: vec!["minecraft:apple".to_owned()],
                ..Config::default()
            },
            ..Settings::default()
        };
        assert_eq!(
            tooltip_lines("minecraft:apple", Some(4), false, &blacklisted),
            vec![TooltipLine {
                text: "This food is in the blacklist and thus cannot improve your health.",
                color: LineColor::DarkGray,
            }]
        );
        assert_eq!(
            tooltip_lines("minecraft:apple", Some(4), true, &blacklisted),
            vec![
                TooltipLine {
                    text: "Eaten: No noticeable effect",
                    color: LineColor::DarkRed,
                },
                TooltipLine {
                    text: "This food is in the blacklist and thus cannot improve your health.",
                    color: LineColor::DarkGray,
                },
            ]
        );
        let default = Settings::default();
        assert_eq!(
            tooltip_lines("minecraft:bread", Some(5), false, &default),
            vec![TooltipLine {
                text: "Not yet eaten! What does it taste like?",
                color: LineColor::DarkAqua,
            }]
        );
        assert_eq!(
            tooltip_lines("minecraft:bread", Some(5), true, &default),
            vec![TooltipLine {
                text: "Eaten: Assisted in adding hearts",
                color: LineColor::DarkGreen,
            }]
        );
        let cheap = Settings {
            config: Config {
                minimum_food_value: 4,
                ..Config::default()
            },
            ..Settings::default()
        };
        assert_eq!(
            tooltip_lines("minecraft:carrot", Some(3), false, &cheap),
            vec![TooltipLine {
                text: "This food is not nourishing enough to improve your health.",
                color: LineColor::DarkGray,
            }]
        );
        assert_eq!(
            tooltip_lines("minecraft:carrot", Some(3), true, &cheap),
            vec![
                TooltipLine {
                    text: "Eaten: No noticeable effect",
                    color: LineColor::DarkRed,
                },
                TooltipLine {
                    text: "This food is not nourishing enough to improve your health.",
                    color: LineColor::DarkGray,
                },
            ]
        );
    }

    #[test]
    fn the_tooltip_toggle_off_hides_every_line() {
        let settings = Settings {
            food_tooltip_enabled: false,
            ..Settings::default()
        };
        assert!(tooltip_lines("minecraft:bread", Some(5), true, &settings).is_empty());
        let blacklisted = Settings {
            config: Config {
                blacklist: vec!["minecraft:apple".to_owned()],
                ..Config::default()
            },
            food_tooltip_enabled: false,
        };
        assert!(tooltip_lines("minecraft:apple", Some(4), true, &blacklisted).is_empty());
    }

    #[test]
    fn the_probe_spells_each_line_with_its_colour() {
        assert_eq!(format_tooltip_lines(&[]), "Food Book tooltip: none");
        assert_eq!(
            format_tooltip_lines(&[TooltipLine {
                text: "Eaten: Assisted in adding hearts",
                color: LineColor::DarkGreen,
            }]),
            "Eaten: Assisted in adding hearts [dark_green]"
        );
    }

    #[test]
    fn milestone_particles_fire_on_the_crossed_milestone() {
        let config = Config::default();
        assert_eq!(
            milestone_particles(4, 5, &config),
            MilestoneParticles {
                heart: 12,
                happy_villager: 0
            },
            "the first milestone sends twelve hearts"
        );
        assert_eq!(
            milestone_particles(5, 6, &config),
            MilestoneParticles::none(),
            "no milestone crossed sends nothing"
        );
        assert_eq!(
            milestone_particles(9, 10, &config),
            MilestoneParticles {
                heart: 12,
                happy_villager: 0
            }
        );
        assert_eq!(
            milestone_particles(24, 25, &config),
            MilestoneParticles {
                heart: 12,
                happy_villager: 16
            },
            "the last configured milestone also sends the happy villagers"
        );
        assert_eq!(
            milestone_particles(5, 5, &config),
            MilestoneParticles::none(),
            "a re-eat crosses nothing"
        );
    }

    #[test]
    fn milestone_particles_follow_configured_milestones() {
        let config = Config {
            milestones: vec![3, 6],
            ..Config::default()
        };
        assert_eq!(
            milestone_particles(2, 3, &config),
            MilestoneParticles {
                heart: 12,
                happy_villager: 0
            }
        );
        assert_eq!(
            milestone_particles(5, 6, &config),
            MilestoneParticles {
                heart: 12,
                happy_villager: 16
            },
            "the highest configured milestone is the happy-villager one"
        );
        assert_eq!(
            milestone_particles(2, 4, &config),
            MilestoneParticles {
                heart: 12,
                happy_villager: 0
            },
            "crossing only the first of two milestones is not the max"
        );
    }

    #[test]
    fn the_book_page_titles_its_progress() {
        let config = Config::default();
        assert_eq!(
            food_book_page(5, &[], &config).title,
            "Food Book: 5 unique foods tasted, next milestone at 10 (5 to go)"
        );
        assert_eq!(
            food_book_page(25, &[], &config).title,
            "Food Book: 25 unique foods tasted, every milestone reached"
        );
        let no_milestones = Config {
            milestones: vec![],
            ..Config::default()
        };
        assert_eq!(
            food_book_page(3, &[], &no_milestones).title,
            "Food Book: 3 unique foods tasted"
        );
    }

    #[test]
    fn the_book_probe_spells_the_title_and_foods() {
        let page = food_book_page(
            2,
            &[
                "minecraft:apple".to_owned(),
                "minecraft:bread".to_owned(),
            ],
            &Config::default(),
        );
        assert_eq!(
            format_book_probe(&page),
            "Food Book: 2 unique foods tasted, next milestone at 5 (3 to go)|minecraft:apple,minecraft:bread"
        );
    }

    #[test]
    fn the_book_screen_draws_its_title_and_each_food() {
        #[derive(Default)]
        struct Capture {
            texts: Vec<String>,
            fills: usize,
        }
        impl DrawContext for Capture {
            fn size(&self) -> [f32; 2] {
                [320.0, 200.0]
            }
            fn fill(&mut self, _rect: [f32; 4], _argb: u32) {
                self.fills += 1;
            }
            fn text(&mut self, text: &str, _at: [f32; 2], _argb: u32, _shadow: bool) {
                self.texts.push(text.to_owned());
            }
        }
        let page = food_book_page(1, &["minecraft:apple".to_owned()], &Config::default());
        let mut capture = Capture::default();
        draw_book_page(&mut capture, &page);
        assert_eq!(
            capture.texts,
            [
                "Food Book: 1 unique foods tasted, next milestone at 5 (4 to go)",
                "minecraft:apple"
            ]
        );
        assert_eq!(capture.fills, 1, "the page draws its panel");
    }
}
