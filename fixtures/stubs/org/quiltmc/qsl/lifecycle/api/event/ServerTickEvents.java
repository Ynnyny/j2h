package org.quiltmc.qsl.lifecycle.api.event;
import net.minecraft.server.MinecraftServer;
import org.quiltmc.qsl.base.api.event.Event;
import org.quiltmc.qsl.base.api.event.EventFactory;
public interface ServerTickEvents {
    interface End { void endServerTick(MinecraftServer server); }
    Event<End> END = EventFactory.createArrayBacked(End.class);
}
