import java.io.IOException;
import java.io.StringReader;

class LoggedResource implements AutoCloseable {
    final String name;
    final boolean fails;

    LoggedResource(String name, boolean fails) {
        this.name = name;
        this.fails = fails;
        System.out.println("open " + name);
    }

    public void close() {
        System.out.println("close " + name);
        if (fails) {
            throw new IllegalStateException("closing " + name);
        }
    }
}

class CheckedResource implements AutoCloseable {
    final LoggedResource inner = new LoggedResource("inner", false);
    static final LoggedResource SHARED = new LoggedResource("shared", false);

    public void close() throws IOException {
        System.out.println("close checked");
        throw new IOException("checked");
    }
}

class RethrowingResource implements AutoCloseable {
    final RuntimeException failure = new RuntimeException("same");

    public void close() {
        throw failure;
    }
}

interface QuietResource extends AutoCloseable {
    void close();
}

class DefaultResource implements QuietResource {
    public void close() {
        System.out.println("close default");
    }
}

class ResourceInitializer {
    int count;

    {
        try (LoggedResource a = new LoggedResource("initializer", false)) {
            count = 1;
        }
    }

    ResourceInitializer() {
    }

    ResourceInitializer(long value) {
        count += (int) value;
    }
}

public class ExceptionsResources {
    static LoggedResource open(String name, int value) {
        if (value == 0) {
            return null;
        }
        if (value == 1) {
            throw new IllegalArgumentException("opening " + name);
        }
        return new LoggedResource(name, value == 2);
    }

    static void run(int first, int second, int block) {
        try (LoggedResource a = open("a", first); LoggedResource b = open("b", second)) {
            System.out.println("block " + (a == null) + (b == null));
            if (block == 1) {
                throw new RuntimeException("block");
            }
        } catch (RuntimeException e) {
            print(e);
        } finally {
            System.out.println("finally");
        }
    }

    static void print(Throwable e) {
        System.out.println(e);
        Throwable[] suppressed = e.getSuppressed();
        for (int i = 0; i < suppressed.length; i++) {
            System.out.println("suppressed " + suppressed[i]);
        }
    }

    static int returned(LoggedResource resource, int value) {
        try (resource) {
            return value++;
        } finally {
            System.out.println("value " + value);
        }
    }

    static double returnedInLoop(double value) {
        for (int i = 0; ; i++) {
            try (LoggedResource a = new LoggedResource("loop " + i, false)) {
                if (i == 0) {
                    continue;
                }
                try (LoggedResource b = new LoggedResource("nested", false)) {
                    if (i == 1) {
                        continue;
                    }
                    return value / i;
                }
            }
        }
    }

    static int broken(int value) {
        int count = 0;
        L: while (true) {
            switch (value) {
                case 1:
                    try (LoggedResource a = new LoggedResource("case", false)) {
                        break;
                    }
                default:
                    try (LoggedResource a = new LoggedResource("default", false)) {
                        break L;
                    }
            }
            count++;
            value++;
        }
        return count;
    }

    static void inFinally(LoggedResource resource) {
        try {
            System.out.println("before");
        } finally {
            try (resource) {
            }
        }
    }

    static int inEachCopy(int value) {
        while (true) {
            try {
                if (value == 0) {
                    break;
                }
                return value / (value - 1);
            } finally {
                long before = value;
                try (LoggedResource a = new LoggedResource("copy", value == 2);
                     LoggedResource b = new LoggedResource("copy " + before, false)) {
                    value++;
                } catch (IllegalStateException e) {
                    print(e);
                }
            }
        }
        return value;
    }

    static void fields(CheckedResource checked) throws IOException {
        try (checked; checked.inner; CheckedResource.SHARED) {
            System.out.println("fields");
        }
    }

    static int replaced(CheckedResource checked) {
        try (checked.inner) {
            checked = null;
        }
        final int choice;
        try (CheckedResource.SHARED) {
            if (checked != null) {
                choice = 1;
                return choice;
            }
        }
        choice = 2;
        return choice;
    }

    static void sameException() {
        RethrowingResource resource = new RethrowingResource();
        try (resource) {
            throw resource.failure;
        }
    }

    static int library(String text) throws IOException {
        try (StringReader reader = new StringReader(text)) {
            return reader.read();
        }
    }

    static void interfaces() {
        QuietResource resource;
        resource = new DefaultResource();
        try (resource; QuietResource nothing = null) {
            System.out.println("interface");
        }
    }

    public static void main(String[] args) {
        for (int first = 0; first < 4; first++) {
            for (int second = 0; second < 4; second++) {
                run(first, second, 0);
                run(first, second, 1);
            }
        }
        System.out.println(returned(new LoggedResource("returned", false), 5));
        System.out.println(returned(null, 6));
        System.out.println(returnedInLoop(5));
        System.out.println(broken(1));
        inFinally(new LoggedResource("last", false));
        inFinally(null);
        try {
            fields(new CheckedResource());
        } catch (IOException e) {
            print(e);
        }
        try {
            sameException();
        } catch (IllegalArgumentException e) {
            System.out.println(e.getMessage());
        }
        try {
            System.out.println(library("x"));
        } catch (IOException e) {
            print(e);
        }
        interfaces();
        System.out.println(new ResourceInitializer().count);
        System.out.println(new ResourceInitializer(3L).count);
        for (int i = 0; i < 3; i++) {
            try {
                System.out.println(inEachCopy(i));
            } catch (ArithmeticException e) {
                print(e);
            }
        }
        System.out.println(replaced(new CheckedResource()));
    }
}
