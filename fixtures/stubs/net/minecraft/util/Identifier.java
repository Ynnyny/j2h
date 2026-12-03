package net.minecraft.util;
public final class Identifier {
    private final String id;
    public Identifier(String namespace, String path) { this.id = namespace + ":" + path; }
    public static Identifier of(String id) { return new Identifier(id.split(":")[0], id.split(":")[1]); }
    public String toString() { return id; }
}
