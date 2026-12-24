package authsorter.agent;

import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassModel;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.CodeElement;
import java.lang.classfile.CodeTransform;
import java.lang.classfile.MethodModel;
import java.lang.classfile.MethodTransform;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.nio.charset.StandardCharsets;
import java.security.ProtectionDomain;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import static java.lang.constant.ConstantDescs.CD_String;
import static java.lang.constant.ConstantDescs.CD_void;

/**
 * Geyser side (-javaagent:authsorter-agent.jar=role=geyser;control=...;secret=...).
 *
 * <p>Geyser sends each Bedrock skin to the GeyserMC Global API over a websocket, and the API answers
 * with a SKIN_UPLOADED event (event_id 3) that carries the Mojang-signed textures. Geyser itself
 * only forwards that result to the server after the player has spawned. This tap reads the
 * websocket message as it arrives and reports it to the shim, which holds the login for it.
 *
 * <p>Coupling to Geyser is kept to one point: the onMessage(String) method of Geyser's subclass of
 * the Java-WebSocket client {@code org.java_websocket.client.WebSocketClient}. The message format is
 * the Global API's own JSON, not a Geyser internal.
 *
 * <p>Hook status: the tap tells the shim whether that hook succeeded ({@code H2 ... hooked TAP_OK}) or
 * failed ({@code H2 ... failed TAP_NOT_FOUND|TAP_ERROR}); the shim only holds logins for skins when it
 * is hooked. A failure is also logged as {@code SKIN_TAP_FAILED code=...} so a Geyser change is noticed.
 */
public final class GeyserSkinTap implements ClassFileTransformer {
    private static final String WS_CLIENT = "org/java_websocket/client/WebSocketClient";
    private static final byte[] WS_NEEDLE = WS_CLIENT.getBytes(StandardCharsets.UTF_8);
    private static final ClassDesc TAP = ClassDesc.of("authsorter.agent.GeyserSkinTap");

    private static final Pattern EVENT = Pattern.compile("\"event_id\"\\s*:\\s*(\\d+)");
    private static final Pattern SUCCESS = Pattern.compile("\"success\"\\s*:\\s*(true|false)");
    private static final Pattern XUID = Pattern.compile("\"xuid\"\\s*:\\s*\"?(\\d+)");
    private static final Pattern VALUE = Pattern.compile("\"value\"\\s*:\\s*\"([^\"]+)\"");
    private static final Pattern SIG = Pattern.compile("\"signature\"\\s*:\\s*\"([^\"]+)\"");
    private static final Pattern BASE64 = Pattern.compile("[A-Za-z0-9+/=]+");

    /** How long after start-up Geyser's skin-upload websocket class must have been hooked (arg tapDeadline, seconds). */
    static volatile long hookDeadlineMs = 60_000;

