package com.example.fabric_basic;

import net.minecraft.network.packet.CustomPayload;
import net.minecraft.util.Identifier;

public class RubyPayload implements CustomPayload {
    public static final CustomPayload.Id<RubyPayload> ID = new CustomPayload.Id<>(new Identifier("fabric_basic", "ruby"));

    @Override
    public CustomPayload.Id<? extends CustomPayload> type() {
        return ID;
    }
}
