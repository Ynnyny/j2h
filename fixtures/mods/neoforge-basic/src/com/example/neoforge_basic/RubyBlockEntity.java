package com.example.neoforge_basic;

import net.minecraft.world.level.block.entity.BlockEntity;

public class RubyBlockEntity extends BlockEntity {
    private int counter;

    public RubyBlockEntity(Object type, Object pos, Object state) {
        super(type, pos, state);
    }

    public void tick() {
        counter++;
        setChanged();
    }
}
