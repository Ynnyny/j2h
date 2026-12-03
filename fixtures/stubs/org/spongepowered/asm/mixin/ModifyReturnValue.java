package org.spongepowered.asm.mixin;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME) @Target(ElementType.METHOD)
public @interface ModifyReturnValue { String[] method() default {}; At[] at() default {}; boolean cancellable() default false; int index() default -1; }
