//! Loader events the official Horizon catalog does not declare.
//!
//! The catalog in `hooks.rs` names a Java counterpart for most hooks, but only
//! for NeoForge: four Fabric constants and nothing for Quilt. A mod that
//! listens to any other Fabric or Quilt callback, or to a NeoForge event whose
//! name changed after 1.21.1, needs a mapping written by hand. This module
//! holds those mappings. Nothing here is declared by Horizon: each entry says
//! what it rests on (`via`) and how well it fits (`fit`), and the IR marks
//! every hint taken from these tables as `hand-written`.
//!
//! The Fabric side was read from the Fabric API sources (`FabricMC/fabric`,
//! commit `93c2466`, 2026-12-03, API 0.168.1 for Minecraft 26.4-rc-1): the
//! callback class, its `Event` field or the static method that returns one, and
//! the listener interface. `docs/research/fabric-api-93c2466-events.txt` is the
//! extract the tests check the table against. The Horizon side is the hook of
//! the catalog in `hooks.rs` whose NeoForge event, vanilla method or extension
//! method is the Fabric callback's counterpart, and the tests check that too.
//!
//! Quilt's standard libraries could not be read (the repository asks for
//! credentials), so a Quilt class is matched by its simple names alone. That
//! is a guess about the class, not a verified mapping, and the evidence line
//! says so. A Quilt mod that uses the Fabric API through Quilt's port of it
//! (`QuiltMC/quilted-fabric-api`, same packages) is read as Fabric.
//!
//! The NeoForge renames are the porter's table
//! (`crates/horizon-port-pack/src/events.rs` of the Horizon mirror at
//! `8c40222`), so that j2h and `horizon-port-pack events` answer alike for a
//! mod made for NeoForge 1.21.1.
//!
//! A callback with no entry here gets no hint. A hint is never a guess.

use crate::ir::HookHint;

/// How well a loader callback and a Horizon hook answer the same moment.
///
/// `Exact` is the same moment, for the same objects, with a decision the mod
/// can make the same way. `Close` is the same moment with a difference the
/// note names: the hook is asked for the mod's own objects only, on one side
/// only, or answers with more or less than the callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Exact,
    Close,
}

impl Fit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Close => "close",
        }
    }
}

/// One hand-written mapping from a loader callback to a Horizon hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoaderEvent {
    /// The callback class's simple name (`ServerTickEvents`).
    pub interface: &'static str,
    /// The `Event` field (`END_SERVER_TICK`), empty when a static method
    /// returns the event instead (`ScreenKeyboardEvents.allowKeyPress`).
    pub constant: &'static str,
    /// The listener interface's simple name (`EndTick`), or the interface
    /// itself for a callback with a single listener type.
    pub listener: &'static str,
    /// The method name in `impl Hooks`.
    pub hook: &'static str,
    /// What the mapping rests on: the NeoForge event the catalog declares
    /// for the hook, `vanilla:<method>`, or empty when the catalog declares
    /// no Java counterpart and the hook is known by its name alone.
    pub via: &'static str,
    pub fit: Fit,
    /// The difference a `Close` mapping has, in a few words.
    pub note: &'static str,
}

impl LoaderEvent {
    /// `Interface.CONSTANT`, or `Interface.Listener` for an event a static
    /// method returns.
    pub fn key(&self) -> String {
        if self.constant.is_empty() {
            format!("{}.{}", self.interface, self.listener)
        } else {
            format!("{}.{}", self.interface, self.constant)
        }
    }
}

const fn e(
    interface: &'static str,
    constant: &'static str,
    listener: &'static str,
    hook: &'static str,
    via: &'static str,
    fit: Fit,
    note: &'static str,
) -> LoaderEvent {
    LoaderEvent { interface, constant, listener, hook, via, fit, note }
}

const BOTH_LEVELS: &str = "one hook answers for the server level and the client level";
const OWN_ITEM: &str = "the hook is asked for the mod's own items; Fabric's callback runs for every item";
const OWN_BLOCK: &str =
    "the hook replaces one block's own behaviour, on the server; Fabric's callback runs for every block";
const CANCELS: &str = "the hook cancels; Fabric's callback is a notice";
const CLIENT_COMMAND: &str =
    "the hook is for a client command the mod runs itself; Fabric's callback sees any command line";
const AFTER_CANCEL: &str = "the hook is told before it happens and can cancel it; Fabric's callback runs once it was canceled";

