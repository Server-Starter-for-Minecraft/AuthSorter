package authsorter.agent;

/**
 * Plain-Java checks for GeyserSkinTap.parse (no test framework). Run with scripts/agent-unit-test.sh.
 * Message shapes follow Geyser's FloodgateSkinUploader: event_id 3 = SKIN_UPLOADED with xuid,
 * success and data.value / data.signature.
 */
public final class SkinTapParseTest {
    private static int failures = 0;

    private static void check(boolean cond, String what) {
        System.out.println((cond ? "ok   " : "FAIL ") + what);
        if (!cond) failures++;
    }

    public static void main(String[] args) {
        var r = GeyserSkinTap.parse("{\"event_id\":3,\"xuid\":\"2535400000001234\",\"success\":true,"
                + "\"data\":{\"hash\":\"ab\",\"is_steve\":false,\"signature\":\"c2ln/+==\",\"texture_id\":\"t\",\"value\":\"dmFs\"}}");
        check(r != null && r.ok() && r.xuid().equals("2535400000001234") && r.value().equals("dmFs") && r.signature().equals("c2ln/+=="),
                "success with string xuid");
        r = GeyserSkinTap.parse("{\"event_id\":3,\"xuid\":2535400000001234,\"success\":true,\"data\":{\"value\":\"a\\/b\",\"signature\":\"c\\/d\"}}");
        check(r != null && r.ok() && r.xuid().equals("2535400000001234") && r.value().equals("a/b") && r.signature().equals("c/d"),
                "numeric xuid and escaped slashes");
        r = GeyserSkinTap.parse("{\"event_id\":3,\"xuid\":\"1\",\"success\":false}");
        check(r != null && !r.ok() && r.value() == null, "failed upload");
        r = GeyserSkinTap.parse("{\"event_id\":3,\"xuid\":\"1\",\"success\":true,\"data\":{\"value\":\"<bad>\",\"signature\":\"x\"}}");
        check(r != null && !r.ok(), "non-base64 value treated as failure");
        check(GeyserSkinTap.parse("{\"event_id\":0,\"id\":1,\"verify_code\":\"x\"}") == null, "SUBSCRIBER_CREATED ignored");
        check(GeyserSkinTap.parse("{\"error\":\"x\"}") == null, "error ignored");
        if (failures > 0) {
            System.out.println(failures + " failure(s)");
            System.exit(1);
        }
        System.out.println("all passed");
    }
}
