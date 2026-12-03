package net.minecraftforge.registries;
import java.util.function.Supplier;
import net.minecraft.core.Registry;
public class DeferredRegister<T> {
    public static <T> DeferredRegister<T> create(Registry<T> registry, String modid) { return null; }
    public RegistryObject<T> register(String name, Supplier<? extends T> supplier) { return null; }
}