/// The hand-written mappings for the Fabric API. Every callback of the API
/// that has a Horizon hook of its moment is here; the ones with no hook are
/// listed in `docs/COMPATIBILITY_MATRIX.md`.
pub const FABRIC_EVENTS: &[LoaderEvent] = &[
    // ------------------------------------------------------------ server tick
    e("ServerTickEvents", "START_SERVER_TICK", "StartTick", "server_tick", "ServerTickEvent.Pre", Fit::Exact, ""),
    e("ServerTickEvents", "END_SERVER_TICK", "EndTick", "server_tick", "ServerTickEvent.Post", Fit::Exact, ""),
    e("ServerTickEvents", "START_LEVEL_TICK", "StartLevelTick", "level_tick_pre", "LevelTickEvent.Pre", Fit::Close, BOTH_LEVELS),
    e("ServerTickEvents", "END_LEVEL_TICK", "EndLevelTick", "level_tick_post", "LevelTickEvent.Post", Fit::Close, BOTH_LEVELS),
    // ------------------------------------------------------ server lifecycle
    e("ServerLifecycleEvents", "SERVER_STARTING", "ServerStarting", "server_starting", "ServerStartingEvent", Fit::Exact, ""),
    e("ServerLifecycleEvents", "SERVER_STARTED", "ServerStarted", "server_started", "ServerStartedEvent", Fit::Exact, ""),
    e("ServerLifecycleEvents", "SERVER_STOPPED", "ServerStopped", "server_stopped", "ServerStoppedEvent", Fit::Exact, ""),
    e(
        "ServerLifecycleEvents", "SYNC_DATA_PACK_CONTENTS", "SyncDataPackContents", "datapack_sync",
        "OnDatapackSyncEvent", Fit::Close,
        "the hook collects recipe types for one player; Fabric's callback runs before tags and recipes are sent",
    ),
    e(
        "ServerLifecycleEvents", "BEFORE_SAVE", "BeforeSave", "level_save", "LevelEvent.Save", Fit::Close,
        "the hook is told as each level is saved; Fabric's callback runs before the save",
    ),
    e(
        "ServerLifecycleEvents", "AFTER_SAVE", "AfterSave", "world_saved", "", Fit::Close,
        "the hook is told when the whole save cycle completes; Fabric's callback runs after each save",
    ),
    // ------------------------------------------------------- levels and chunks
    e("ServerLevelEvents", "LOAD", "Load", "level_load", "LevelEvent.Load", Fit::Exact, ""),
    e("ServerLevelEvents", "UNLOAD", "Unload", "level_unload", "LevelEvent.Unload", Fit::Exact, ""),
    e("ServerChunkEvents", "CHUNK_LOAD", "Load", "chunk_load", "ChunkEvent.Load", Fit::Exact, ""),
    e(
        "ServerChunkEvents", "CHUNK_GENERATE", "Generate", "chunk_load", "ChunkEvent.Load", Fit::Close,
        "the hook hears every chunk load; Fabric's callback only a newly generated chunk",
    ),
    e("ServerChunkEvents", "CHUNK_UNLOAD", "Unload", "chunk_unload", "ChunkEvent.Unload", Fit::Exact, ""),
    e(
        "ServerBlockEntityEvents", "BLOCK_ENTITY_LOAD", "Load", "block_entity_on_load", "IBlockEntityExtension.onLoad",
        Fit::Close, "the hook hears the mod's own block entities, on both sides; Fabric's callback is the server's",
    ),
    e(
        "ServerBlockEntityEvents", "BLOCK_ENTITY_UNLOAD", "Unload", "on_chunk_unloaded", "IBlockEntityExtension.onChunkUnloaded",
        Fit::Close, "the hook hears the mod's own block entities when their chunk unloads; Fabric's callback fires whenever a block entity is unloaded",
    ),
    // -------------------------------------------------------------- entities
    e(
        "ServerEntityEvents", "ENTITY_LOAD", "Load", "entity_join_level", "EntityJoinLevelEvent", Fit::Close,
        "the hook runs before the entity is in the level and can cancel the join",
    ),
    e(
        "ServerEntityEvents", "ALLOW_LOAD", "AllowLoad", "entity_join_level", "EntityJoinLevelEvent", Fit::Close,
        "the hook covers every join, not only an entity read from a chunk",
    ),
    e("ServerEntityEvents", "ENTITY_UNLOAD", "Unload", "entity_leave_level", "EntityLeaveLevelEvent", Fit::Exact, ""),
    e("ServerEntityEvents", "EQUIPMENT_CHANGE", "EquipmentChange", "living_equipment_change", "LivingEquipmentChangeEvent", Fit::Exact, ""),
    e("ServerLivingEntityEvents", "ALLOW_DAMAGE", "AllowDamage", "living_incoming_damage", "LivingIncomingDamageEvent", Fit::Exact, ""),
    e(
        "ServerLivingEntityEvents", "AFTER_DAMAGE", "AfterDamage", "living_damage_post", "LivingDamageEvent.Post",
        Fit::Close, "the hook fires for a hit that was not blocked",
    ),
    e("ServerLivingEntityEvents", "ALLOW_DEATH", "AllowDeath", "living_death", "LivingDeathEvent", Fit::Exact, ""),
    e(
        "ServerLivingEntityEvents", "MOB_CONVERSION", "MobConversion", "living_conversion_pre", "LivingConversionEvent.Pre",
        Fit::Close, "the hook is cancellable; Fabric's callback is not",
    ),
    e(
        "ServerLivingEntityEvents", "MOB_CONVERSION", "MobConversion", "living_conversion_post", "LivingConversionEvent.Post",
        Fit::Close, "the hook runs after the conversion; Fabric's callback runs during it",
    ),
    e(
        "ServerEntityCombatEvents", "AFTER_KILLED_OTHER_ENTITY", "AfterKilledOtherEntity", "mob_killed", "LivingDeathEvent",
        Fit::Close, "the hook is told for a player's melee blow only; Fabric's callback for any killer",
    ),
    e(
        "ServerEntityLevelChangeEvents", "AFTER_PLAYER_CHANGE_LEVEL", "AfterPlayerChange", "player_changed_dimension",
        "PlayerEvent.PlayerChangedDimensionEvent", Fit::Exact, "",
    ),
    // ---------------------------------------------------------- mob effects
    e(
        "ServerMobEffectEvents", "ALLOW_ADD", "AllowAdd", "mob_effect_applicable", "MobEffectEvent.Applicable",
        Fit::Close, "the hook is a replacement: the first answer wins",
    ),
    e(
        "ServerMobEffectEvents", "BEFORE_ADD", "BeforeAdd", "on_effect_added", "vanilla:MobEffect.onEffectAdded",
        Fit::Close, "the hook hears the mod's own effects only, as they are added",
    ),
    e(
        "ServerMobEffectEvents", "AFTER_ADD", "AfterAdd", "mob_effect_added", "MobEffectEvent.Added",
        Fit::Close, "the hook hears the mod's own effects only",
    ),
    e(
        "ServerMobEffectEvents", "ALLOW_EARLY_REMOVE", "AllowEarlyRemove", "mob_effect_remove", "MobEffectEvent.Remove",
        Fit::Close, "the hook cancels any removal; Fabric's callback covers removal before expiry",
    ),
    e("ServerMobEffectEvents", "BEFORE_REMOVE", "BeforeRemove", "mob_effect_remove", "MobEffectEvent.Remove", Fit::Close, CANCELS),
    e(
        "ServerMobEffectEvents", "AFTER_REMOVE", "AfterRemove", "mob_effect_remove", "MobEffectEvent.Remove",
        Fit::Close, "the hook runs before the removal takes effect",
    ),
    // ----------------------------------------------------------------- sleep
    e(
        "EntitySleepEvents", "ALLOW_SLEEPING", "AllowSleeping", "can_player_sleep", "CanPlayerSleepEvent",
        Fit::Close, "the hook is a notice with a problem a mod may clear; Fabric's callback is a predicate",
    ),
    e(
        "EntitySleepEvents", "START_SLEEPING", "StartSleeping", "player_bed_enter", "", Fit::Close,
        "the hook is cancellable and is for players; Fabric's callback covers any living entity",
    ),
    e(
        "EntitySleepEvents", "STOP_SLEEPING", "StopSleeping", "player_bed_leave", "PlayerWakeUpEvent",
        Fit::Close, "the hook is for players; Fabric's callback covers any living entity",
    ),
    e(
        "EntitySleepEvents", "ALLOW_NEARBY_MONSTERS", "AllowNearbyMonsters", "can_continue_sleeping", "CanContinueSleepingEvent",
        Fit::Close, "the hook is the whole check that sleeping may go on, asked every tick",
    ),
    e(
        "EntitySleepEvents", "ALLOW_RESETTING_TIME", "AllowResettingTime", "sleep_finished_time", "SleepFinishedTimeEvent",
        Fit::Close, "the hook can cancel and can move the clock elsewhere",
    ),
    e(
        "EntitySleepEvents", "ALLOW_SETTING_SPAWN", "AllowSettingSpawn", "player_set_spawn", "PlayerSetSpawnEvent",
        Fit::Close, "the hook cancels the spawn point being set; Fabric's callback returns a boolean",
    ),
    e(
        "EntitySleepEvents", "MODIFY_WAKE_UP_POSITION", "ModifyWakeUpPosition", "player_respawn_position", "PlayerRespawnPositionEvent",
        Fit::Close, "the hook is where a respawning player goes, once the server has found it",
    ),
    // --------------------------------------------------------------- players
    e("ServerPlayerEvents", "COPY_FROM", "CopyFrom", "player_clone", "PlayerEvent.Clone", Fit::Exact, ""),
    e("ServerPlayerEvents", "AFTER_RESPAWN", "AfterRespawn", "player_respawned", "PlayerEvent.PlayerRespawnEvent", Fit::Exact, ""),
    e("ServerPlayerEvents", "JOIN", "Join", "player_logged_in", "PlayerEvent.PlayerLoggedInEvent", Fit::Exact, ""),
    e("ServerPlayerEvents", "LEAVE", "Leave", "player_logged_out", "PlayerEvent.PlayerLoggedOutEvent", Fit::Exact, ""),
    e("ServerPlayerEvents", "ALLOW_DEATH", "AllowDeath", "living_death", "LivingDeathEvent", Fit::Exact, ""),
    // ----------------------------------------------------------- interaction
    e(
        "AttackBlockCallback", "EVENT", "AttackBlockCallback", "left_click_block", "PlayerInteractEvent.LeftClickBlock",
        Fit::Close, "the hook is server-side and cancels; Fabric's callback answers on both sides",
    ),
    e(
        "UseBlockCallback", "EVENT", "UseBlockCallback", "right_click_block", "PlayerInteractEvent.RightClickBlock",
        Fit::Close, "the hook cancels; Fabric's callback answers with an interaction result",
    ),
    e(
        "UseItemCallback", "EVENT", "UseItemCallback", "right_click_item", "PlayerInteractEvent.RightClickItem",
        Fit::Close, "the hook cancels; Fabric's callback answers with an interaction result",
    ),
    e("UseEntityCallback", "EVENT", "UseEntityCallback", "entity_interact", "PlayerInteractEvent.EntityInteract", Fit::Exact, ""),
    e(
        "AttackEntityCallback", "EVENT", "AttackEntityCallback", "attack_entity", "AttackEntityEvent",
        Fit::Close, "the hook is server-side and cancels; Fabric's callback answers on both sides",
    ),
    e(
        "BlockEvents", "USE_ITEM_ON", "UseItemOnCallback", "use_item_on_block", "UseItemOnBlockEvent",
        Fit::Close, "the hook cancels the interaction once its phase is chosen; Fabric's callback answers for any block and item",
    ),
    e("BlockEvents", "USE_ITEM_ON", "UseItemOnCallback", "use_item_on", "vanilla:BlockBehaviour.useItemOn", Fit::Close, OWN_BLOCK),
    e("BlockEvents", "USE_WITHOUT_ITEM", "UseWithoutItemCallback", "use_without_item", "vanilla:BlockBehaviour.useWithoutItem", Fit::Close, OWN_BLOCK),
    e("ItemEvents", "USE_ON", "UseOnCallback", "use_on", "UseItemOnBlockEvent", Fit::Close, OWN_ITEM),
    e("ItemEvents", "USE", "UseCallback", "use_item", "PlayerInteractEvent.RightClickItem", Fit::Close, OWN_ITEM),
    e("PlayerBlockBreakEvents", "BEFORE", "Before", "break_block", "BreakBlockEvent", Fit::Exact, ""),
    e(
        "PlayerBlockBreakEvents", "AFTER", "After", "player_destroyed_block", "", Fit::Close,
        "the hook is told after a player destroyed a block; Fabric's callback runs after the break",
    ),
    e(
        "PlayerPickItemEvents", "BLOCK", "PickItemFromBlock", "player_pick_item", "", Fit::Close,
        "one hook answers for a block and for an entity",
    ),
    e(
        "PlayerPickItemEvents", "ENTITY", "PickItemFromEntity", "player_pick_item", "", Fit::Close,
        "one hook answers for a block and for an entity",
    ),
    e("ItemClickBehaviorCallback", "EVENT", "ItemClickBehaviorCallback", "container_click", "", Fit::Close, "the hook is server-side and cancels a container click; Fabric's callback overrides the stacking behaviour on both sides"),
    // ---------------------------------------------------- commands and chat
    e("CommandRegistrationCallback", "EVENT", "CommandRegistrationCallback", "register_commands", "RegisterCommandsEvent", Fit::Exact, ""),
    e(
        "ClientCommandRegistrationCallback", "EVENT", "ClientCommandRegistrationCallback", "register_client_commands",
        "RegisterClientCommandsEvent", Fit::Exact, "",
    ),
    e(
        "ServerMessageEvents", "ALLOW_CHAT_MESSAGE", "AllowChatMessage", "server_chat", "ServerChatEvent",
        Fit::Close, "the hook sees the decorated chat event; Fabric's callback sees the message",
    ),
    e("ServerMessageEvents", "CHAT_MESSAGE", "ChatMessage", "server_chat", "ServerChatEvent", Fit::Close, CANCELS),
    e(
        "ServerMessageEvents", "ALLOW_GAME_MESSAGE", "AllowGameMessage", "broadcast_message", "", Fit::Close,
        "the hook hears one broadcast line; Fabric's callback is for game messages to all players",
    ),
    e("ServerMessageEvents", "GAME_MESSAGE", "GameMessage", "broadcast_message", "", Fit::Close, CANCELS),
    e(
        "ServerMessageEvents", "ALLOW_COMMAND_MESSAGE", "AllowCommandMessage", "broadcast_message", "", Fit::Close,
        "the hook hears every broadcast line, /say and /me among them",
    ),
    e("ServerMessageEvents", "COMMAND_MESSAGE", "CommandMessage", "broadcast_message", "", Fit::Close, CANCELS),
    e(
        "ServerMessageDecoratorEvent", "EVENT", "ChatDecorator", "server_chat", "ServerChatEvent",
        Fit::Close, "the hook sees the decorated chat event; Fabric's callback decorates the message",
    ),
    // ------------------------------------------------------ client lifecycle
    e("ClientLifecycleEvents", "CLIENT_STOPPING", "ClientStopping", "client_stopping", "ClientStoppingEvent", Fit::Exact, ""),
    e("ClientTickEvents", "START_LEVEL_TICK", "StartLevelTick", "level_tick_pre", "LevelTickEvent.Pre", Fit::Close, BOTH_LEVELS),
    e("ClientTickEvents", "END_LEVEL_TICK", "EndLevelTick", "level_tick_post", "LevelTickEvent.Post", Fit::Close, BOTH_LEVELS),
    e(
        "ClientLevelEvents", "AFTER_CLIENT_LEVEL_CHANGE", "AfterClientLevelChange", "client_level_load", "LevelEvent.Load",
        Fit::Close, "the hook fires when the client level is made; Fabric's callback fires after the change",
    ),
    e("ClientChunkEvents", "CHUNK_LOAD", "Load", "client_chunk_load", "ChunkEvent.Load", Fit::Exact, ""),
    e("ClientChunkEvents", "CHUNK_UNLOAD", "Unload", "client_chunk_unload", "ChunkEvent.Unload", Fit::Exact, ""),
    e(
        "ClientBlockEntityEvents", "BLOCK_ENTITY_LOAD", "Load", "block_entity_on_load", "IBlockEntityExtension.onLoad",
        Fit::Close, "the hook hears the mod's own block entities, on both sides; Fabric's callback is the client's",
    ),
    e(
        "ClientBlockEntityEvents", "BLOCK_ENTITY_UNLOAD", "Unload", "on_chunk_unloaded", "IBlockEntityExtension.onChunkUnloaded",
        Fit::Close, "the hook hears the mod's own block entities when their chunk unloads; Fabric's callback fires whenever a block entity is unloaded",
    ),
    // ------------------------------------------------------------ networking
    e("ClientPlayConnectionEvents", "JOIN", "Join", "client_player_logging_in", "ClientPlayerNetworkEvent.LoggingIn", Fit::Exact, ""),
    e("ClientPlayConnectionEvents", "DISCONNECT", "Disconnect", "client_player_logging_out", "ClientPlayerNetworkEvent.LoggingOut", Fit::Exact, ""),
    e("ServerPlayConnectionEvents", "JOIN", "Join", "player_logged_in", "PlayerEvent.PlayerLoggedInEvent", Fit::Exact, ""),
    e("ServerPlayConnectionEvents", "DISCONNECT", "Disconnect", "player_logged_out", "PlayerEvent.PlayerLoggedOutEvent", Fit::Exact, ""),
    e("EntityTrackingEvents", "START_TRACKING", "StartTracking", "player_start_tracking", "PlayerEvent.StartTracking", Fit::Exact, ""),
    e("EntityTrackingEvents", "STOP_TRACKING", "StopTracking", "player_stop_tracking", "PlayerEvent.StopTracking", Fit::Exact, ""),
    // ------------------------------------------------------- client messages
    e("ClientReceiveMessageEvents", "ALLOW_CHAT", "AllowChat", "client_chat_received", "ClientChatReceivedEvent.Player", Fit::Exact, ""),
    e("ClientReceiveMessageEvents", "ALLOW_GAME", "AllowGame", "client_chat_received", "ClientChatReceivedEvent.System", Fit::Exact, ""),
    e(
        "ClientReceiveMessageEvents", "MODIFY_GAME", "ModifyGame", "client_chat_received", "ClientChatReceivedEvent.System",
        Fit::Close, "the hook cancels; Fabric's callback edits the message",
    ),
    e("ClientReceiveMessageEvents", "CHAT", "Chat", "client_chat_received", "ClientChatReceivedEvent.Player", Fit::Close, CANCELS),
    e("ClientReceiveMessageEvents", "GAME", "Game", "client_chat_received", "ClientChatReceivedEvent.System", Fit::Close, CANCELS),
    e("ClientReceiveMessageEvents", "CHAT_CANCELED", "ChatCanceled", "client_chat_received", "ClientChatReceivedEvent.Player", Fit::Close, AFTER_CANCEL),
    e("ClientReceiveMessageEvents", "GAME_CANCELED", "GameCanceled", "client_chat_received", "ClientChatReceivedEvent.System", Fit::Close, AFTER_CANCEL),
    e("ClientSendMessageEvents", "ALLOW_CHAT", "AllowChat", "client_chat", "ClientChatEvent", Fit::Exact, ""),
    e("ClientSendMessageEvents", "MODIFY_CHAT", "ModifyChat", "client_chat", "ClientChatEvent", Fit::Exact, ""),
    e(
        "ClientSendMessageEvents", "CHAT", "Chat", "client_chat", "ClientChatEvent", Fit::Close,
        "the hook can change or cancel the message; Fabric's callback is a notice",
    ),
    e("ClientSendMessageEvents", "CHAT_CANCELED", "ChatCanceled", "client_chat", "ClientChatEvent", Fit::Close, AFTER_CANCEL),
    e("ClientSendMessageEvents", "ALLOW_COMMAND", "AllowCommand", "command", "", Fit::Close, CLIENT_COMMAND),
    e("ClientSendMessageEvents", "MODIFY_COMMAND", "ModifyCommand", "command", "", Fit::Close, CLIENT_COMMAND),
    e(
        "ClientSendMessageEvents", "COMMAND", "Command", "command", "", Fit::Close,
        "the hook is for a client command the mod runs itself; Fabric's callback is a notice",
    ),
    e(
        "ClientSendMessageEvents", "COMMAND_CANCELED", "CommandCanceled", "command", "", Fit::Close,
        "the hook is told before the command runs and can stop it; Fabric's callback runs once it was canceled",
    ),
    // ------------------------------------------------ items, loot, registries
    e("ItemTooltipCallback", "EVENT", "ItemTooltipCallback", "item_tooltip", "ItemTooltipEvent", Fit::Exact, ""),
    e(
        "LootTableEvents", "REPLACE", "Replace", "loot_table_load", "LootTableLoadEvent", Fit::Close,
        "the hook adds to one table's JSON; Fabric's callback stops at the first replacement",
    ),
    e(
        "LootTableEvents", "MODIFY", "Modify", "loot_table_load", "LootTableLoadEvent", Fit::Close,
        "the hook adds to one table's JSON; Fabric's callback edits the table being built",
    ),
    e(
        "LootTableEvents", "MODIFY_DROPS", "ModifyDrops", "loot_drops", "LivingDropsEvent, BlockDropsEvent",
        Fit::Close, "the hook sees the drops of one block or mob",
    ),
    e(
        "CreativeModeTabEvents", "MODIFY_OUTPUT_ALL", "ModifyOutputAll", "build_creative_mode_tab_contents",
        "BuildCreativeModeTabContentsEvent", Fit::Exact, "",
    ),
    e(
        "CreativeModeTabEvents", "", "ModifyOutput", "build_creative_mode_tab_contents", "BuildCreativeModeTabContentsEvent",
        Fit::Close, "one hook fills every tab; Fabric's callback is for one tab",
    ),
    e(
        "CommonLifecycleEvents", "TAGS_LOADED", "TagsLoaded", "tags_updated", "TagsUpdatedEvent", Fit::Close,
        "the hook fires on both sides whenever tags change; Fabric's callback once after the server's tags load",
    ),
    e(
        "GameRuleEvents", "", "ValueUpdate", "game_rule_changed", "GameRuleChangedEvent", Fit::Close,
        "one hook hears every rule; Fabric's callback is for one rule",
    ),
    e(
        "DefaultItemComponentEvents", "MODIFY", "ModifyCallback", "modify_default_components", "ModifyDefaultComponentsEvent",
        Fit::Close, "the hook edits one item's default components; Fabric's callback registers modifiers",
    ),
    e("FluidFlowEvents", "ALLOW", "Allow", "fluid_flow", "vanilla:FlowingFluid.getFlow", Fit::Close, "the hook listens to the flow; Fabric's callback can deny it"),
    e(
        "BuiltInBlockModelsCallback", "EVENT", "BuiltInBlockModelsCallback", "modify_baking_result", "ModelEvent.ModifyBakingResult",
        Fit::Close, "the hook edits baked block geometry before it is published; Fabric's callback swaps the unbaked models",
    ),
    e(
        "ClientRecipeSynchronizedEvent", "EVENT", "ClientRecipeSynchronizedEvent", "recipes_received", "RecipesReceivedEvent",
        Fit::Close, "the hook hears the recipe types the mod asked for; Fabric's callback fires when the client's recipes are synchronized",
    ),
    // ----------------------------------------------------- client rendering
    e(
        "LevelRenderEvents", "BEFORE_BLOCK_OUTLINE", "BeforeBlockOutline", "block_highlight", "ExtractBlockOutlineRenderStateEvent",
        Fit::Close, "the hook cancels the default outline; Fabric's callback runs before it is drawn",
    ),
    e(
        "LevelRenderEvents", "BEFORE_GIZMOS", "BeforeGizmos", "submit_custom_geometry", "SubmitCustomGeometryEvent",
        Fit::Close, "the hook submits a mod's own geometry; Fabric's callback runs before gizmos are collected",
    ),
    e(
        "LevelRenderEvents", "COLLECT_SUBMITS", "CollectSubmits", "submit_custom_geometry", "SubmitCustomGeometryEvent",
        Fit::Close, "the hook submits a mod's own geometry; Fabric's callback adds submits to the collector",
    ),
    e("LevelRenderEvents", "BEFORE_RENDER_PASS", "BeforeRenderPass", "render_level_stage", "RenderLevelStageEvent", Fit::Close, "one hook is asked for every stage; this callback is the stage after the sky"),
    e("LevelRenderEvents", "START_MAIN", "StartMain", "render_level_stage", "RenderLevelStageEvent", Fit::Close, "one hook is asked for every stage; this callback is before any chunk is drawn"),
    e("LevelRenderEvents", "AFTER_OPAQUE_TERRAIN", "AfterOpaqueTerrain", "render_level_stage", "RenderLevelStageEvent", Fit::Close, "one hook is asked for every stage; this callback is the stage after opaque blocks"),
    e("LevelRenderEvents", "AFTER_SOLID_FEATURES", "AfterSolidFeatures", "render_level_stage", "RenderLevelStageEvent", Fit::Close, "one hook is asked for every stage; this callback is after the solid feature geometry, which Horizon draws before the stage after opaque blocks"),
    e("LevelRenderEvents", "AFTER_TRANSLUCENT_FEATURES", "AfterTranslucentFeatures", "render_level_stage", "RenderLevelStageEvent", Fit::Close, "one hook is asked for every stage; this callback is the stage after translucent blocks"),
    e("LevelRenderEvents", "BEFORE_TRANSLUCENT_TERRAIN", "BeforeTranslucentTerrain", "render_level_stage", "RenderLevelStageEvent", Fit::Close, "one hook is asked for every stage; this callback is the stage after translucent blocks"),
    e("LevelRenderEvents", "AFTER_TRANSLUCENT_TERRAIN", "AfterTranslucentTerrain", "render_level_stage", "RenderLevelStageEvent", Fit::Close, "one hook is asked for every stage; this callback is the stage after translucent blocks"),
    e("LevelRenderEvents", "END_MAIN", "EndMain", "world_drawn", "RenderLevelStageEvent.AfterLevel", Fit::Close, "the hook runs once the world is drawn"),
    e("LevelRenderEvents", "AFTER_RENDER_PASS", "AfterRenderPass", "world_drawn", "RenderLevelStageEvent.AfterLevel", Fit::Close, "the hook runs once the world is drawn"),
    e(
        "LevelRenderEvents", "AFTER_BLOCK_OUTLINE_EXTRACTION", "AfterBlockOutlineExtraction", "block_highlight",
        "ExtractBlockOutlineRenderStateEvent", Fit::Close, "the hook cancels the default outline",
    ),
    e("LevelRenderEvents", "END_EXTRACTION", "EndExtraction", "render_level_stage", "RenderLevelStageEvent", Fit::Close, "one hook is asked for every stage; this callback is the end of extraction"),
    e(
        "LevelExtractionEvents", "AFTER_BLOCK_OUTLINE_EXTRACTION", "AfterBlockOutlineExtraction", "block_highlight",
        "ExtractBlockOutlineRenderStateEvent", Fit::Close, "the hook cancels the default outline",
    ),
    e("LevelExtractionEvents", "END_EXTRACTION", "EndExtraction", "render_level_stage", "RenderLevelStageEvent", Fit::Close, "one hook is asked for every stage; this callback is the end of extraction"),
    e(
        "LivingEntityRenderLayerRegistrationCallback", "EVENT", "LivingEntityRenderLayerRegistrationCallback",
        "register_entity_layers", "EntityRenderersEvent.AddLayers", Fit::Close,
        "the hook collects the mod's own layers; Fabric's callback registers layers for any entity type",
    ),
    e(
        "ClientTooltipComponentCallback", "EVENT", "ClientTooltipComponentCallback", "tooltip_component",
        "RegisterClientTooltipComponentFactoriesEvent", Fit::Close, "the hook answers for the mod's own items",
    ),
    e(
        "ExtractItemDecorationsCallback", "EVENT", "ExtractItemDecorationsCallback", "item_decorations", "IItemDecorator.render",
        Fit::Close, "the hook appends one item's own decorations",
    ),
    // --------------------------------------------------------- client screens
    e(
        "ScreenEvents", "BEFORE_INIT", "BeforeInit", "screen_opening", "ScreenEvent.Opening", Fit::Close,
        "the hook decides whether the new screen opens at all; Fabric's callback runs before the screen is initialized",
    ),
    e("ScreenEvents", "AFTER_INIT", "AfterInit", "screen_init_post", "ScreenEvent.Init.Post", Fit::Exact, ""),
    e(
        "ScreenEvents", "", "Remove", "screen_closing", "ScreenEvent.Closing", Fit::Close,
        "the hook is told when the open screen is replaced; Fabric's callback runs when a screen is removed",
    ),
    e(
        "ScreenEvents", "", "BeforeExtract", "screen_render_pre", "ScreenEvent.Render.Pre", Fit::Close,
        "the hook draws below the screen or cancels its drawing; Fabric's callback runs before the screen is extracted",
    ),
    e(
        "ScreenEvents", "", "AfterBackground", "screen_render_background", "ScreenEvent.Render.Background", Fit::Close,
        "the hook is told after the background panel; Fabric's callback draws into the extraction",
    ),
    e(
        "ScreenEvents", "", "AfterForeground", "screen_render_foreground", "ScreenEvent.Render.Foreground", Fit::Close,
        "the hook is told after the contents; Fabric's callback draws into the extraction",
    ),
    e(
        "ScreenEvents", "", "AfterExtract", "screen_render_post", "ScreenEvent.Render.Post", Fit::Close,
        "the hook draws over the screen; Fabric's callback runs after the screen is extracted",
    ),
    e("ScreenKeyboardEvents", "", "AllowKeyPress", "screen_key_pressed_pre", "ScreenEvent.KeyPressed.Pre", Fit::Close, "the hook cancels; Fabric's callback returns a boolean"),
    e("ScreenKeyboardEvents", "", "BeforeKeyPress", "screen_key_pressed_pre", "ScreenEvent.KeyPressed.Pre", Fit::Close, CANCELS),
    e("ScreenKeyboardEvents", "", "AfterKeyPress", "screen_key_pressed_post", "ScreenEvent.KeyPressed.Post", Fit::Close, CANCELS),
    e("ScreenKeyboardEvents", "", "AllowKeyRelease", "screen_key_released_pre", "ScreenEvent.KeyReleased.Pre", Fit::Close, "the hook cancels; Fabric's callback returns a boolean"),
    e("ScreenKeyboardEvents", "", "BeforeKeyRelease", "screen_key_released_pre", "ScreenEvent.KeyReleased.Pre", Fit::Close, CANCELS),
    e("ScreenKeyboardEvents", "", "AfterKeyRelease", "screen_key_released_post", "ScreenEvent.KeyReleased.Post", Fit::Close, CANCELS),
    e("ScreenKeyboardEvents", "", "AllowCharType", "screen_char_typed_pre", "ScreenEvent.CharacterTyped.Pre", Fit::Close, "the hook cancels; Fabric's callback returns a boolean"),
    e("ScreenKeyboardEvents", "", "BeforeCharType", "screen_char_typed_pre", "ScreenEvent.CharacterTyped.Pre", Fit::Close, CANCELS),
    e("ScreenKeyboardEvents", "", "AfterCharType", "screen_char_typed_post", "ScreenEvent.CharacterTyped.Post", Fit::Close, CANCELS),
    e("ScreenMouseEvents", "", "AllowMouseClick", "screen_mouse_button_pressed_pre", "ScreenEvent.MouseButtonPressed.Pre", Fit::Close, "the hook cancels; Fabric's callback returns a boolean"),
    e("ScreenMouseEvents", "", "BeforeMouseClick", "screen_mouse_button_pressed_pre", "ScreenEvent.MouseButtonPressed.Pre", Fit::Close, CANCELS),
    e("ScreenMouseEvents", "", "AfterMouseClick", "screen_mouse_button_pressed_post", "ScreenEvent.MouseButtonPressed.Post", Fit::Close, "Fabric's callback sees whether the click was consumed"),
    e("ScreenMouseEvents", "", "AllowMouseRelease", "screen_mouse_button_released_pre", "ScreenEvent.MouseButtonReleased.Pre", Fit::Close, "the hook cancels; Fabric's callback returns a boolean"),
    e("ScreenMouseEvents", "", "BeforeMouseRelease", "screen_mouse_button_released_pre", "ScreenEvent.MouseButtonReleased.Pre", Fit::Close, CANCELS),
    e("ScreenMouseEvents", "", "AfterMouseRelease", "screen_mouse_button_released_post", "ScreenEvent.MouseButtonReleased.Post", Fit::Close, "Fabric's callback sees whether the release was consumed"),
    e("ScreenMouseEvents", "", "AllowMouseDrag", "screen_mouse_dragged_pre", "ScreenEvent.MouseDragged.Pre", Fit::Close, "the hook cancels; Fabric's callback returns a boolean"),
    e("ScreenMouseEvents", "", "BeforeMouseDrag", "screen_mouse_dragged_pre", "ScreenEvent.MouseDragged.Pre", Fit::Close, CANCELS),
    e("ScreenMouseEvents", "", "AfterMouseDrag", "screen_mouse_dragged_post", "ScreenEvent.MouseDragged.Post", Fit::Close, "Fabric's callback sees whether the drag was consumed"),
    e("ScreenMouseEvents", "", "AllowMouseScroll", "screen_mouse_scrolled_pre", "ScreenEvent.MouseScrolled.Pre", Fit::Close, "the hook cancels; Fabric's callback returns a boolean"),
    e("ScreenMouseEvents", "", "BeforeMouseScroll", "screen_mouse_scrolled_pre", "ScreenEvent.MouseScrolled.Pre", Fit::Close, CANCELS),
    e("ScreenMouseEvents", "", "AfterMouseScroll", "screen_mouse_scrolled_post", "ScreenEvent.MouseScrolled.Post", Fit::Close, "Fabric's callback sees whether the scroll was consumed"),
    // ----------------------------------------------------------- client input
    e(
        "ClientHotbarScrollEvents", "ALLOW", "Allow", "mouse_scrolling", "InputEvent.MouseScrollingEvent", Fit::Close,
        "the hook cancels gameplay scrolling before the hotbar handles it; Fabric's callback decides the hotbar's own change",
    ),
    e(
        "ClientHotbarScrollEvents", "BEFORE", "Before", "mouse_scrolling", "InputEvent.MouseScrollingEvent", Fit::Close,
        "the hook cancels gameplay scrolling before the hotbar handles it; Fabric's callback is a notice",
    ),
    e(
        "ClientPreAttackCallback", "EVENT", "ClientPreAttackCallback", "interaction_key_mapping_triggered",
        "InputEvent.InteractionKeyMappingTriggered", Fit::Close,
        "the hook covers the use key and the attack key; Fabric's callback only the attack key",
    ),
    e(
        "ClientPreAttackCallback", "EVENT", "ClientPreAttackCallback", "client_attack_target", "AttackEntityEvent", Fit::Close,
        "the hook runs after that one, for the entity attack only",
    ),
];

