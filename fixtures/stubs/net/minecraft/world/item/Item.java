package net.minecraft.world.item;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.Level;
public class Item {
    public Item(Properties properties) {}
    public InteractionResult use(Level level, Player player, InteractionHand hand) { return InteractionResult.PASS; }
    public static class Properties { public Properties() {} }
}
