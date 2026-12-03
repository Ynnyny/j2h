package com.example.fabric_basic;

import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.command.v2.CommandRegistrationCallback;
import net.fabricmc.fabric.api.networking.v1.PayloadTypeRegistry;
import net.minecraft.core.Registry;
import net.minecraft.core.registries.Registries;
import net.minecraft.util.Identifier;
import net.minecraft.world.item.Item;
import net.minecraft.world.level.block.Block;

public class ExampleMod implements ModInitializer {
    public static final String MOD_ID = "fabric_basic";
    public static final Block RUBY_BLOCK = new Block(new Block.Properties());
    public static final Item RUBY = new RubyItem(new Item.Properties());

    @Override
    public void onInitialize() {
        Registry.register(Registries.BLOCK, new Identifier(MOD_ID, "ruby_block"), RUBY_BLOCK);
        Registry.register(Registries.BLOCK, new Identifier(MOD_ID, "ruby_ore"), new RubyOreBlock(new Block.Properties()));
        Registry.register(Registries.ITEM, new Identifier(MOD_ID, "ruby"), RUBY);
        CommandRegistrationCallback.EVENT.register((dispatcher, access, environment) -> dispatcher.register(null));
        PayloadTypeRegistry.playS2C().register(RubyPayload.ID, null);
        try {
            Class.forName("com.example.fabric_basic.Hidden");
        } catch (ClassNotFoundException ignored) {
        }
    }
}