/// A NeoForge event whose name changed after 1.21.1, as the porter's table
/// has it. A mod made for 1.21.1 still uses the old name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenamedEvent {
    pub old: &'static str,
    pub new: &'static str,
    /// `old` is a prefix: `ContainerScreenEvent.Render.Background` is
    /// `ScreenEvent.Render.Background`.
    pub prefix: bool,
    /// What changed besides the name, when something did.
    pub note: &'static str,
}

const fn r(old: &'static str, new: &'static str, note: &'static str) -> RenamedEvent {
    RenamedEvent { old, new, prefix: false, note }
}

/// The renames whose new name has a hook in the catalog. The porter's table
/// also renames three capability keys and `RegisterRecipeBookCategoriesEvent`,
/// which no hook answers.
pub const NEOFORGE_RENAMED: &[RenamedEvent] = &[
    r("AddReloadListenerEvent", "AddServerReloadListenersEvent", ""),
    r("RegisterClientReloadListenersEvent", "AddClientReloadListenersEvent", ""),
    r("ModelEvent.RegisterAdditional", "ModelEvent.RegisterStandalone", ""),
    r("ModelEvent.RegisterGeometryLoaders", "ModelEvent.RegisterLoaders", ""),
    r("BlockEvent.BreakEvent", "BreakBlockEvent", "the old event fired on the server; the new one fires on both sides"),
    r("EnderManAngerEvent", "EndermanAngerEvent", ""),
    r("EntityTeleportEvent.ChorusFruit", "EntityTeleportEvent.ItemConsumption", "the new event covers any teleport_randomly consume effect and carries the consumed stack"),
    RenamedEvent {
        old: "ContainerScreenEvent.Render",
        new: "ScreenEvent.Render",
        prefix: true,
        note: "the old event fired for container screens; the new ones fire for every screen",
    },
    r("ScreenEvent.BackgroundRendered", "ScreenEvent.Render.Background", ""),
    r("RenderHighlightEvent.Block", "ExtractBlockOutlineRenderStateEvent", "the new event fires when the outline's render state is extracted; cancelling it still drops what vanilla draws"),
    r("RenderBlockScreenEffectEvent", "ExtractBlockScreenEffectEvent", "the new event fires when the overlay's render state is extracted; cancelling it still drops what vanilla draws"),
    r("RecipesUpdatedEvent", "RecipesReceivedEvent", "not a rename: the client now gets just the recipe types a mod asks for"),
    r("RenderTooltipEvent.Color", "RenderTooltipEvent.Texture", "not a rename: a tooltip is drawn from a style's textures, which this event picks"),
    r("AnvilRepairEvent", "AnvilCraftEvent.Pre", "not a rename: the new event fires before the inputs are used and has no break chance"),
    r("RegisterColorHandlersEvent.Block", "RegisterColorHandlersEvent.BlockTintSources", "not a rename: the new event registers a list of block tint sources"),
    r("RegisterColorHandlersEvent.Item", "RegisterColorHandlersEvent.ItemTintSources", "not a rename: the new event registers the tint source types item model files name"),
    r("CustomizeGuiOverlayEvent.DebugText", "RegisterDebugEntriesEvent", "not a rename: the new event registers entries of a mod's own, and existing entries cannot be modified"),
    r("RegisterShadersEvent", "RegisterRenderPipelinesEvent", "not a rename: the new event registers a render pipeline with its shaders"),
];