    private static volatile ShimClient shim;
    private static final Object STATUS_LOCK = new Object();
    private static String state = "pending", code = "TAP_PENDING", detail = "";
    private static final ExecutorService SENDER = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "AuthSorter skin tap");
        t.setDaemon(true);
        return t;
    });

    static void install(Instrumentation inst, Map<String, String> cfg) throws Exception {
        shim = BedrockHook.shimFromConfig(cfg);
        if (cfg.containsKey("tapDeadline")) hookDeadlineMs = Long.parseLong(cfg.get("tapDeadline")) * 1000;
        inst.addTransformer(new GeyserSkinTap(), false);
        inst.addTransformer(new GeyserSkinPreload(), false);
        Thread hello = new Thread(GeyserSkinTap::statusLoop, "AuthSorter skin tap status");
        hello.setDaemon(true);
        hello.start();
        Log.out("Geyser skin tap loaded (control=" + shim.describe() + ")");
    }

    /** Records the hook result (first result wins; later successes do not hide an error). */
    static void setStatus(String newState, String newCode, String newDetail) {
        synchronized (STATUS_LOCK) {
            if (!state.equals("pending")) return;
            state = newState;
            code = newCode;
            detail = newDetail;
            STATUS_LOCK.notifyAll();
        }
        if (newState.equals("hooked")) {
            Log.out("SKIN_TAP_OK hooked " + newDetail);
        } else {
            Log.err("SKIN_TAP_FAILED code=" + newCode + " " + newDetail
                    + " -- Bedrock skins will not be waited for at login (check the Geyser version)");
        }
    }

    /**
     * Reports the hook status to the shim: at once when it is known, then every 30 s (so a restarted
     * shim learns it again). Declares TAP_NOT_FOUND if Geyser's websocket was not hooked in time.
     */
    private static void statusLoop() {
        long deadline = System.currentTimeMillis() + hookDeadlineMs;
        boolean acked = false;
        while (true) {
            String st, c, d;
            synchronized (STATUS_LOCK) {
                long now = System.currentTimeMillis();
                if (state.equals("pending") && now < deadline) {
                    try {
                        STATUS_LOCK.wait(deadline - now);
                    } catch (InterruptedException e) {
                        return;
                    }
                    continue;
                }
            }
            if (isPending()) {
                setStatus("failed", "TAP_NOT_FOUND", "no subclass of " + WS_CLIENT.replace('/', '.')
                        + " with onMessage(String) under org.geysermc was loaded within " + hookDeadlineMs / 1000
                        + " s (Geyser changed, or Geyser is not in floodgate mode)");
            }
            synchronized (STATUS_LOCK) {
                st = state;
                c = code;
                d = detail;
            }
            boolean ok = shim.tapStatus(st, c, d);
            if (ok && !acked) Log.out("shim acknowledged the skin tap status (" + st + ")");
            acked |= ok;
            try {
                Thread.sleep(ok ? 30_000 : 2_000);
            } catch (InterruptedException e) {
                return;
            }
        }
    }

    private static boolean isPending() {
        synchronized (STATUS_LOCK) {
            return state.equals("pending");
        }
    }

    /** Called (injected) at the start of Geyser's websocket onMessage(String). Must never throw. */
    public static void onMessage(String json) {
        try {
            Result r = parse(json);
            if (r == null) return;
            SENDER.execute(() -> {
                boolean sent = shim.reportSkin(r.xuid(), r.ok(), r.value(), r.signature());
                Log.out("skin upload result for xuid " + r.xuid() + ": " + (r.ok() ? "signed textures" : "failed")
                        + (sent ? " (sent to shim)" : " (shim unreachable)"));
            });
        } catch (Throwable t) {
            Log.err("skin tap error: " + t);
        }
    }

    /** One SKIN_UPLOADED result; value/signature are null when ok is false. */
    record Result(String xuid, boolean ok, String value, String signature) {}

    /** Parses a Global API websocket message; null unless it is a SKIN_UPLOADED event with an xuid. */
    static Result parse(String json) {
        if (json == null) return null;
        Matcher ev = EVENT.matcher(json);
        if (!ev.find() || !"3".equals(ev.group(1))) return null; // 3 = SKIN_UPLOADED
        Matcher x = XUID.matcher(json);
        if (!x.find()) return null;
        Matcher s = SUCCESS.matcher(json);
        boolean success = s.find() && "true".equals(s.group(1));
        Matcher v = VALUE.matcher(json), g = SIG.matcher(json);
        String value = success && v.find() ? unescape(v.group(1)) : null;
        String sig = success && g.find() ? unescape(g.group(1)) : null;
        if (value == null || sig == null) return new Result(x.group(1), false, null, null);
        return new Result(x.group(1), true, value, sig);
    }

    /** JSON string body -> plain base64, or null if it is not base64 after unescaping "\\/". */
    static String unescape(String s) {
        String u = s.replace("\\/", "/");
        return BASE64.matcher(u).matches() ? u : null;
    }

    @Override
    public byte[] transform(Module module, ClassLoader loader, String className, Class<?> redefined,
                            ProtectionDomain pd, byte[] buf) {
        if (className == null || !className.startsWith("org/geysermc/") || !HasJoinedTransformer.contains(buf, WS_NEEDLE)) return null;
        try {
            ClassModel cm = ClassFile.of().parse(buf);
            if (cm.superclass().isEmpty() || !cm.superclass().get().asInternalName().equals(WS_CLIENT)) return null;
            boolean has = cm.methods().stream().anyMatch(GeyserSkinTap::isOnMessage);
            if (!has) return null;
            ClassHierarchyResolver r = ClassHierarchyResolver.defaultResolver()
                    .orElse(ClassHierarchyResolver.ofResourceParsing(loader));
            ClassTransform ct = (clb, cle) -> {
                if (cle instanceof MethodModel mm && isOnMessage(mm)) {
                    clb.transformMethod(mm, MethodTransform.transformingCode(new CodeTransform() {
                        @Override
                        public void atStart(CodeBuilder b) {
                            b.aload(1).invokestatic(TAP, "onMessage", MethodTypeDesc.of(CD_void, CD_String));
                        }

                        @Override
                        public void accept(CodeBuilder b, CodeElement e) {
                            b.with(e);
                        }
                    }));
                } else {
                    clb.with(cle);
                }
            };
            byte[] out = ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(r)).transformClass(cm, ct);
            setStatus("hooked", "TAP_OK", className.replace('/', '.') + ".onMessage(String)");
            return out;
        } catch (Throwable t) {
            setStatus("failed", "TAP_ERROR", "could not instrument " + className.replace('/', '.') + ": " + t);
            return null;
        }
    }

    private static boolean isOnMessage(MethodModel m) {
        return m.methodName().equalsString("onMessage") && m.methodType().equalsString("(Ljava/lang/String;)V")
                && m.code().isPresent();
    }
}
