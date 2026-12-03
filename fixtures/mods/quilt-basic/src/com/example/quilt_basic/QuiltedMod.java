package com.example.quilt_basic;

import net.minecraft.core.Registry;
import net.minecraft.core.registries.Registries;
import net.minecraft.util.Identifier;
import net.minecraft.world.item.Item;
import org.quiltmc.loader.api.ModInitializer;
import org.quiltmc.qsl.command.api.CommandRegistrationCallback;
import org.quiltmc.qsl.lifecycle.api.event.ServerTickEvents;

public class QuiltedMod implements ModInitializer {
    @Override
    public void onInitialize() {
        Registry.register(Registries.ITEM, new Identifier("quilt_basic", "ruby"), new Item(new Item.Properties()));
        ServerTickEvents.END.register(server -> {
            int ticks = server.getTickCount();
        });
        CommandRegistrationCallback.EVENT.register((dispatcher, access, environment) -> {
        });
    }
}