/// The loader a class belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loader {
    Fabric,
    Quilt,
}

impl Loader {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::Quilt => "quilt",
        }
    }
}

/// A Fabric or Quilt class named by the analyzer, split into the parts the
/// table is keyed by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderClass {
    pub loader: Loader,
    /// The callback class's simple name.
    pub interface: String,
    /// The listener interface's simple name, for `Owner$Inner`.
    pub listener: Option<String>,
    /// The `Event` field, for `Owner.FIELD`.
    pub constant: Option<String>,
}

/// Splits the analyzer's name for a Fabric or Quilt event. `None` for any
/// other class, and for the `Event` class itself.
pub fn parse(internal: &str) -> Option<LoaderClass> {
    let loader = if internal.starts_with("net/fabricmc/") {
        Loader::Fabric
    } else if internal.starts_with("org/quiltmc/") {
        Loader::Quilt
    } else {
        return None;
    };
    let class = internal.rsplit('/').next()?;
    if class == "Event" {
        return None;
    }
    let (interface, listener, constant) = if let Some((owner, inner)) = class.split_once('$') {
        (owner, Some(inner.to_owned()), None)
    } else if let Some((owner, field)) = class.split_once('.') {
        (owner, None, Some(field.to_owned()))
    } else {
        (class, None, None)
    };
    Some(LoaderClass {
        loader,
        interface: interface.to_owned(),
        listener,
        constant,
    })
}

