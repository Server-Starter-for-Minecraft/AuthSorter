package authsorter.diag;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.time.LocalTime;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** Called from code injected by {@link DiagAgent}. Never logs tokens, chain data or skin data. */
public final class Diag {
    private static final Pattern EVENT = Pattern.compile("\"event_id\"\\s*:\\s*(\\d+)");
    private static final Pattern SUCCESS = Pattern.compile("\"success\"\\s*:\\s*(true|false)");
    private static final Pattern XUID = Pattern.compile("\"xuid\"\\s*:\\s*\"?(\\d+)");
    private static final Pattern ERROR = Pattern.compile("\"(error|message|info)\"\\s*:\\s*\"([^\"]{0,200})");

    private static synchronized void log(String s) {
        String line = "[GeyserDiag " + LocalTime.now() + "] " + s;
        System.out.println(line);
        try {
            java.nio.file.Path p = java.nio.file.Path.of("logs", "geyser-diag.log");
            java.nio.file.Files.createDirectories(p.getParent());
            java.nio.file.Files.writeString(p, line + System.lineSeparator(),
                    java.nio.file.StandardOpenOption.CREATE, java.nio.file.StandardOpenOption.APPEND);
        } catch (Exception ignored) {
        }
    }

    private static Object call(Object o, String name) {
        try {
            Method m = o.getClass().getMethod(name);
            m.setAccessible(true);
            return m.invoke(o);
        } catch (Throwable t) {
            return "<" + t.getClass().getSimpleName() + ">";
        }
    }

    public static void upload(Object uploader, Object session) {
        try {
            Object chain = call(session, "getCertChainData");
            Object token = call(session, "getToken");
            Object cd = call(session, "getClientData");
            Object orig = cd == null ? null : call(cd, "getOriginalString");
            Object open = "?";
            try {
                Field f = uploader.getClass().getDeclaredField("client");
                f.setAccessible(true);
                Object ws = f.get(uploader);
                open = call(ws, "isOpen");
            } catch (Throwable ignored) {
            }
            log("uploadSkin xuid=" + call(session, "xuid")
                    + " chainData=" + (chain == null ? "null" : "present")
                    + " token=" + (token == null ? "null" : "present")
                    + " clientData=" + (orig == null ? "null" : "present(" + ((String) orig).length() + " chars)")
                    + " wsOpen=" + open);
        } catch (Throwable t) {
            log("upload probe failed: " + t);
        }
    }

    public static void open() { log("websocket open"); }

    public static void msg(String json) {
        String ev = find(EVENT, json, 1);
        StringBuilder sb = new StringBuilder("ws message event_id=" + ev);
        String s = find(SUCCESS, json, 1);
        if (s != null) sb.append(" success=").append(s);
        String x = find(XUID, json, 1);
        if (x != null) sb.append(" xuid=").append(x);
        if (json.contains("\"data\"")) sb.append(" data=present");
        if ("4".equals(ev) || json.contains("\"error\"")) {
            Matcher m = ERROR.matcher(json);
            if (m.find()) sb.append(' ').append(m.group(1)).append("=\"").append(m.group(2)).append('"');
        }
        log(sb.toString());
    }

    public static void close(int code, String reason) { log("websocket closed code=" + code + " reason=" + reason); }

    public static void error(Throwable t) { log("websocket error " + t); }

    public static void plugin(String channel) { log("plugin message to server: " + channel); }

    private static String find(Pattern p, String s, int g) {
        Matcher m = p.matcher(s);
        return m.find() ? m.group(g) : null;
    }
}
