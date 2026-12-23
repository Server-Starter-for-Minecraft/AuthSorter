package authsorter.agent;

import java.net.InetAddress;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HexFormat;
import java.util.Map;
import java.util.UUID;
import java.util.function.Function;

/**
 * Decides whether a hasJoinedServer call belongs to a Bedrock player registered by the shim.
 * Java Edition players are never touched: anything that does not match goes to the original
 * (Mojang) implementation.
 */
final class BedrockHook implements Function<Object[], Object> {
    private final ShimClient shim;
    private final String prefix;
    private final SkinFetcher skins;

    private BedrockHook(ShimClient shim, String prefix, SkinFetcher skins) {
        this.shim = shim;
        this.prefix = prefix;
        this.skins = skins;
    }

    static BedrockHook fromConfig(Map<String, String> cfg) throws Exception {
        boolean skinsOn = !"false".equalsIgnoreCase(cfg.getOrDefault("skins", "true"));
        return new BedrockHook(shimFromConfig(cfg), cfg.getOrDefault("prefix", "."), skinsOn ? new SkinFetcher() : null);
    }

    static ShimClient shimFromConfig(Map<String, String> cfg) throws Exception {
        String control = cfg.getOrDefault("control", "127.0.0.1:30067");
        String secretHex = System.getenv("AUTHSORTER_SECRET");
        if (cfg.containsKey("secret")) secretHex = Files.readString(Path.of(cfg.get("secret"))).trim();
        if (secretHex == null || secretHex.isBlank()) throw new IllegalArgumentException("AuthSorter: no secret configured");
        int i = control.lastIndexOf(':');
        String host = control.substring(0, i);
        int port = Integer.parseInt(control.substring(i + 1));
        if (!InetAddress.getByName(host).isLoopbackAddress()) throw new IllegalArgumentException("control must be loopback");
        return new ShimClient(host, port, HexFormat.of().parseHex(secretHex));
    }

    String describe() {
        return shim.describe() + ", prefix='" + prefix + "', skins=" + (skins != null);
    }

    @Override
    public Object apply(Object[] a) {
        Object service = a[0];
        String name = (String) a[1];
        String serverHash = (String) a[2];
        InetAddress addr = (InetAddress) a[3];
        // Fast path: Mojang names are [A-Za-z0-9_], so Java players never carry the prefix.
        if (name == null || serverHash == null || prefix.isEmpty() || !name.startsWith(prefix)) return null;
        // The server only passes the address when prevent-proxy-connections=true; when it does,
        // a Bedrock login must come from the local shim.
        if (addr != null && !addr.isLoopbackAddress()) {
            Log.out("prefixed login '" + name + "' from non-loopback " + addr + " -> vanilla auth");
            return null;
        }
        ShimClient.Answer ans = shim.query(name, serverHash);
        if (ans == null) return null; // not ours: let Mojang decide (it will reject)
        long xuid = ans.xuid();
        UUID uuid = new UUID(0L, xuid);
        String[] tex = null;
        String source = "none";
        if (skins != null && ans.value() != null) {
            tex = new String[]{ans.value(), ans.signature()};
            source = "signed, from Geyser upload";
        } else if (skins != null) {
            tex = skins.fetch(xuid); // fallback: GeyserMC Global API lookup
            if (tex != null) source = "signed, from Global API";
        }
        try {
            Object result = ProfileFactory.create(service.getClass().getClassLoader(), uuid, name, tex);
            Log.out("accepted Bedrock player " + name + " (xuid " + Long.toUnsignedString(xuid) + ", uuid " + uuid
                    + ", skin " + source + ")");
            return result;
        } catch (ReflectiveOperationException e) {
            Log.err("could not build profile: " + e);
            return null;
        }
    }
}
