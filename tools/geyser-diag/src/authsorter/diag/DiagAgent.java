package authsorter.diag;

import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassModel;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.CodeElement;
import java.lang.classfile.CodeTransform;
import java.lang.classfile.MethodModel;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import java.util.function.Consumer;

import static java.lang.constant.ConstantDescs.CD_Object;
import static java.lang.constant.ConstantDescs.CD_String;
import static java.lang.constant.ConstantDescs.CD_Throwable;
import static java.lang.constant.ConstantDescs.CD_int;
import static java.lang.constant.ConstantDescs.CD_void;

/**
 * Diagnostic-only javaagent for Geyser Standalone: logs the Floodgate skin-upload path
 * (upload preconditions, websocket open/close/error, event ids and timing) without logging
 * any token, chain data or skin data. Not part of AuthSorter itself.
 */
public final class DiagAgent {
    private static final ClassDesc DIAG = ClassDesc.of("authsorter.diag.Diag");
    private static final String UPLOADER = "org/geysermc/geyser/skin/FloodgateSkinUploader";
    private static final String UPLOADER_WS = "org/geysermc/geyser/skin/FloodgateSkinUploader$1";
    private static final String PLUGIN_MSG = "org/geysermc/geyser/util/PluginMessageUtils";

    public static void premain(String args, Instrumentation inst) {
        inst.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefined, ProtectionDomain pd, byte[] buf) {
                if (!UPLOADER.equals(name) && !UPLOADER_WS.equals(name) && !PLUGIN_MSG.equals(name)) return null;
                try {
                    return patch(loader, name, buf);
                } catch (Throwable t) {
                    System.out.println("[GeyserDiag] patch failed for " + name + ": " + t);
                    return null;
                }
            }
        });
        System.out.println("[GeyserDiag] loaded");
    }

    private static byte[] patch(ClassLoader loader, String name, byte[] buf) {
        ClassModel cm = ClassFile.of().parse(buf);
        ClassHierarchyResolver r = ClassHierarchyResolver.defaultResolver()
                .orElse(ClassHierarchyResolver.ofResourceParsing(loader));
        ClassTransform ct = (clb, cle) -> {
            if (cle instanceof MethodModel mm && prefix(name, mm) != null) {
                Consumer<CodeBuilder> pre = prefix(name, mm);
                clb.transformMethod(mm, java.lang.classfile.MethodTransform.transformingCode(new CodeTransform() {
                    @Override public void atStart(CodeBuilder b) { pre.accept(b); }
                    @Override public void accept(CodeBuilder b, CodeElement e) { b.with(e); }
                }));
            } else {
                clb.with(cle);
            }
        };
        byte[] out = ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(r)).transformClass(cm, ct);
        System.out.println("[GeyserDiag] patched " + name);
        return out;
    }

    private static Consumer<CodeBuilder> prefix(String cls, MethodModel m) {
        String n = m.methodName().stringValue();
        String d = m.methodType().stringValue();
        if (cls.equals(UPLOADER) && n.equals("uploadSkin")) {
            return b -> b.aload(0).aload(1).invokestatic(DIAG, "upload", MethodTypeDesc.of(CD_void, CD_Object, CD_Object));
        }
        if (cls.equals(UPLOADER_WS)) {
            switch (n) {
                case "onOpen": return b -> b.invokestatic(DIAG, "open", MethodTypeDesc.of(CD_void));
                case "onMessage":
                    if (d.equals("(Ljava/lang/String;)V"))
                        return b -> b.aload(1).invokestatic(DIAG, "msg", MethodTypeDesc.of(CD_void, CD_String));
                    return null;
                case "onClose": return b -> b.iload(1).aload(2).invokestatic(DIAG, "close", MethodTypeDesc.of(CD_void, CD_int, CD_String));
                case "onError": return b -> b.aload(1).invokestatic(DIAG, "error", MethodTypeDesc.of(CD_void, CD_Throwable));
                default: return null;
            }
        }
        if (cls.equals(PLUGIN_MSG) && n.equals("sendMessage") && d.startsWith("(Lorg/geysermc/geyser/session/GeyserSession;Ljava/lang/String;")) {
            return b -> b.aload(1).invokestatic(DIAG, "plugin", MethodTypeDesc.of(CD_void, CD_String));
        }
        return null;
    }
}
