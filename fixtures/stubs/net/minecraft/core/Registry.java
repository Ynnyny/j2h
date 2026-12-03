package net.minecraft.core;
import net.minecraft.util.Identifier;
public interface Registry<T> {
    static <T> Registry<T> register(Registry<T> registry, Identifier id, T entry) { return registry; }
}
