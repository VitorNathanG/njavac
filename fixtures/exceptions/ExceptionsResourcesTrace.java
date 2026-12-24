class FailingResource implements AutoCloseable {
    final FailingResource next = null;
    final int value;

    FailingResource(int value) {
        this.value = value;
        if (value == 0) {
            throw new IllegalArgumentException();
        }
    }

    public void close() {
        if (value == 2) {
            return;
        }
        throw new IllegalStateException();
    }
}

class SameResource implements AutoCloseable {
    final IllegalStateException failure;

    SameResource(IllegalStateException failure) {
        this.failure = failure;
    }

    public void close() {
        throw failure;
    }
}

public class ExceptionsResourcesTrace {
    static void completed() {
        try (
            FailingResource a = new FailingResource(1);
            FailingResource b =
                new FailingResource(1)
        ) {
            System.out.println("completed");
        }
    }

    static void outer() {
        try (FailingResource a = new FailingResource(1);
             FailingResource b = new FailingResource(2)) {
            System.out.println("outer");
        }
    }

    static void same(IllegalStateException failure) {
        try (
            SameResource a = new SameResource(failure)
        ) {
            throw failure;
        }
    }

    static void opened(int value) {
        try (
            FailingResource a = new FailingResource(1);
            FailingResource b = new FailingResource(value)
        ) {
            System.out.println("opened");
        }
    }

    static int returned(int value) {
        try (FailingResource a = new FailingResource(1)) {
            return
                1 / value;
        }
    }

    static void left() {
        while (true) {
            try (FailingResource a = new FailingResource(1)) {
                break;
            } finally {
                System.out.println("finally");
            }
        }
    }

    static void selected(FailingResource resource) {
        try (
            resource
                .next
        ) {
            System.out.println("selected");
        }
    }

    static void print(Throwable e) {
        System.out.println(e.getMessage());
        StackTraceElement[] trace = e.getStackTrace();
        for (int i = 0; i < trace.length; i++) {
            System.out.println(trace[i].getMethodName() + ":" + trace[i].getLineNumber());
        }
        Throwable[] suppressed = e.getSuppressed();
        for (int i = 0; i < suppressed.length; i++) {
            System.out.println("suppressed");
            print(suppressed[i]);
        }
    }

    static void run(int method) {
        try {
            switch (method) {
                case 0:
                    completed();
                    break;
                case 1:
                    opened(0);
                    break;
                case 2:
                    returned(1);
                    break;
                case 3:
                    returned(0);
                    break;
                case 4:
                    left();
                    break;
                case 5:
                    outer();
                    break;
                case 6:
                    same(new IllegalStateException());
                    break;
                default:
                    selected(null);
            }
        } catch (RuntimeException e) {
            print(e);
        }
    }

    public static void main(String[] args) {
        for (int i = 0; i < 8; i++) {
            run(i);
        }
        opened(0);
    }
}
