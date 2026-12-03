package net.minecraft.network.packet;
import net.minecraft.util.Identifier;
public interface CustomPayload {
    Id<? extends CustomPayload> type();
    final class Id<T extends CustomPayload> {
        private final Identifier id;
        public Id(Identifier id) { this.id = id; }
        public Identifier id() { return id; }
    }
}