/// The entries for a callback class and a listener interface.
pub fn for_listener(interface: &str, listener: &str) -> Vec<&'static LoaderEvent> {
    FABRIC_EVENTS
        .iter()
        .filter(|e| e.interface == interface && e.listener == listener)
        .collect()
}

/// The entries for a callback class and an `Event` field.
pub fn for_constant(interface: &str, constant: &str) -> Vec<&'static LoaderEvent> {
    FABRIC_EVENTS
        .iter()
        .filter(|e| e.interface == interface && e.constant == constant)
        .collect()
}

/// Every entry for a callback class.
pub fn for_interface(interface: &str) -> Vec<&'static LoaderEvent> {
    FABRIC_EVENTS.iter().filter(|e| e.interface == interface).collect()
}

/// The entries that answer for a Fabric or Quilt class, by its parts.
///
/// A class named on its own gets its entry only when it has exactly one: a
/// callback with a single listener type. A class with several events says
/// nothing about which one a mod meant.
pub fn entries_for(class: &LoaderClass) -> Vec<&'static LoaderEvent> {
    match (&class.listener, &class.constant) {
        (Some(listener), _) => for_listener(&class.interface, listener),
        (None, Some(constant)) => for_constant(&class.interface, constant),
        (None, None) => {
            let all = for_interface(&class.interface);
            if all.len() == 1 {
                all
            } else {
                Vec::new()
            }
        }
    }
}

