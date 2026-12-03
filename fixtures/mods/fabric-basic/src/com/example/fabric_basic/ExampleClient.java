package com.example.fabric_basic;

import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.minecraft.client.Minecraft;

public class ExampleClient implements ClientModInitializer {
    private int ticks;

    @Override
    public void onInitializeClient() {
        ClientTickEvents.END_TICK.register(this::onEndTick);
    }

    private void onEndTick(Minecraft client) {
        ticks++;
    }
}
