package authsorter.agent;

import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.HexFormat;

/** Queries the shim's loopback control port. Every request and response is HMAC-authenticated. */
final class ShimClient {
    private static final SecureRandom RNG = new SecureRandom();
    private final String host;
    private final int port;
    private final byte[] secret;

    ShimClient(String host, int port, byte[] secret) {
        this.host = host;
        this.port = port;
        this.secret = secret;
    }

    String describe() {
        return host + ":" + port;
    }

    /** A pending Bedrock login answered by the shim; value/signature are null when no skin is known. */
    record Answer(long xuid, String value, String signature) {}

    /** @return the answer if (name, serverHash) is a pending Bedrock login (consumed), otherwise null. */
    Answer query(String name, String serverHash) {
        if (name.indexOf(' ') >= 0 || serverHash.indexOf(' ') >= 0) return null;
        String nonce = nonce();
        String req = "Q1 " + nonce + " " + name + " " + serverHash + " " + mac("Q1|" + nonce + "|" + name + "|" + serverHash) + "\n";
        try {
            String line = roundTrip(req, 3000);
            if (line == null) return null;
            String[] p = line.split(" ");
            if (p.length == 5 && p[0].equals("OK")) {
                if (!verify("R2|" + nonce + "|OK|" + name + "|" + p[1] + "|" + p[2] + "|" + p[3], p[4])) {
                    Log.err("shim response failed authentication (wrong secret / impostor?)");
                    return null;
                }
                boolean skin = !p[2].equals("-") && !p[3].equals("-");
                return new Answer(Long.parseUnsignedLong(p[1]), skin ? p[2] : null, skin ? p[3] : null);
            }
            if (p.length == 2 && p[0].equals("NO") && !verify("R1|" + nonce + "|NO", p[1])) {
                Log.err("shim NO-response failed authentication");
            }
            return null;
        } catch (Exception e) {
            Log.err("shim unreachable (" + e + "), using vanilla auth");
            return null;
        }
    }

    /**
     * Geyser side: reports the skin tap's hook status. state = "hooked" | "failed";
     * code = TAP_OK | TAP_NOT_FOUND | TAP_ERROR; detail = free text (sent base64-encoded).
     */
    boolean tapStatus(String state, String code, String detail) {
        String nonce = nonce();
        String d = detail == null || detail.isEmpty() ? "-"
                : java.util.Base64.getEncoder().encodeToString(detail.getBytes(StandardCharsets.UTF_8));
        String msg = "H2 " + nonce + " " + state + " " + code + " " + d + " "
                + mac("H2|" + nonce + "|" + state + "|" + code + "|" + d) + "\n";
        try {
            return "OK".equals(roundTrip(msg, 2000));
        } catch (Exception e) {
            return false;
        }
    }

    /** Geyser side: reports one skin upload result (value/signature null when it failed). */
    boolean reportSkin(String xuid, boolean ok, String value, String signature) {
        String nonce = nonce();
        String st = ok ? "ok" : "fail";
        String v = value == null ? "-" : value, s = signature == null ? "-" : signature;
        String msg = "S1 " + nonce + " " + xuid + " " + st + " " + v + " " + s + " "
                + mac("S1|" + nonce + "|" + xuid + "|" + st + "|" + v + "|" + s) + "\n";
        try {
            return "OK".equals(roundTrip(msg, 2000));
        } catch (Exception e) {
            Log.err("could not report skin to shim: " + e);
            return false;
        }
    }

    private String roundTrip(String req, int readTimeoutMs) throws Exception {
        try (Socket s = new Socket()) {
            s.connect(new InetSocketAddress(host, port), 1000);
            s.setSoTimeout(readTimeoutMs);
            OutputStream out = s.getOutputStream();
            out.write(req.getBytes(StandardCharsets.US_ASCII));
            out.flush();
            return new BufferedReader(new InputStreamReader(s.getInputStream(), StandardCharsets.US_ASCII)).readLine();
        }
    }

    private static String nonce() {
        byte[] n = new byte[16];
        RNG.nextBytes(n);
        return HexFormat.of().formatHex(n);
    }

    private String mac(String msg) {
        try {
            Mac m = Mac.getInstance("HmacSHA256");
            m.init(new SecretKeySpec(secret, "HmacSHA256"));
            return HexFormat.of().formatHex(m.doFinal(msg.getBytes(StandardCharsets.UTF_8)));
        } catch (Exception e) {
            throw new IllegalStateException(e);
        }
    }

    private boolean verify(String msg, String macHex) {
        return MessageDigest.isEqual(mac(msg).getBytes(StandardCharsets.US_ASCII), macHex.getBytes(StandardCharsets.US_ASCII));
    }
}
