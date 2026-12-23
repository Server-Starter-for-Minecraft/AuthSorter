package authsorter.harness;

import javax.crypto.Cipher;
import javax.crypto.spec.IvParameterSpec;
import javax.crypto.spec.SecretKeySpec;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.math.BigInteger;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.charset.StandardCharsets;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.List;

/**
 * Stand-in for the vanilla login listener, run with the agent attached:
 *   java -javaagent:authsorter-agent.jar=... -cp harness FakeServerHarness <libsDir> <port>
 *
 * It loads the real authlib (+guava/gson/slf4j) in an isolated URLClassLoader whose parent is
 * the platform loader (like modlauncher: authlib is NOT visible to the app loader), performs the
 * same encryption handshake as ServerLoginPacketListenerImpl, computes the server hash the same
 * way, then calls the (transformed) MinecraftServicesSessionService.hasJoinedServer.
 */
public final class FakeServerHarness {
    public static void main(String[] args) throws Exception {
        File libs = new File(args[0]);
        int port = Integer.parseInt(args[1]);
        int connections = args.length > 2 ? Integer.parseInt(args[2]) : 1;
        List<URL> urls = new ArrayList<>();
        for (File f : libs.listFiles((d, n) -> n.endsWith(".jar"))) urls.add(f.toURI().toURL());
        URLClassLoader cl = new URLClassLoader("isolated-authlib", urls.toArray(URL[]::new), ClassLoader.getPlatformClassLoader());
        Class<?> svcClass = Class.forName("com.mojang.authlib.services.MinecraftServicesSessionService", true, cl);
        Object svc = allocate(svcClass);
        Method hasJoined = svcClass.getMethod("hasJoinedServer", String.class, String.class, InetAddress.class);

        KeyPairGenerator g = KeyPairGenerator.getInstance("RSA");
        g.initialize(1024);
        KeyPair kp = g.generateKeyPair();

        try (ServerSocket ss = new ServerSocket(port, 50, InetAddress.getLoopbackAddress())) {
            System.out.println("HARNESS listening " + port);
            for (int i = 0; i < connections; i++) {
                try (Socket s = ss.accept()) {
                    handle(s, kp, svc, hasJoined);
                } catch (Exception e) {
                    System.out.println("HARNESS connection error: " + e);
                }
            }
        }
    }

