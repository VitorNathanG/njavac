public class CatchIntersections {
    interface Coded {
        int code();
    }

    static class Failure extends Exception {
        Failure(String message) {
            super(message);
        }

        int level() {
            return 1;
        }
    }

    static class Early extends Failure implements Coded {
        Early() {
            super("early");
        }

        public int code() {
            return 10;
        }
    }

    static class Late extends Failure implements Coded {
        Late() {
            super("late");
        }

        public int code() {
            return 20;
        }

        int level() {
            return 2;
        }
    }

    static void fail(int kind) throws Early, Late {
        if (kind == 0) {
            throw new Early();
        }
        throw new Late();
    }

    static void read(int kind) {
        try {
            fail(kind);
        } catch (Early | Late e) {
            Failure failure = e;
            Coded coded = e;
            System.out.println(e.getMessage() + " " + e.level() + " " + coded.code());
            System.out.println(failure == coded);
            class Reader {
                Coded read() {
                    return e;
                }
            }
            System.out.println(new Reader().read().code());
        }
    }

    static void rethrow(int kind) throws Early, Late {
        try {
            fail(kind);
        } catch (Early | Late e) {
            System.out.println("again");
            throw e;
        }
    }

    public static void main(String[] args) {
        for (int kind = 0; kind < 2; kind++) {
            read(kind);
            try {
                rethrow(kind);
            } catch (Early e) {
                System.out.println("early " + e.code());
            } catch (Late e) {
                System.out.println("late " + e.code());
            }
        }
    }
}