fn simple_name(internal: &str) -> String {
    internal.rsplit('/').next().unwrap_or(internal).replace('$', ".")
}

fn sorted(hints: &mut Vec<HookHint>) {
    hints.sort_by(|a, b| a.hook.cmp(&b.hook));
    hints.dedup_by(|a, b| a.hook == b.hook);
}

/// The hints the official catalog declares for a Java event, by the
/// analyzer's internal name.
pub fn official_hints(internal: &str) -> Vec<HookHint> {
    let simple = simple_name(internal);
    crate::hooks::hints_for_event(internal)
        .into_iter()
        .map(|name| {
            let via = crate::hooks::HOOKS
                .iter()
                .find(|h| h.name == name)
                .map(|h| {
                    if h.neoforge.iter().any(|event| *event == simple) {
                        simple.clone()
                    } else if !h.fabric.is_empty() {
                        h.fabric.to_owned()
                    } else if !h.vanilla.is_empty() {
                        format!("vanilla:{}", h.vanilla)
                    } else {
                        String::new()
                    }
                })
                .unwrap_or_default();
            HookHint::official(name, via)
        })
        .collect()
}

/// The hints the official catalog declares for a method that replaces a
/// vanilla method, by the internal name of the class that declares it.
pub fn hints_for_method(owner_internal: &str, method: &str) -> Vec<HookHint> {
    let class = owner_internal.rsplit('/').next().unwrap_or(owner_internal);
    crate::hooks::hints_for_method(owner_internal, method)
        .into_iter()
        .map(|name| HookHint::official(name, format!("vanilla:{class}.{method}")))
        .collect()
}

