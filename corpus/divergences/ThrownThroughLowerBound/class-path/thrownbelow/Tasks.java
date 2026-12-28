package thrownbelow;

import java.io.IOException;
import java.util.concurrent.TimeoutException;

@SuppressWarnings({"rawtypes", "unchecked"})
public class Tasks {
    public interface Reading {
        void run() throws IOException;
    }

    public interface Waiting {
        void run() throws TimeoutException;
    }

    public interface Both<X extends TimeoutException> extends Reading, Waiting {
    }

    public static class Source<S> {
        public Both<? super S> both() {
            return new Both() {
                @Override
                public void run() {
                    System.out.println("both");
                }
            };
        }
    }

    public static Source<IOException> source() {
        return new Source<IOException>();
    }
}
