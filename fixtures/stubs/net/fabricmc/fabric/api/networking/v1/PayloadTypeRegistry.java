package net.fabricmc.fabric.api.networking.v1;
import net.minecraft.network.packet.CustomPayload;
public interface PayloadTypeRegistry {
    static PayloadTypeRegistry playS2C() { return null; }
    <T extends CustomPayload> void register(CustomPayload.Id<T> id, Object codec);
}
