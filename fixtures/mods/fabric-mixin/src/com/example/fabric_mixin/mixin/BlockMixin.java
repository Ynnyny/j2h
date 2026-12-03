package com.example.fabric_mixin.mixin;

import net.minecraft.core.BlockPos;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.BlockHitResult;
import org.spongepowered.asm.mixin.At;
import org.spongepowered.asm.mixin.Inject;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.ModifyArg;
import org.spongepowered.asm.mixin.Overwrite;
import org.spongepowered.asm.mixin.Redirect;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.CallbackInfoReturnable;

@Mixin(Block.class)
public abstract class BlockMixin {
    @Shadow
    private int shadowField;

    @Inject(method = "use", at = @At("HEAD"), cancellable = true)
    private void onUse(BlockState state, Level level, BlockPos pos, Player player, InteractionHand hand, BlockHitResult hit, CallbackInfoReturnable<InteractionResult> cir) {
        if (level.isClientSide()) {
            cir.setReturnValue(InteractionResult.PASS);
        }
    }

    @Redirect(method = "use", at = @At(value = "INVOKE", target = "Lnet/minecraft/world/level/Level;isClientSide()Z"))
    private boolean redirectIsClientSide(Level level) {
        return false;
    }

    @ModifyArg(method = "use", at = @At("INVOKE"), index = 0)
    private BlockPos modifyPos(BlockPos pos) {
        return pos;
    }

    @Overwrite
    public BlockState defaultBlockState() {
        return null;
    }
}
