package net.minecraft.client.renderer.blockentity;
public interface BlockEntityRenderer<T> { void render(T blockEntity, float partialTick, Object poseStack, Object buffer, int light, int overlay); }
