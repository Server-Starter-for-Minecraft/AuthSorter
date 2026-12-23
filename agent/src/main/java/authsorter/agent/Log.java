package authsorter.agent;

import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.time.LocalDateTime;

/**
 * Agent log: stdout/stderr (as before) and logs/authsorter-agent.log in the working directory,
 * because some loaders (Forge) do not copy System.out into their own log files.
 */
final class Log {
    private static final Path FILE = Path.of("logs", "authsorter-agent.log");

    static void out(String msg) {
        System.out.println(AuthSorterAgent.TAG + msg);
        file("INFO", msg);
    }

    static void err(String msg) {
        System.err.println(AuthSorterAgent.TAG + msg);
        file("WARN", msg);
    }

    private static synchronized void file(String level, String msg) {
        try {
            Files.createDirectories(FILE.getParent());
            Files.writeString(FILE, "[" + LocalDateTime.now() + "] [" + level + "] " + msg + System.lineSeparator(),
                    StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        } catch (Exception ignored) {
        }
    }

    private Log() {
    }
}