/// The new name of a NeoForge event in the porter's rename table, with the
/// entry that has it.
fn renamed(internal: &str) -> Option<(&'static RenamedEvent, String)> {
    if !internal.starts_with("net/neoforged/") {
        return None;
    }
    let simple = simple_name(internal);
    for entry in NEOFORGE_RENAMED {
        if entry.prefix {
            if let Some(rest) = simple
                .strip_prefix(entry.old)
                .and_then(|rest| rest.strip_prefix('.'))
            {
                return Some((entry, format!("{}.{}", entry.new, rest)));
            }
        } else if simple == entry.old {
            return Some((entry, entry.new.to_owned()));
        }
    }
    None
}

/// The hints for a NeoForge event whose name changed after 1.21.1: the hooks
/// the catalog declares for its new name, marked hand-written because the
/// rename is not the catalog's.
pub fn renamed_hints(internal: &str) -> Vec<HookHint> {
    let Some((_, new)) = renamed(internal) else {
        return Vec::new();
    };
    let mut hints: Vec<HookHint> = crate::hooks::for_event(&new)
        .iter()
        .map(|hook| HookHint::hand_written(hook.name, new.clone()))
        .collect();
    sorted(&mut hints);
    hints
}

/// The hints to look at for a Java event, by the analyzer's internal name
/// (`net/fabricmc/fabric/api/event/lifecycle/v1/ServerTickEvents$EndTick`).
///
/// What the official catalog declares comes first. A Fabric or Quilt callback
/// the catalog does not declare is looked up in the hand-written table, then a
/// NeoForge event of an older version in the rename table. Any other event the
/// catalog does not name gets no hint.
pub fn hints_for_event(internal: &str) -> Vec<HookHint> {
    let official = official_hints(internal);
    if !official.is_empty() {
        return official;
    }
    let mut hints: Vec<HookHint> = parse(internal)
        .map(|class| {
            entries_for(&class)
                .iter()
                .map(|entry| HookHint::hand_written(entry.hook, entry.via))
                .collect()
        })
        .unwrap_or_default();
    if hints.is_empty() {
        hints = renamed_hints(internal);
    }
    sorted(&mut hints);
    hints
}

