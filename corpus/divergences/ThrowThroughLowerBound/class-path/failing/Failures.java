package failing;

import java.io.IOException;

@SuppressWarnings({"rawtypes", "unchecked"})
public class Failures {
    public interface Failing<T extends Throwable> {
    }

    public static class Failure extends Exception implements Failing {
        public Failure() {
            super("thrown");
        }
    }

    public static class Other implements Failing {
    }

    public static class Cell<T> {
        private final Object value;

        Cell(Object value) {
            this.value = value;
        }

        public T value() {
            return (T) value;
        }
    }

    public static class Mixed<T extends Runnable, U extends Throwable> extends Cell<T> {
        Mixed() {
            super(new IOException("mixed"));
        }
    }

    public static class Strict<T extends Exception> extends Cell<T> {
        Strict() {
            super(new Error("strict"));
        }
    }

    public static class Source<S> {
        public Strict<? super S> strict() {
            return new Strict();
        }

        public Mixed<? super S, ? super S> mixed() {
            return new Mixed();
        }

        public Failing<? super S> failure() {
            return new Failure();
        }

        public Failing<? super S> other() {
            return new Other();
        }

        public Failing<? super S> none() {
            return null;
        }
    }

    public static Source<Object> objects() {
        return new Source<Object>();
    }
}
