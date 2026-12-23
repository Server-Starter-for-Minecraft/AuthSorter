package authsorter.wsredirect;

import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeTransform;
import java.lang.classfile.instruction.ConstantInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;

/**
 * TEST ONLY. Points Geyser's Global API websocket (skin uploads) at a local fake server, so bots that
 * have no Xbox account can exercise the skin-upload path without sending anything to api.geysermc.org.
 * Bots also need validate-bedrock-login: false, and then Geyser does not start its skin uploader, so this
 * agent also makes GeyserImpl start the uploader regardless (only that check in GeyserImpl; the login check
 * itself stays off). Never use this outside a loopback test.
 * Usage: -javaagent:ws-redirect.jar=ws://127.0.0.1:30078/ws
 */
public final class WsRedirect {
    private static final String CONSTANTS = "org/geysermc/geyser/Constants";
    private static final String GEYSER_IMPL = "org/geysermc/geyser/GeyserImpl";

    public static void premain(String arg, Instrumentation inst) {
        String target = arg == null || arg.isBlank() ? "ws://127.0.0.1:30078/ws" : arg.trim();
        inst.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader l, String name, Class<?> c, ProtectionDomain pd, byte[] bytes) {
                if (GEYSER_IMPL.equals(name)) return forceUploader(l, bytes);
                if (!CONSTANTS.equals(name)) return null;
                try {
                    CodeTransform ct = (cob, e) -> {
                        if (e instanceof ConstantInstruction ci && ci.constantValue() instanceof String s
                                && s.startsWith("wss://") && s.contains("geysermc.org/ws")) {
                            cob.ldc(target);
                            System.out.println("[ws-redirect] " + s + " -> " + target);
                        } else {
                            cob.with(e);
                        }
                    };
                    ClassFile cf = ClassFile.of();
                    return cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethodBodies(ct));
                } catch (Throwable t) {
                    System.out.println("[ws-redirect] FAILED " + t);
                    return null;
                }
            }
        });
    }

    /** In GeyserImpl, makes every validateBedrockLogin() call return true (it gates the skin uploader). */
    private static byte[] forceUploader(ClassLoader loader, byte[] bytes) {
        try {
            CodeTransform ct = (cob, e) -> {
                if (e instanceof InvokeInstruction ii && ii.name().equalsString("validateBedrockLogin")) {
                    cob.pop();
                    cob.iconst_1();
                    System.out.println("[ws-redirect] GeyserImpl: skin uploader forced on (validateBedrockLogin -> true)");
                } else {
                    cob.with(e);
                }
            };
            // Stack maps are regenerated, so resolve Geyser's classes through its own loader.
            var resolver = java.lang.classfile.ClassHierarchyResolver.ofResourceParsing(loader)
                    .orElse(java.lang.classfile.ClassHierarchyResolver.defaultResolver());
            ClassFile cf = ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(resolver));
            return cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethodBodies(ct));
        } catch (Throwable t) {
            System.out.println("[ws-redirect] FAILED on GeyserImpl " + t);
            return null;
        }
    }
}