    static void handle(Socket s, KeyPair kp, Object svc, Method hasJoined) throws Exception {
        DataInputStream in = new DataInputStream(s.getInputStream());
        OutputStream out = s.getOutputStream();
        byte[] hs = frame(in);
        Buf h = new Buf(hs);
        h.varint(); int proto = h.varint(); String host = h.string();
        System.out.println("HARNESS handshake proto=" + proto + " host='" + host.replace("\0", "\\0") + "' (len " + host.length() + ")");
        Buf ls = new Buf(frame(in));
        ls.varint();
        String name = ls.string();
        System.out.println("HARNESS LoginStart name=" + name);

        byte[] token = new byte[4];
        new SecureRandom().nextBytes(token);
        ByteArrayOutputStream req = new ByteArrayOutputStream();
        writeVarint(req, 1); writeString(req, ""); writeBytes(req, kp.getPublic().getEncoded()); writeBytes(req, token); req.write(1);
        sendFrame(out, req.toByteArray(), null);

        Buf resp = new Buf(frame(in));
        if (resp.varint() != 1) throw new IOException("expected EncryptionResponse");
        Cipher rsa = Cipher.getInstance("RSA/ECB/PKCS1Padding");
        rsa.init(Cipher.DECRYPT_MODE, kp.getPrivate());
        byte[] secret = rsa.doFinal(resp.bytes());
        rsa.init(Cipher.DECRYPT_MODE, kp.getPrivate());
        byte[] tok = rsa.doFinal(resp.bytes());
        if (!MessageDigest.isEqual(tok, token)) throw new IOException("verify token mismatch");

        MessageDigest sha1 = MessageDigest.getInstance("SHA-1");
        sha1.update("".getBytes(StandardCharsets.ISO_8859_1));
        sha1.update(secret);
        sha1.update(kp.getPublic().getEncoded());
        String hash = new BigInteger(sha1.digest()).toString(16);

        String result = call(hasJoined, svc, name, hash);
        System.out.println("HARNESS hasJoinedServer#1 -> " + result);
        String replay = call(hasJoined, svc, name, hash);
        System.out.println("HARNESS hasJoinedServer#2 (replay) -> " + replay);
        String java = call(hasJoined, svc, "Notch", hash);
        System.out.println("HARNESS hasJoinedServer(Notch) -> " + java);

        Cipher enc = Cipher.getInstance("AES/CFB8/NoPadding");
        enc.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(secret, "AES"), new IvParameterSpec(secret));
        ByteArrayOutputStream d = new ByteArrayOutputStream();
        writeVarint(d, 0);
        writeString(d, "{\"text\":\"HARNESS " + result.replace("\"", "'") + "\"}");
        sendFrame(out, d.toByteArray(), enc);
    }

    static String call(Method m, Object svc, String name, String hash) {
        try {
            Object r = m.invoke(svc, name, hash, null);
            return String.valueOf(r);
        } catch (InvocationTargetException e) {
            Throwable c = e.getCause();
            boolean original = false;
            for (StackTraceElement el : c.getStackTrace()) if (el.getMethodName().equals("hasJoinedServer$authsorter")) original = true;
            return "ORIGINAL_PATH(" + c.getClass().getSimpleName() + (original ? ", via hasJoinedServer$authsorter" : "") + ")";
        } catch (Exception e) {
            return "ERR " + e;
        }
    }

    static Object allocate(Class<?> c) throws Exception {
        Field f = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
        f.setAccessible(true);
        Object unsafe = f.get(null);
        return unsafe.getClass().getMethod("allocateInstance", Class.class).invoke(unsafe, c);
    }

    // --- tiny protocol helpers ---
    static byte[] frame(DataInputStream in) throws IOException {
        int len = readVarint(in);
        byte[] b = new byte[len];
        in.readFully(b);
        return b;
    }
    static int readVarint(InputStream in) throws IOException {
        int v = 0;
        for (int i = 0; i < 5; i++) {
            int b = in.read();
            if (b < 0) throw new IOException("eof");
            v |= (b & 0x7F) << (7 * i);
            if ((b & 0x80) == 0) return v;
        }
        throw new IOException("varint");
    }
    static void writeVarint(ByteArrayOutputStream o, int v) {
        while ((v & ~0x7F) != 0) { o.write((v & 0x7F) | 0x80); v >>>= 7; }
        o.write(v);
    }
    static void writeString(ByteArrayOutputStream o, String s) { writeBytes(o, s.getBytes(StandardCharsets.UTF_8)); }
    static void writeBytes(ByteArrayOutputStream o, byte[] b) { writeVarint(o, b.length); o.writeBytes(b); }
    static void sendFrame(OutputStream out, byte[] body, Cipher enc) throws Exception {
        ByteArrayOutputStream f = new ByteArrayOutputStream();
        writeVarint(f, body.length);
        f.writeBytes(body);
        byte[] bytes = f.toByteArray();
        if (enc != null) bytes = enc.update(bytes);
        out.write(bytes);
        out.flush();
    }
    static final class Buf {
        final byte[] d; int p;
        Buf(byte[] d) { this.d = d; }
        int varint() { int v = 0; for (int i = 0; i < 5; i++) { int b = d[p++] & 0xFF; v |= (b & 0x7F) << (7 * i); if ((b & 0x80) == 0) return v; } throw new IllegalStateException(); }
        byte[] bytes() { int n = varint(); byte[] b = java.util.Arrays.copyOfRange(d, p, p + n); p += n; return b; }
        String string() { return new String(bytes(), StandardCharsets.UTF_8); }
    }
}
