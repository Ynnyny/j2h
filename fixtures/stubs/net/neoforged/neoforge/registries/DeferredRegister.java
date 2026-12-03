package net.neoforged.neoforge.registries;
import java.util.function.Supplier;
import net.minecraft.core.Registry;
public class DeferredRegister<T> {
    public static <T> DeferredRegister<T> create(Registry<T> registry, String modid) { return null; }
    public <I extends T> DeferredHolder<T, I> register(String name, Supplier<? extends I> supplier) { return null; }
}
