package authsorter.agent;

import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Fetches the Mojang-signed "textures" property that the GeyserMC Global API generated for
 * a Bedrock skin (GET https://api.geysermc.org/v2/skin/{xuid}). Returns {value, signature}
 * or null (no cached skin yet / timeout).
 */
final class SkinFetcher {
    private static final Pattern VALUE = Pattern.compile("\"value\"\\s*:\\s*\"([^\"]+)\"");
    private static final Pattern SIG = Pattern.compile("\"signature\"\\s*:\\s*\"([^\"]+)\"");

    String[] fetch(long xuid) {
        try {
            HttpURLConnection c = (HttpURLConnection) URI.create("https://api.geysermc.org/v2/skin/" + Long.toUnsignedString(xuid)).toURL().openConnection();
            c.setConnectTimeout(1500);
            c.setReadTimeout(1500);
            c.setRequestProperty("User-Agent", "AuthSorter-PoC");
            if (c.getResponseCode() != 200) return null;
            String body;
            try (InputStream in = c.getInputStream()) {
                body = new String(in.readNBytes(256 * 1024), StandardCharsets.UTF_8);
            }
            Matcher v = VALUE.matcher(body), s = SIG.matcher(body);
            if (!v.find() || !s.find()) return null;
            return new String[]{v.group(1).replace("\\/", "/"), s.group(1).replace("\\/", "/")};
        } catch (Exception e) {
            Log.err("skin lookup failed: " + e);
            return null;
        }
    }
}
