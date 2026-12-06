import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ThrottlingChunkTaskDispatcher;
import net.minecraft.util.thread.TaskScheduler;

/** Runs the real dispatcher and its release path; the shell fixture only substitutes the JS bridge. */
public final class PlayerTicketFrontierFixture {
    private final ArrayDeque<Runnable> turns = new ArrayDeque<>();
    private final List<Long> admitted = new ArrayList<>();
    private final ThrottlingChunkTaskDispatcher dispatcher = new ThrottlingChunkTaskDispatcher(
            TaskScheduler.wrapExecutor("player ticket throttler", Runnable::run), turns::add, 4);

    private void submit(long pos, int priority) {
        dispatcher.submit(() -> admitted.add(pos), pos, () -> priority);
    }

    private void drain() {
        for (int count = 0; !turns.isEmpty(); count++) {
            if (count >= 2048) throw new AssertionError("dispatcher did not go to sleep");
            turns.remove().run();
        }
    }

    private void release(long pos) {
        dispatcher.release(pos, () -> {}, false);
        drain();
    }

    private static void check(boolean ok, String detail) {
        if (!ok) throw new AssertionError(detail);
    }

    public static void main(String[] args) {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int expected = Integer.parseInt(args[0]);
        PlayerTicketFrontierFixture test = new PlayerTicketFrontierFixture();
        int farPriority = 12;
        for (int i = 0; i < 36; i++) test.submit(i, farPriority);
        test.drain();
        check(test.admitted.size() == expected, "initial far admissions: " + test.admitted);
        test.submit(100, 8);
        test.submit(101, 7);
        test.drain();
        check(test.admitted.size() == expected, "near shares original cap: " + test.admitted);
        if (expected > 4) {
            test.release(4);
            check(test.admitted.size() == expected, "no overflow can jump queued near work");
        }
        test.release(0);
        check(test.admitted.get(expected) == 101L, "near priority after base release: " + test.admitted);
        test.release(1);
        check(test.admitted.get(expected + 1) == 100L, "second protected admission: " + test.admitted);
        if (expected > 4) {
            check(test.admitted.get(expected + 2) == expected, "overflow slot reused after near tasks");
        }
        System.out.printf("far=%d protected=4 nearOrder=101,100 overflowRefill=%s%n", expected, expected > 4);
    }
}
