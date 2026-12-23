import org.geysermc.mcprotocollib.protocol.codec.MinecraftCodec;

/** Prints "<Minecraft version> <protocol>" that a Geyser build speaks. Usage: java -cp Geyser-Standalone.jar GeyserTarget.java */
public final class GeyserTarget {
    public static void main(String[] args) {
        System.out.println(MinecraftCodec.CODEC.getMinecraftVersion() + " " + MinecraftCodec.CODEC.getProtocolVersion());
    }
}
