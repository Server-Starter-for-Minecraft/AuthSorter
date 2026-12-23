package authsorter.mcpl;

import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import org.geysermc.mcprotocollib.network.packet.Packet;
import org.geysermc.mcprotocollib.network.packet.PacketRegistry;
import org.geysermc.mcprotocollib.protocol.codec.MinecraftCodec;
import org.geysermc.mcprotocollib.protocol.data.ProtocolState;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HexFormat;
import java.util.List;

/**
 * Regression check against Geyser's own protocol library (MCProtocolLib inside Geyser-Standalone.jar):
 * decodes every clientbound login packet the shim sent (dumped by `fakegeyser --dump-login`) exactly as
 * Geyser would, and fails on any decode error or unread trailing bytes.
 * Usage: java -cp Geyser-Standalone.jar;build/classes authsorter.mcpl.McplLoginCheck dump.txt
 */
public final class McplLoginCheck {
    public static void main(String[] args) throws Exception {
        PacketRegistry login = MinecraftCodec.CODEC.getCodec(ProtocolState.LOGIN);
        System.out.println("MCProtocolLib: Minecraft " + MinecraftCodec.CODEC.getMinecraftVersion()
                + " (protocol " + MinecraftCodec.CODEC.getProtocolVersion() + ")");
        List<String> lines = Files.readAllLines(Path.of(args[0]));
        int n = 0, bad = 0;
        boolean sawFinished = false;
        for (String line : lines) {
            if (line.isBlank()) continue;
            ByteBuf buf = Unpooled.wrappedBuffer(HexFormat.of().parseHex(line.trim()));
            int id = readVarInt(buf);
            n++;
            try {
                Packet p = login.createClientboundPacket(id, buf);
                String name = p.getClass().getSimpleName();
                if (buf.readableBytes() != 0) {
                    System.out.println("FAIL " + name + ": " + buf.readableBytes() + " unread bytes");
                    bad++;
                } else {
                    System.out.println("ok   " + p);
                }
                if (name.equals("ClientboundLoginFinishedPacket")) sawFinished = true;
            } catch (Exception e) {
                System.out.println("FAIL id=0x" + Integer.toHexString(id) + ": " + e);
                bad++;
            }
        }
        if (!sawFinished) {
            System.out.println("FAIL no LoginFinished in dump");
            bad++;
        }
        System.out.println(bad == 0 ? "MCPL_CHECK_PASSED (" + n + " packets)" : "MCPL_CHECK_FAILED (" + bad + " of " + n + ")");
        System.exit(bad == 0 ? 0 : 1);
    }

    private static int readVarInt(ByteBuf b) {
        int out = 0;
        for (int i = 0; i < 5; i++) {
            int x = b.readByte();
            out |= (x & 0x7F) << (7 * i);
            if ((x & 0x80) == 0) return out;
        }
        throw new IllegalArgumentException("VarInt too long");
    }
}
