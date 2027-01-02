import java.util.concurrent.Delayed;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.TimeUnit;

/** `Delayed` has no type parameters, so it stays a `Comparable<Delayed>` above a raw type. */
public class RawScheduledFuture {
    static class Done implements ScheduledFuture { // javac: error
        @Override
        public int compareTo(Delayed other) {
            return Long.compare(getDelay(TimeUnit.SECONDS), other.getDelay(TimeUnit.SECONDS));
        }

        @Override
        public long getDelay(TimeUnit unit) {
            return 5;
        }

        @Override
        public boolean cancel(boolean interrupt) {
            return false;
        }

        @Override
        public boolean isCancelled() {
            return false;
        }

        @Override
        public boolean isDone() {
            return true;
        }

        @Override
        public Object get() {
            return "done";
        }

        @Override
        public Object get(long timeout, TimeUnit unit) {
            return get();
        }
    }

    public static void main(String[] args) {
        ScheduledFuture future = new Done();
        Comparable<Delayed> comparable = future;
        System.out.println(comparable.compareTo(future) + " " + new Done().get());
    }
}
