package com.example.neoforge_basic;

import net.minecraft.core.registries.Registries;
import net.minecraft.world.level.block.Block;
import net.neoforged.bus.api.SubscribeEvent;
import net.neoforged.fml.common.Mod;
import net.neoforged.neoforge.attachment.AttachmentType;
import net.neoforged.neoforge.capabilities.Capabilities;
import net.neoforged.neoforge.common.NeoForge;
import net.neoforged.neoforge.event.RegisterCommandsEvent;
import net.neoforged.neoforge.event.entity.player.PlayerInteractEvent;
import net.neoforged.neoforge.event.level.BlockEvent;
import net.neoforged.neoforge.event.tick.ServerTickEvent;
import net.neoforged.neoforge.network.event.RegisterPayloadHandlersEvent;
import net.neoforged.neoforge.registries.DeferredHolder;
import net.neoforged.neoforge.registries.DeferredRegister;

@Mod("neoforge_basic")
public class NeoForgeBasic {
    public static final DeferredRegister<Block> BLOCKS = DeferredRegister.create(Registries.BLOCK, "neoforge_basic");
    public static final DeferredHolder<Block, Block> RUBY_BLOCK = BLOCKS.register("ruby_block", () -> new Block(new Block.Properties()));
    public static final AttachmentType<Integer> COUNTER = new AttachmentType<>();

    public NeoForgeBasic() {
        NeoForge.EVENT_BUS.addListener(this::onServerTick);
        NeoForge.EVENT_BUS.addListener(NeoForgeBasic::onRegisterCommands);
        NeoForge.EVENT_BUS.addListener(this::onInteract);
    }

    @SubscribeEvent
    public void onBlockBreak(BlockEvent.BreakEvent event) {
        Object handler = Capabilities.ItemHandler.BLOCK;
        event.setCanceled(true);
    }

    @SubscribeEvent
    public void onRegisterPayloads(RegisterPayloadHandlersEvent event) {
        event.registrar("1").playToClient(null, null, (payload, context) -> {
        });
    }

    private void onServerTick(ServerTickEvent.Post event) {
    }

    private void onInteract(PlayerInteractEvent event) {
        event.setCanceled(true);
    }

    private static void onRegisterCommands(RegisterCommandsEvent event) {
    }
}