/// What a hand-written mapping rests on, in a line for the feature's
/// evidence. Empty when the event has no entry in either table.
pub fn explain(internal: &str) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(class) = parse(internal) {
        let source = match class.loader {
            Loader::Fabric => "the catalog declares no Fabric counterpart".to_owned(),
            Loader::Quilt => {
                "the catalog declares no Quilt counterpart and the Quilt standard libraries could not be read, so the class is matched by its names alone".to_owned()
            }
        };
        for entry in entries_for(&class) {
            let mut line = format!(
                "hand-written mapping ({source}): {} -> {}, {}, via {}",
                entry.key(),
                entry.hook,
                entry.fit.as_str(),
                if entry.via.is_empty() { "the hook's name" } else { entry.via },
            );
            if !entry.note.is_empty() {
                line.push_str(&format!("; {}", entry.note));
            }
            lines.push(line);
        }
    }
    if let Some((entry, new)) = renamed(internal) {
        let hooks: Vec<&str> = crate::hooks::for_event(&new).iter().map(|h| h.name).collect();
        let mut line = format!(
            "hand-written rename (the porter's table, crates/horizon-port-pack/src/events.rs): {} is {} since NeoForge 26.1 -> {}",
            simple_name(internal),
            new,
            hooks.join(", "),
        );
        if !entry.note.is_empty() {
            line.push_str(&format!("; {}", entry.note));
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::{HOOKS, HOOK_NAMES};

    #[test]
    fn every_entry_names_a_hook_the_catalog_declares() {
        for entry in FABRIC_EVENTS {
            assert!(
                HOOK_NAMES.binary_search(&entry.hook).is_ok(),
                "{} -> {}: the catalog declares no such hook",
                entry.key(),
                entry.hook
            );
        }
    }

    #[test]
    fn every_via_is_an_anchor_the_catalog_declares_for_the_hook() {
        for entry in FABRIC_EVENTS {
            if entry.via.is_empty() {
                assert!(
                    !HOOKS.iter().any(|h| h.name == entry.hook && !h.neoforge.is_empty()),
                    "{} -> {}: the catalog declares a NeoForge event for the hook; name it in `via`",
                    entry.key(),
                    entry.hook
                );
                continue;
            }
            if let Some(method) = entry.via.strip_prefix("vanilla:") {
                let hooks: Vec<&str> = crate::hooks::for_vanilla_method(method)
                    .iter()
                    .map(|h| h.name)
                    .collect();
                assert!(hooks.contains(&entry.hook), "{}: {method}", entry.key());
                continue;
            }
            for event in entry.via.split(", ") {
                let hooks: Vec<&str> = crate::hooks::for_event(event).iter().map(|h| h.name).collect();
                assert!(
                    hooks.contains(&entry.hook),
                    "{} -> {}: the catalog declares no hook for {event}",
                    entry.key(),
                    entry.hook
                );
            }
        }
    }

    #[test]
    fn the_table_repeats_nothing_the_catalog_declares() {
        for entry in FABRIC_EVENTS {
            if entry.constant.is_empty() {
                continue;
            }
            let constant = format!("{}.{}", entry.interface, entry.constant);
            assert!(
                !HOOKS.iter().any(|h| h.fabric == constant),
                "{constant} is declared by the catalog"
            );
        }
    }

    #[test]
    fn entries_are_unique_and_complete() {
        let mut keys: Vec<(String, &str)> = FABRIC_EVENTS
            .iter()
            .map(|entry| (entry.key(), entry.hook))
            .collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), FABRIC_EVENTS.len());
        for entry in FABRIC_EVENTS {
            assert!(!entry.interface.is_empty() && !entry.listener.is_empty());
            assert!(entry.fit == Fit::Exact || !entry.note.is_empty(), "{}", entry.key());
        }
    }

    /// The extract of the Fabric API the table was written from: one line per
    /// callback class, then `FIELD <Listener>` or `method() <Listener>` per
    /// event, then the nested interfaces of a class with no event field.
    fn fabric_extract() -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/research/fabric-api-93c2466-events.txt");
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    #[test]
    fn every_entry_exists_in_the_fabric_api() {
        let text = fabric_extract();
        let mut classes: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
        let mut current = "";
        for line in text.lines() {
            if let Some(class) = line.strip_prefix("net.fabricmc.fabric.api.") {
                current = class.rsplit('.').next().unwrap_or(class);
                classes.entry(current).or_default();
            } else if let Some(rest) = line.strip_prefix("   ") {
                if let Some(list) = rest.strip_prefix("(no field; interfaces: ") {
                    for name in list.trim_end_matches(')').split(", ") {
                        classes.entry(current).or_default().push(name);
                    }
                } else if let Some((_, listener)) = rest.split_once(" <") {
                    classes
                        .entry(current)
                        .or_default()
                        .push(listener.trim_end_matches('>'));
                }
            }
        }
        assert!(classes.len() >= 76, "the extract has {} classes", classes.len());
        for entry in FABRIC_EVENTS {
            let listeners = classes
                .get(entry.interface)
                .unwrap_or_else(|| panic!("{}: no such Fabric class", entry.key()));
            if entry.constant.is_empty() {
                assert!(
                    listeners.contains(&entry.listener),
                    "{}: {} has no listener {}",
                    entry.key(),
                    entry.interface,
                    entry.listener
                );
            } else {
                let field = format!("{} <{}>", entry.constant, entry.listener);
                let line = format!("   {field}");
                assert!(
                    text.lines().any(|l| l == line),
                    "{}: {} has no field {field}",
                    entry.key(),
                    entry.interface
                );
            }
        }
    }

    #[test]
    fn a_listener_interface_finds_its_entry() {
        assert_eq!(for_listener("ServerTickEvents", "EndTick")[0].hook, "server_tick");
        assert_eq!(for_listener("UseBlockCallback", "UseBlockCallback")[0].hook, "right_click_block");
        assert_eq!(for_listener("ServerLivingEntityEvents", "MobConversion").len(), 2);
        assert_eq!(for_listener("ServerTickEvents", "StartLevelTick")[0].hook, "level_tick_pre");
        assert_eq!(for_listener("ScreenKeyboardEvents", "AllowKeyPress")[0].hook, "screen_key_pressed_pre");
        assert_eq!(for_listener("GameRuleEvents", "ValueUpdate")[0].hook, "game_rule_changed");
        assert!(for_listener("ServerTickEvents", "Nope").is_empty());
    }

    #[test]
    fn an_event_field_finds_its_entry() {
        assert_eq!(for_constant("ServerLifecycleEvents", "SERVER_STARTING")[0].hook, "server_starting");
        assert!(for_constant("ServerLifecycleEvents", "SERVER_STOPPING").is_empty());
        assert!(for_constant("ScreenKeyboardEvents", "ALLOW_KEY_PRESS").is_empty());
    }

    #[test]
    fn a_class_alone_finds_its_entry_only_when_it_has_one() {
        let class = |name: &str| parse(name).expect("a loader class");
        let one = entries_for(&class("net/fabricmc/fabric/api/event/player/UseBlockCallback"));
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].hook, "right_click_block");
        // Several events: which one the mod meant is not known.
        assert!(entries_for(&class("net/fabricmc/fabric/api/client/screen/v1/ScreenKeyboardEvents")).is_empty());
        // The `Event` class itself is not a callback class.
        assert!(parse("net/fabricmc/fabric/api/event/Event").is_none());
        assert!(parse("net/neoforged/neoforge/event/tick/ServerTickEvent$Post").is_none());
    }

    #[test]
    fn the_catalog_comes_first() {
        let hints = hints_for_event(
            "net/fabricmc/fabric/api/client/event/lifecycle/v1/ClientTickEvents$EndTick",
        );
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].hook, "client_tick_post");
        assert_eq!(hints[0].origin, crate::ir::HookHintOrigin::OfficialCatalog);
        assert_eq!(hints[0].via, "ClientTickEvents.END_CLIENT_TICK");

        let hints = hints_for_event("net/neoforged/neoforge/event/tick/ServerTickEvent$Post");
        assert_eq!(hints[0].hook, "server_tick");
        assert_eq!(hints[0].origin, crate::ir::HookHintOrigin::OfficialCatalog);
        assert_eq!(hints[0].via, "ServerTickEvent.Post");
    }

    #[test]
    fn a_fabric_callback_the_catalog_omits_gets_a_hand_written_hint() {
        let hand = crate::ir::HookHintOrigin::HandWritten;
        let hints = hints_for_event(
            "net/fabricmc/fabric/api/event/lifecycle/v1/ServerTickEvents$EndTick",
        );
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].hook, "server_tick");
        assert_eq!(hints[0].origin, hand);
        assert_eq!(hints[0].via, "ServerTickEvent.Post");

        // The analyzer's fallback: the field, when the listener type is not
        // in the bytecode.
        let hints = hints_for_event(
            "net/fabricmc/fabric/api/event/lifecycle/v1/ServerTickEvents.END_SERVER_TICK",
        );
        assert_eq!(hints[0].hook, "server_tick");

        // A callback with one listener type.
        let hints = hints_for_event("net/fabricmc/fabric/api/event/player/UseBlockCallback");
        assert_eq!(hints[0].hook, "right_click_block");

        // Two hooks answer for one callback.
        let hints = hints_for_event("net/fabricmc/fabric/api/event/player/BlockEvents$UseItemOnCallback");
        let names: Vec<&str> = hints.iter().map(|h| h.hook.as_str()).collect();
        assert_eq!(names, ["use_item_on", "use_item_on_block"]);

        // The level tick is not the client tick.
        let hints = hints_for_event(
            "net/fabricmc/fabric/api/client/event/lifecycle/v1/ClientTickEvents$StartLevelTick",
        );
        assert_eq!(hints[0].hook, "level_tick_pre");
        assert_eq!(hints[0].origin, hand);
    }

    #[test]
    fn an_event_nobody_maps_gets_no_hint() {
        assert!(hints_for_event("net/neoforged/neoforge/network/event/RegisterPayloadHandlersEvent").is_empty());
        assert!(hints_for_event("net/fabricmc/fabric/api/event/registry/RegistryEntryAddedCallback").is_empty());
        assert!(hints_for_event("net/fabricmc/fabric/api/advancement/v1/AdvancementEvents$Replace").is_empty());
        assert!(hints_for_event("net/minecraft/server/MinecraftServer").is_empty());
        assert!(hints_for_event("net/fabricmc/fabric/api/event/Event").is_empty());
        // A name from another loader is not read as a NeoForge rename.
        assert!(hints_for_event("net/minecraftforge/event/level/BlockEvent$BreakEvent").is_empty());
    }

    #[test]
    fn a_quilt_class_is_matched_by_its_names_and_says_so() {
        let internal = "org/quiltmc/qsl/lifecycle/api/event/ServerTickEvents$EndTick";
        let hints = hints_for_event(internal);
        assert_eq!(hints[0].hook, "server_tick");
        assert_eq!(hints[0].origin, crate::ir::HookHintOrigin::HandWritten);
        let lines = explain(internal);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("matched by its names alone"), "{lines:?}");
        assert!(lines[0].contains("ServerTickEvents.END_SERVER_TICK -> server_tick, exact"));
    }

    #[test]
    fn a_vanilla_method_keeps_its_official_hint() {
        let hints = hints_for_method("net/minecraft/world/level/block/state/BlockBehaviour", "useItemOn");
        assert_eq!(hints[0].hook, "use_item_on");
        assert_eq!(hints[0].origin, crate::ir::HookHintOrigin::OfficialCatalog);
        assert_eq!(hints[0].via, "vanilla:BlockBehaviour.useItemOn");
        assert!(hints_for_method("net/minecraft/world/level/block/Block", "use").is_empty());
    }

    #[test]
    fn every_rename_names_a_hook_the_catalog_declares_for_the_new_name() {
        for entry in NEOFORGE_RENAMED {
            let sample = if entry.prefix {
                format!("{}.Background", entry.old)
            } else {
                entry.old.to_owned()
            };
            assert!(
                crate::hooks::for_event(&sample).is_empty()
                    && crate::hooks::for_event_family(&sample).is_empty(),
                "{sample}: the catalog declares the old name itself"
            );
            let new = if entry.prefix {
                format!("{}.Background", entry.new)
            } else {
                entry.new.to_owned()
            };
            assert!(
                !crate::hooks::for_event(&new).is_empty(),
                "{new}: the catalog declares no hook"
            );
        }
    }

    #[test]
    fn an_old_neoforge_name_gets_the_hook_of_its_new_one() {
        let internal = "net/neoforged/neoforge/event/level/BlockEvent$BreakEvent";
        let hints = hints_for_event(internal);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].hook, "break_block");
        assert_eq!(hints[0].origin, crate::ir::HookHintOrigin::HandWritten);
        assert_eq!(hints[0].via, "BreakBlockEvent");
        let lines = explain(internal);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("BlockEvent.BreakEvent is BreakBlockEvent since NeoForge 26.1 -> break_block"), "{lines:?}");

        let hints = renamed_hints(
            "net/neoforged/neoforge/client/event/ContainerScreenEvent$Render$Background",
        );
        assert_eq!(hints[0].hook, "screen_render_background");
        assert_eq!(hints[0].via, "ScreenEvent.Render.Background");

        // The new name is the catalog's own.
        let hints = hints_for_event("net/neoforged/neoforge/event/level/BlockEvent$BreakEvent".replace("BlockEvent$BreakEvent", "BreakBlockEvent").as_str());
        assert_eq!(hints[0].origin, crate::ir::HookHintOrigin::OfficialCatalog);
    }
}
