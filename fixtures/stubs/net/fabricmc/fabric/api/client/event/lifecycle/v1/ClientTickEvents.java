package net.fabricmc.fabric.api.client.event.lifecycle.v1;
import net.fabricmc.fabric.api.event.Event;
import net.fabricmc.fabric.api.event.EventFactory;
import net.minecraft.client.Minecraft;
public interface ClientTickEvents {
    interface EndTick { void onEndTick(Minecraft client); }
    Event<EndTick> END_TICK = EventFactory.createArrayBacked(EndTick.class);
}
