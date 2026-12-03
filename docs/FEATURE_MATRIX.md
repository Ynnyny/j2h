# Feature matrix

What the analyzer reads out of a mod jar, and how sure it is. Confidence levels follow the
analyzer's own scale:

- **certain** — read from a descriptor, an annotation or a class name.
- **derived** — read through a generic signature, or a nearby instruction.
- **heuristic** — a rule of thumb; recorded so a person can check it.

Every fact keeps the evidence it came from. What cannot be read is recorded as an
uncertainty, never guessed.

## Loader metadata

| What | Fabric | Quilt | NeoForge | Forge | Read from |
| --- | --- | --- | --- | --- | --- |
| Id, version, name, description, authors, contact, licence, icon | yes | yes | yes | yes | the loader descriptor |
| Minecraft, loader and Java version requirements | yes | yes | yes | yes | `depends`, `[[dependencies.<id>]]` |
| Dependencies: kind, version range, side | yes | yes | yes | yes | `depends` / `recommends` / `suggests` / `conflicts` / `breaks`; `type` or legacy `mandatory` |
| Entry points | yes | yes | yes | yes | `entrypoints`; the `[[mods]]` class |
| Mixin configs | yes | yes | yes | yes | `mixins`; the manifest's `MixinConfigs` |
| Nested jars | yes | yes | — | — | `jars`; `META-INF/jars` |
| Access widener | yes | yes | — | — | `accessWidener` |
| Access transformer | — | — | yes | yes | `accessTransformer` |
| Side | yes | yes | yes | yes | `environment`; `side` |
| Legacy descriptor | — | — | — | yes | `mcmod.info` |

The descriptors are tried in the order Quilt, Fabric, NeoForge, Forge, legacy. A jar with
no loader metadata, or with metadata that does not parse, is not an error: the loader is
`unknown`, the id is empty and the reason is a warning.

## Classes

| What | How | Confidence |
| --- | --- | --- |
| Java version | class file major version | certain |
| Mod id | `@Mod("id")` | certain |
| Entry points | the loader interface a class implements, or the descriptor's entry point value | certain |
| Side | the entry point, client-only or server-only classes the class names | derived |
| Game kind | package and name of the superclass or interface: block, item, block entity, entity, menu, screen, renderer, … | certain |
| Overridden game methods | name and descriptor against the game class in a dependency jar | certain |
| Overridden game methods | the same, when the game class is not in any dependency jar | heuristic |
| Unresolved classes | classes named that are neither the mod's own, nor in a dependency jar, nor JDK classes | certain |

A class whose name is an intermediary or SRG name (`class_1234`) is marked unreadable.

## Events

| Mechanism | Loaders | Event type from | Listener from |
| --- | --- | --- | --- |
| `@SubscribeEvent` method | Forge, NeoForge | the method's first parameter | the method |
| `IEventBus.addListener(Consumer)` | Forge, NeoForge | the first parameter of the functional interface method, named by the lambda's bootstrap method | the method reference or lambda body |
| `Event<T>.register(listener)` | Fabric, Quilt | the type of the argument; otherwise the `Event<T>` signature in the dependency jar | the same |
| Static `register(listener)` on a callback interface | all | the parameter type | the same |

A subscription is marked as changing the outcome when the listener's body calls `cancel`,
`setCanceled`, `setResult`, `setReturnValue` or `setAccepted`.

Uncertainties: `event_without_parameter`, `listener_without_target`,
`event_generic_unresolved`.

## Registrations

| Form | Registry from | Id from | Registered class from |
| --- | --- | --- | --- |
| `Registry.register(Registries.X, id, value)` | the `Registries` field passed as the first argument | the `Identifier` / `ResourceLocation` constructor just before the call | the value's type on the stack; otherwise what the static field it was read from was initialised with |
| `DeferredRegister.create(registry, modid)` | the first argument | the second argument | — |
| `deferredRegister.register(name, supplier)` | the generic signature of the mod's field the register was read from | the first argument | the `new` in the supplier |
| `new` of a class that extends a game class | the kind of the game class | — | the class |

## Mixins

| What | How | Confidence |
| --- | --- | --- |
| Targets | `@Mixin` value and targets | certain |
| Handlers | `@Inject`, `@Redirect`, `@ModifyArg`, `@ModifyArgs`, `@ModifyVariable`, `@ModifyConstant`, `@ModifyExpressionValue`, `@ModifyReturnValue`, `@WrapOperation`, `@WrapWithCondition`, `@WrapMethod`, `@Overwrite` | certain |
| Injection points | the `@At` values of each handler | certain |
| Cancellable handlers | `cancellable = true` | certain |
| Shadows | members annotated `@Shadow` | certain |
| Configs and refmaps | the configs the metadata names, the configs in the jar, and the refmaps those name | certain |
| Which classes a config applies | the config's `mixins`, `client`, `server` lists | certain |

## Behaviour and API use

| What | How | Confidence |
| --- | --- | --- |
| Methods that replace game methods | see Classes | certain or heuristic |
| Networking | payload registration and handler APIs of the loader | certain |
| Commands | command registration callbacks and Brigadier | certain |
| Capabilities | NeoForge `Capabilities` | certain |
| Attachments | NeoForge `AttachmentType` | certain |
| Config | `ForgeConfigSpec`, `ModConfig` | certain |
| Reflection | `Class.forName`, `Method.invoke` and the like | certain |
| Dynamic calls | dynamic call sites that are not plain lambdas | certain |
| Call graph | calls between the mod's own methods, and the lambdas and method references it makes | certain |
| API usage per root | classes and members used, per API root (`minecraft`, `fabric`, `forge`, `neoforge`, `quilt`, `mixin`, `java`) | certain |

## Resources

Every non-class entry is classified by kind and namespace: blockstates, block models, item
models, item definitions, textures, language files, sounds, fonts, particles, shaders,
recipes, loot tables, tags, advancements, worldgen, structures, dimensions, biome
modifiers, damage types, predicates, item modifiers, loot functions, loot modifiers, mixin
configs, refmaps, access wideners and transformers, services, pack metadata, the manifest,
licences, nested jars and module info.

Data files are parsed as JSON far enough to record the references between them: a recipe
names its ingredients and result, a tag its members, a placed feature the feature it
places, a loot table the blocks and items it drops.

## Not detected

- **Obfuscation.** A mod that has not been remapped is read only as far as its names
  allow.
- **Nested jars.** Their classes are counted, not analyzed.
- **Inter-procedural data flow.** The analyzer follows one method's stack and one step
  back from a call. A value that passes through three helpers is unknown.
- **Mixin application.** Injection points are recorded as written; the analyzer does not
  resolve them to game instructions or check that a target exists.
- **Access wideners and transformers.** Recorded by path, not parsed or applied.
- **Registration through custom helpers.** A mod that wraps registration in its own
  method is seen only through the `new` of the registered class.
- **Schema validation.** Resource JSON is read for references, not checked against the
  game's schemas.
- **Kotlin and Scala mods.** Not tested.
