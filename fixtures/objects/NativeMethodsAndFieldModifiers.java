import java.io.IOException;

public class NativeMethodsAndFieldModifiers {
    static final transient int LIMIT = 5;
    static volatile int shared;
    transient int cached = 1, other = 2;
    protected transient volatile long[] cells = {3L};

    private static final synchronized native int link(int first, String... rest) throws IOException;

    protected native int[] table()[];

    interface Source {
        Object next();
    }

    static class Linked implements Source {
        // Reached through a bridge.
        public native String next();
    }

    static class Written extends Linked {
        public String next() {
            try {
                return super.next();
            } catch (UnsatisfiedLinkError error) {
                return "written after " + error.getMessage();
            }
        }
    }

    abstract static class Open extends Linked {
        public abstract String next();
    }

    static class Closed extends Open {
        public String next() {
            return "closed";
        }
    }

    static void print(Source source) {
        try {
            System.out.println(source.next());
        } catch (UnsatisfiedLinkError error) {
            System.out.println(error.getMessage());
        }
    }

    void change() {
        new Object() {
            void run() {
                cached += other++;
                cells[0] <<= cached;
                shared = shared++ + ++shared;
            }
        }.run();
        System.out.println(cached + " " + other + " " + cells[0] + " " + shared);
    }

    public static void main(String[] args) throws IOException {
        NativeMethodsAndFieldModifiers object = new NativeMethodsAndFieldModifiers();
        object.change();
        switch (object.cached + 2) {
            case LIMIT:
                System.out.println("limit");
        }
        print(new Linked());
        print(new Written());
        print(new Closed());
        try {
            object.table();
        } catch (UnsatisfiedLinkError error) {
            System.out.println(error.getMessage());
        }
        link(1, "a", "b");
    }
}
