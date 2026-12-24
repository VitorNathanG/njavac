class Closer implements AutoCloseable {
    final Object lock;

    Closer(Object lock) {
        this.lock = lock;
    }

    public void close() {
        System.out.println("close " + Thread.holdsLock(lock));
    }
}

class Counter {
    int value;
    static int total;

    synchronized int add(int amount) {
        if (amount > 0) {
            return add(amount - 1) + 1;
        }
        System.out.println("add " + Thread.holdsLock(this));
        value++;
        return value;
    }

    static synchronized void count() {
        System.out.println("count " + Thread.holdsLock(Counter.class));
        total++;
    }

    synchronized Object self() {
        return Thread.holdsLock(this) ? "locked" : "free";
    }

    synchronized void fail() {
        throw new IllegalStateException("fail " + Thread.holdsLock(this));
    }
}

class PlainCounter extends Counter {
    int add(int amount) {
        System.out.println("plain " + Thread.holdsLock(this));
        return super.add(0);
    }

    synchronized String self() {
        return "plain " + super.self();
    }
}

public class Synchronization {
    static Object lock = new Object();
    static Object other = new Object();

    {
        synchronized (this) {
            System.out.println("initializer " + Thread.holdsLock(this));
        }
    }

    Synchronization() {
    }

    Synchronization(int value) {
        System.out.println("constructor " + value);
    }

    static String state() {
        return Thread.holdsLock(lock) + " " + Thread.holdsLock(other);
    }

    static int show(String name) {
        System.out.println(name + " " + state());
        return 1;
    }

    static Object choose(Object object) {
        show("choose");
        return object;
    }

    static int returns(int kind) {
        synchronized (choose(lock)) {
            if (kind == 0) {
                return show("value");
            }
            synchronized (other) {
                if (kind == 1) {
                    return show("inner value") + 1;
                }
                show("inner");
            }
            show("outer");
        }
        return show("after");
    }

    static long loops(int limit) {
        long sum = 0;
        outer:
        for (int i = 0; ; i++) {
            synchronized (lock) {
                for (int k = 0; k < 3; k++) {
                    if (k == 1) {
                        continue;
                    }
                    synchronized (other) {
                        sum += k + 1;
                        if (i == 1) {
                            continue outer;
                        }
                        if (i == limit) {
                            break outer;
                        }
                        if (k == 2) {
                            break;
                        }
                    }
                    show("between");
                }
                show("inside");
            }
        }
        return sum;
    }

    static int around(boolean fail) {
        try {
            synchronized (lock) {
                if (fail) {
                    throw new RuntimeException("around");
                }
                return show("body");
            }
        } catch (RuntimeException e) {
            return show(e.getMessage());
        } finally {
            show("finally around");
        }
    }

    static int within(boolean fail) {
        synchronized (lock) {
            try (Closer closer = new Closer(lock)) {
                if (fail) {
                    throw new RuntimeException("within");
                }
                return show("body");
            } finally {
                show("finally within");
            }
        }
    }

    static int throwingFinally() {
        try {
            synchronized (lock) {
                return 1;
            }
        } finally {
            if (show("throw") == 1) {
                throw new RuntimeException("finally");
            }
        }
    }

    static int overriding() {
        try {
            synchronized (lock) {
                return show("overridden");
            }
        } finally {
            return show("overriding") + 1;
        }
    }

    static void lockNull(int kind) {
        Object none = null;
        switch (kind) {
            case 0:
                synchronized (none) {
                    show("null");
                }
            case 1:
                try {
                    show("try");
                } finally {
                    synchronized (none) {
                    }
                }
            default:
                synchronized (
                    choose(
                        none)
                ) {
                    show("null");
                }
        }
    }

    static void reassigned() {
        Object local = lock;
        synchronized (local) {
            local = other;
            show("reassigned");
        }
        show("reassigned after");
    }

    static void kinds() {
        int[] numbers = {1};
        String text = "text";
        synchronized (numbers) {
            synchronized (text) {
                synchronized (Synchronization.class) {
                    System.out.println(Thread.holdsLock(numbers) + " " + Thread.holdsLock(text)
                        + " " + Thread.holdsLock(Synchronization.class));
                }
            }
        }
        System.out.println(Thread.holdsLock(numbers));
    }

    static void run(int step) {
        try {
            switch (step) {
                case 0: case 1: case 2:
                    System.out.println(returns(step));
                    break;
                case 3: case 4:
                    System.out.println(loops(step - 1));
                    break;
                case 5: case 6:
                    System.out.println(around(step == 5));
                    break;
                case 7: case 8:
                    System.out.println(within(step == 7));
                    break;
                case 9:
                    System.out.println(throwingFinally());
                    break;
                case 10: case 11: case 12:
                    lockNull(step - 10);
                    break;
                case 13:
                    reassigned();
                    break;
                case 14:
                    System.out.println(overriding());
                    break;
                default:
                    kinds();
            }
        } catch (RuntimeException e) {
            System.out.println(e + " " + e.getStackTrace()[0].getLineNumber());
        }
        System.out.println("step " + step + " " + state());
    }

    public static void main(String[] args) throws Exception {
        for (int step = 0; step < 16; step++) {
            run(step);
        }
        new Synchronization();
        new Synchronization(3);

        Counter counter = new PlainCounter();
        System.out.println(counter.add(3) + " " + new Counter().add(2) + " " + counter.self());
        Counter.count();
        try {
            counter.fail();
        } catch (IllegalStateException e) {
            System.out.println(e.getMessage() + " " + Thread.holdsLock(counter));
        }

        synchronized (lock) {
            lock.wait(1);
            show("waited");
        }
    }
}
