package authsorter.agent;

import java.lang.classfile.AccessFlags;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassModel;
import java.lang.classfile.Label;
import java.lang.classfile.MethodElement;
import java.lang.classfile.MethodModel;
import java.lang.classfile.attribute.ExceptionsAttribute;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.lang.reflect.AccessFlag;
import java.nio.charset.StandardCharsets;
import java.security.ProtectionDomain;

/**
 * Wraps every concrete {@code ProfileResult hasJoinedServer(String, String, InetAddress)}:
 *
 * <pre>
 *   public ProfileResult hasJoinedServer(String n, String s, InetAddress a) {
 *       Object r = AuthSorterBridge.onHasJoined(this, n, s, a);
 *       if (r != null) return (ProfileResult) r;
 *       return this.hasJoinedServer$authsorter(n, s, a);   // original body, renamed + private
 *   }
 * </pre>
 *
 * The original code attribute is copied verbatim, so no stack-map recomputation is needed
 * for it; the new wrapper has a trivial frame.
 */
final class HasJoinedTransformer implements ClassFileTransformer {
    static final String METHOD = "hasJoinedServer";
    static final String RENAMED = "hasJoinedServer$authsorter";
    static final ClassDesc PROFILE_RESULT = ClassDesc.of("com.mojang.authlib.services.ProfileResult");
    static final ClassDesc PROFILE_RESULT_OLD = ClassDesc.of("com.mojang.authlib.yggdrasil.ProfileResult");
    static final ClassDesc INET = ClassDesc.of("java.net.InetAddress");
    static final ClassDesc BRIDGE = ClassDesc.of("authsorter.bridge.AuthSorterBridge");
    static final MethodTypeDesc BRIDGE_DESC = MethodTypeDesc.of(ConstantDescs.CD_Object,
            ConstantDescs.CD_Object, ConstantDescs.CD_String, ConstantDescs.CD_String, INET);
    private static final byte[] NEEDLE = METHOD.getBytes(StandardCharsets.UTF_8);

    private final Instrumentation inst;

    HasJoinedTransformer(Instrumentation inst) {
        this.inst = inst;
    }

    @Override
    public byte[] transform(Module module, ClassLoader loader, String className, Class<?> redefined,
                            ProtectionDomain pd, byte[] buf) {
        if (className == null || className.startsWith("authsorter/") || !contains(buf, NEEDLE)) return null;
        try {
            ClassModel cm = ClassFile.of().parse(buf);
            if (cm.flags().has(AccessFlag.INTERFACE)) return null;
            MethodModel target = null;
            for (MethodModel mm : cm.methods()) {
                if (isTarget(mm)) { target = mm; break; }
            }
            if (target == null) return null;
            ensureReadsBridge(module);
            final MethodModel tm = target;
            ClassDesc self = cm.thisClass().asSymbol();
            MethodTypeDesc type = tm.methodTypeSymbol();
            ClassDesc ret = type.returnType();
            int flags = tm.flags().flagsMask();

            ClassHierarchyResolver resolver = ClassHierarchyResolver.defaultResolver()
                    .orElse(ClassHierarchyResolver.ofResourceParsing(loader != null ? loader : ClassLoader.getSystemClassLoader()));
            byte[] out = ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(resolver)).transformClass(cm, (cb, ce) -> {
                if (ce == tm) {
                    // 1) original body under a private synthetic name
                    int privFlags = (flags & ~(ClassFile.ACC_PUBLIC | ClassFile.ACC_PROTECTED)) | ClassFile.ACC_PRIVATE | ClassFile.ACC_SYNTHETIC;
                    cb.withMethod(RENAMED, type, privFlags, mb -> {
                        for (MethodElement me : tm) {
                            if (!(me instanceof AccessFlags)) mb.with(me);
                        }
                    });
                    // 2) wrapper with the original name/flags
                    cb.withMethod(METHOD, type, flags, mb -> {
                        tm.findAttribute(java.lang.classfile.Attributes.exceptions()).ifPresent(mb::with);
                        mb.withCode(code -> {
                            Label orig = code.newLabel();
                            code.aload(0).aload(1).aload(2).aload(3)
                                .invokestatic(BRIDGE, "onHasJoined", BRIDGE_DESC)
                                .astore(4)
                                .aload(4)
                                .ifnull(orig)
                                .aload(4)
                                .checkcast(ret)
                                .areturn()
                                .labelBinding(orig)
                                .aload(0).aload(1).aload(2).aload(3)
                                .invokespecial(self, RENAMED, type)
                                .areturn();
                        });
                    });
                } else {
                    cb.with(ce);
                }
            });
            Log.out("hooked " + className + "." + METHOD
                    + " (loader=" + (loader == null ? "boot" : loader.getClass().getName())
                    + ", module=" + (module == null ? "?" : module.getName() == null ? "unnamed" : module.getName()) + ")");
            return out;
        } catch (Throwable t) {
            Log.err("failed to transform " + className + ": " + t);
            t.printStackTrace();
            return null;
        }
    }

    /** Named (explicit) modules do not read the bootstrap unnamed module by default. */
    private void ensureReadsBridge(Module module) throws ClassNotFoundException {
        if (module == null || !module.isNamed()) return;
        Module bridge = Class.forName("authsorter.bridge.AuthSorterBridge", false, null).getModule();
        if (!module.canRead(bridge)) {
            inst.redefineModule(module, java.util.Set.of(bridge), java.util.Map.of(), java.util.Map.of(),
                    java.util.Set.of(), java.util.Map.of());
            Log.out("added reads " + module.getName() + " -> bootstrap unnamed module");
        }
    }

    private static boolean isTarget(MethodModel mm) {
        if (!mm.methodName().equalsString(METHOD)) return false;
        if (mm.flags().has(AccessFlag.ABSTRACT) || mm.flags().has(AccessFlag.NATIVE) || mm.flags().has(AccessFlag.STATIC)
                || mm.flags().has(AccessFlag.BRIDGE)) return false;
        MethodTypeDesc t = mm.methodTypeSymbol();
        if (t.parameterCount() != 3) return false;
        if (!t.parameterType(0).equals(ConstantDescs.CD_String) || !t.parameterType(1).equals(ConstantDescs.CD_String)
                || !t.parameterType(2).equals(INET)) return false;
        ClassDesc r = t.returnType();
        return r.equals(PROFILE_RESULT) || r.equals(PROFILE_RESULT_OLD);
    }

    static boolean contains(byte[] hay, byte[] needle) {
        outer:
        for (int i = 0, n = hay.length - needle.length; i <= n; i++) {
            for (int j = 0; j < needle.length; j++) {
                if (hay[i + j] != needle[j]) continue outer;
            }
            return true;
        }
        return false;
    }
}
