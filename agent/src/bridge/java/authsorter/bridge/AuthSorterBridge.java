package authsorter.bridge;

import java.net.InetAddress;
import java.util.function.Function;

/**
 * Loaded by the bootstrap class loader so that the injected call in
 * {@code hasJoinedServer} resolves from any class loader / module layer
 * (vanilla bundler, Paper, Fabric Knot, Forge/NeoForge module layers).
 * Only java.base types appear in its signature.
 */
public final class AuthSorterBridge {
    public static volatile Function<Object[], Object> hook;

    private AuthSorterBridge() {}

    /** Returns a ProfileResult (as Object) to short-circuit, or null to run the original method. */
    public static Object onHasJoined(Object service, String name, String serverId, InetAddress address) {
        Function<Object[], Object> h = hook;
        if (h == null) return null;
        try {
            return h.apply(new Object[]{service, name, serverId, address});
        } catch (Throwable t) {
            System.err.println("[AuthSorter] hook failed, falling back to vanilla auth: " + t);
            return null;
        }
    }
}
