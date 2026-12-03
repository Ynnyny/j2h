package net.neoforged.neoforge.network.registration;
import java.util.function.BiConsumer;
public class PayloadRegistrar {
    public PayloadRegistrar playToClient(Object type, Object reader, BiConsumer<Object, Object> handler) { return this; }
    public PayloadRegistrar playToServer(Object type, Object reader, BiConsumer<Object, Object> handler) { return this; }
}
