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
import java.lang.reflect.Method;
import java.security.ProtectionDomain;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

import static java.lang.constant.ConstantDescs.CD_Object;
import static java.lang.constant.ConstantDescs.CD_void;

/**
 * Geyser side: makes other players' skins right the first time a Bedrock player sees them.
 *
 * <p>When a player joins, Geyser adds them to the Bedrock player list at once. If their skin is not in
 * Geyser's cache yet, that first entry has a default skin, and the real one follows when the download ends.
 * Some clients (seen on Switch, 26.71) keep the default until they reconnect. This hook runs just before
 * Geyser handles the server's player info packet: it asks Geyser's own SkinProvider for the skins that are
 * not cached and waits for them, {@link #MAX_WAIT_MS} at most for the whole packet.
 *
 * <p>Only the connection of the Bedrock player who receives the packet waits. If Geyser changes, or a
 * download is slow or fails, Geyser carries on as it does without this hook.
 */
public final class GeyserSkinPreload implements ClassFileTransformer {
    static final long MAX_WAIT_MS = 1_500;

    private static final String TRANSLATOR =
            "org/geysermc/geyser/translator/protocol/java/entity/player/JavaPlayerInfoUpdateTranslator";
    private static final String TRANSLATE_DESC = "(Lorg/geysermc/geyser/session/GeyserSession;"
            + "Lorg/geysermc/mcprotocollib/protocol/packet/ingame/clientbound/ClientboundPlayerInfoUpdatePacket;)V";
    private static final ClassDesc SELF = ClassDesc.of("authsorter.agent.GeyserSkinPreload");

    private static volatile boolean disabled;

    /** Called (injected) at the start of Geyser's player info translator. Must never throw. */
    public static void beforePlayerInfo(Object packet) {
        if (disabled) return;
        try {
            List<CompletableFuture<?>> pending = Provider.INSTANCE.requestMissing(packet);
            if (pending.isEmpty()) return;
            long t0 = System.nanoTime();
            String result = "ready";
            try {
                CompletableFuture.allOf(pending.toArray(CompletableFuture[]::new)).get(MAX_WAIT_MS, TimeUnit.MILLISECONDS);
            } catch (TimeoutException e) {
                result = "not all ready (default skins are shown first)";
            }
            Log.out("skin preload: " + pending.size() + " texture(s) " + result + " after "
                    + (System.nanoTime() - t0) / 1_000_000 + " ms");
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        } catch (Throwable t) {
            disabled = true;
            Log.err("SKIN_PRELOAD_FAILED " + t + " -- turned off; players may have a default skin until the Bedrock player reconnects");
        }
    }

    /** Reflective access to the parts of Geyser that are used (the agent is not compiled against Geyser). */
    private static final class Provider {
        static final Provider INSTANCE = new Provider();

        private final Method cachedSkin, cachedCape, requestSkin, requestCape;

        private Provider() {
            try {
                Class<?> c = Class.forName("org.geysermc.geyser.skin.SkinProvider", true, ClassLoader.getSystemClassLoader());
                cachedSkin = method(c, "getCachedSkin", String.class);
                cachedCape = method(c, "getCachedCape", String.class);
                requestSkin = method(c, "requestSkin", UUID.class, String.class, boolean.class);
                requestCape = method(c, "requestCape", String.class, boolean.class);
            } catch (ReflectiveOperationException e) {
                throw new IllegalStateException(e);
            }
        }

        private static Method method(Class<?> c, String name, Class<?>... params) throws NoSuchMethodException {
            Method m = c.getDeclaredMethod(name, params);
            m.setAccessible(true);
            return m;
        }

        /** Starts the downloads that the packet's players need; returns the ones to wait for. */
        List<CompletableFuture<?>> requestMissing(Object packet) throws ReflectiveOperationException {
            List<CompletableFuture<?>> pending = new ArrayList<>();
            for (Object entry : (Object[]) call(packet, "getEntries")) {
                Object profile = call(entry, "getProfile");
                if (profile == null) continue; // not an "add player" entry
                UUID id = (UUID) call(profile, "getId");
                for (Map.Entry<?, ?> t : textures(profile).entrySet()) {
                    // Same key as Geyser's cache: SkinManager.GameProfileData changes the URL to https.
                    String url = ((String) call(t.getValue(), "getURL")).replaceFirst("^http://", "https://");
                    switch (String.valueOf(t.getKey())) {
                        case "SKIN" -> {
                            if (cachedSkin.invoke(null, url) == null)
                                pending.add((CompletableFuture<?>) requestSkin.invoke(null, id, url, true));
                        }
                        case "CAPE" -> {
                            if (cachedCape.invoke(null, url) == null)
                                pending.add((CompletableFuture<?>) requestCape.invoke(null, url, true));
                        }
                        default -> { } // elytra: Geyser does not use it
                    }
                }
            }
            return pending;
        }

        private static Map<?, ?> textures(Object profile) throws ReflectiveOperationException {
            try {
                Object m = profile.getClass().getMethod("getTextures", boolean.class).invoke(profile, false);
                return m == null ? Map.of() : (Map<?, ?>) m;
            } catch (java.lang.reflect.InvocationTargetException e) {
                return Map.of(); // a broken textures property of one player; Geyser falls back to a default skin
            }
        }

        private static Object call(Object o, String getter) throws ReflectiveOperationException {
            return o.getClass().getMethod(getter).invoke(o);
        }
    }

    @Override
    public byte[] transform(Module module, ClassLoader loader, String className, Class<?> redefined,
                            ProtectionDomain pd, byte[] buf) {
        if (!TRANSLATOR.equals(className)) return null;
        try {
            ClassModel cm = ClassFile.of().parse(buf);
            if (cm.methods().stream().noneMatch(GeyserSkinPreload::isTranslate)) {
                Log.err("SKIN_PRELOAD_FAILED translate method not found in " + className.replace('/', '.'));
                return null;
            }
            ClassHierarchyResolver r = ClassHierarchyResolver.defaultResolver()
                    .orElse(ClassHierarchyResolver.ofResourceParsing(loader));
            ClassTransform ct = (clb, cle) -> {
                if (cle instanceof MethodModel mm && isTranslate(mm)) {
                    clb.transformMethod(mm, MethodTransform.transformingCode(new CodeTransform() {
                        @Override
                        public void atStart(CodeBuilder b) {
                            b.aload(2).invokestatic(SELF, "beforePlayerInfo", MethodTypeDesc.of(CD_void, CD_Object));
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
            Log.out("SKIN_PRELOAD_OK hooked " + className.replace('/', '.') + ".translate");
            return out;
        } catch (Throwable t) {
            Log.err("SKIN_PRELOAD_FAILED could not instrument " + className.replace('/', '.') + ": " + t);
            return null;
        }
    }

    private static boolean isTranslate(MethodModel m) {
        return m.methodName().equalsString("translate") && m.methodType().equalsString(TRANSLATE_DESC)
                && m.code().isPresent();
    }
}
