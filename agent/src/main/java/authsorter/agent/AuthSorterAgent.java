package authsorter.agent;

import java.io.InputStream;
import java.lang.instrument.Instrumentation;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.HashMap;
import java.util.Map;
import java.util.function.Function;
import java.util.jar.JarFile;

/**
 * Server: -javaagent:authsorter-agent.jar=control=127.0.0.1:30067;secret=path/to/authsorter.secret;prefix=.;skins=true
 * Geyser: -javaagent:authsorter-agent.jar=role=geyser;control=127.0.0.1:30067;secret=path/to/authsorter.secret
 * (';' or ',' separated)
 */
public final class AuthSorterAgent {
    static final String TAG = "[AuthSorter] ";

    public static void premain(String args, Instrumentation inst) throws Exception {
        Map<String, String> cfg = parseArgs(args);
        if ("geyser".equals(cfg.get("role"))) {
            GeyserSkinTap.install(inst, cfg);
            return;
        }
        installBridge(inst);
        BedrockHook hook = BedrockHook.fromConfig(cfg);
        Class<?> bridge = Class.forName("authsorter.bridge.AuthSorterBridge", true, null);
        @SuppressWarnings("unchecked")
        Function<Object[], Object> f = hook;
        bridge.getField("hook").set(null, f);
        inst.addTransformer(new HasJoinedTransformer(inst), false);
        Log.out("agent loaded (control=" + hook.describe() + ")");
    }

    public static void agentmain(String args, Instrumentation inst) throws Exception {
        premain(args, inst);
    }

    private static void installBridge(Instrumentation inst) throws Exception {
        try (InputStream in = AuthSorterAgent.class.getResourceAsStream("/authsorter-bridge.jar")) {
            if (in == null) throw new IllegalStateException("bridge jar missing from agent");
            Path tmp = Files.createTempFile("authsorter-bridge", ".jar");
            tmp.toFile().deleteOnExit();
            Files.copy(in, tmp, StandardCopyOption.REPLACE_EXISTING);
            inst.appendToBootstrapClassLoaderSearch(new JarFile(tmp.toFile()));
        }
    }

    static Map<String, String> parseArgs(String args) {
        Map<String, String> m = new HashMap<>();
        if (args == null) return m;
        for (String kv : args.split("[;,]")) {
            int i = kv.indexOf('=');
            if (i > 0) m.put(kv.substring(0, i).trim(), kv.substring(i + 1).trim());
        }
        return m;
    }
}
